//! Rust-only repair: a call argument `0` that the target loads as `addiu $aN, $zero, 0` is a `0.0f` passed to an
//! `f32` parameter, and a `0.0f` argument that the target loads as `or $aN, $zero, $zero` (`move $aN, $zero`) is an
//! integer `0` passed to an integer parameter.
//!
//! IDO 7.1 loads an integer zero argument as `move $aN, $zero` (`or`), but the bits of a float zero headed for an
//! integer argument register (a float after an integer argument) as `li $aN, 0`, which is `addiu $aN, $zero, 0`.
//! An N64 game built as C++ had two calls stuck at 200 on that one row (one of them a virtual call); retyping the
//! callee's parameter to `f32` and passing `0.0f` matched both. Writing `(s16)0`, `(void *)0`, an enum, a zero local
//! or `'\0'` all stay `move`. A direct call's callee prototype (or a new one when it is declared `T f();`) gets `f32`
//! at that position, the call `0.0f`. Indirect calls through either `M2C_FIELD(obj, T (**)(PARAMS), 0x54)(p, 0)` or a
//! plain C function-pointer cast `((T (*)(PARAMS))expr)(p, 0)` / `(*(T (**)(PARAMS))expr)(p, 0)` get the same on the
//! pointer type written in the call. When the saved candidate has both directions swapped across two calls (a direct
//! call with `0.0f` where the target has `or $aN, $zero, $zero` and an indirect call with `0` where the target has
//! `addiu $aN, $zero, 0`), each single flip and their non-overlapping pair are offered. When the same call already
//! passes another `0.0f` argument, IDO 7.1 CSEs two `0.0f` literals into `mtc1 $zero, $f0; mfc1 $aM, $f0; mfc1 $aN, $f0`
//! instead of two `addiu $aN, $zero, 0`, whereas passing integer `0` to an `f32` parameter avoids the CSE and emits
//! `addiu $aN, $zero, 0`; so when another argument in the call is `0.0f`, we also emit the prototype-only `f32`
//! retype (keeping `0` at the call site) and, if both are already `f32`/`0.0f`, dropping one `0.0f` back to `0`.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_arg_li_zero_float",
    families: &["call_arg_li_zero_float"],
    needs: &["source", "name", "asm"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_arg_li_zero_float";

/// Argument registers ($a1..$a3, index 1..3) the target loads with `addiu $aN, $zero, 0`.
fn li_zero_registers(asm: &[char]) -> Vec<usize> {
    let text: String = asm.iter().collect();
    let mut out = vec![];
    for line in text.lines() {
        let l: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
        for n in 1..4 {
            for zero in ["0x0", "0"] {
                if l.ends_with(&format!("addiu $a{n}, $zero, {zero}")) && !out.contains(&n) {
                    out.push(n);
                }
            }
        }
    }
    out
}

/// Argument registers ($a1..$a3, index 1..3) the target loads with `or $aN, $zero, $zero` or `move $aN, $zero`.
fn move_zero_registers(asm: &[char]) -> Vec<usize> {
    let text: String = asm.iter().collect();
    let mut out = vec![];
    for line in text.lines() {
        let l: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
        for n in 1..4 {
            let is_move = l.ends_with(&format!("or $a{n}, $zero, $zero"))
                || l.ends_with(&format!("move $a{n}, $zero"));
            if is_move && !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Top-level argument spans of the call whose `(` is at `open`; `None` when unbalanced. Also the `)` index.
fn arguments(t: &[char], open: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    let mut depth = 0;
    let mut start = open + 1;
    let mut out = vec![];
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    out.push((start, i));
                    return Some((out, i));
                }
            }
            ',' if depth == 1 => {
                out.push((start, i));
                start = i + 1;
            }
            ';' => return None,
            _ => {}
        }
    }
    None
}

fn trimmed(t: &[char], (a, b): (usize, usize)) -> String {
    t[a..b].iter().collect::<String>().trim().to_string()
}

/// The declaration `RET callee(PARAMS);` before `limit`: the span of its parameter list (inside the parentheses).
fn declaration(t: &[char], callee: &str, limit: usize) -> Option<(usize, usize)> {
    let name: Vec<char> = callee.chars().collect();
    let mut i = 0;
    while i + name.len() <= limit {
        if t[i..i + name.len()] == name[..]
            && (i == 0 || !is_ident(t[i - 1]))
            && t.get(i + name.len()).is_some_and(|c| !is_ident(*c))
        {
            let mut j = i + name.len();
            while j < limit && t[j].is_whitespace() {
                j += 1;
            }
            if j < limit && t[j] == '(' {
                if let Some(k) = (j + 1..limit).find(|&k| t[k] == ')') {
                    let mut m = k + 1;
                    while m < limit && t[m].is_whitespace() {
                        m += 1;
                    }
                    if m < limit && t[m] == ';' && !t[j + 1..k].contains(&'(') {
                        return Some((j + 1, k));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// The `(` matching the `)` at `close`, scanning backwards (`None` across a statement).
fn open_of(t: &[char], close: usize) -> Option<usize> {
    let mut depth = 0i32;
    for k in (0..=close).rev() {
        match t[k] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            ';' | '{' | '}' => return None,
            _ => {}
        }
    }
    None
}

/// The `)` matching the `(` at `open`, scanning forwards up to `limit` (`None` across a statement).
fn close_of(t: &[char], open: usize, limit: usize) -> Option<usize> {
    let mut depth = 0i32;
    for k in open..limit {
        match t[k] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            ';' | '{' | '}' => return None,
            _ => {}
        }
    }
    None
}

/// The parameter list (inside its parentheses) of a function-pointer type `T (*...)(PARAMS)` spanning `a..b`.
fn fn_ptr_type_params(t: &[char], a: usize, b: usize) -> Option<(usize, usize)> {
    let mut e = b;
    while e > a && t[e - 1].is_whitespace() {
        e -= 1;
    }
    if e <= a || t[e - 1] != ')' {
        return None;
    }
    let params_open = open_of(t, e - 1)?;
    if params_open < a {
        return None;
    }
    let mut p = params_open;
    while p > a && t[p - 1].is_whitespace() {
        p -= 1;
    }
    if p <= a || t[p - 1] != ')' {
        return None;
    }
    let stars_open = open_of(t, p - 1)?;
    if stars_open < a {
        return None;
    }
    let stars: String = t[stars_open + 1..p - 1].iter().filter(|c| !c.is_whitespace()).collect();
    if stars.is_empty() || !stars.chars().all(|c| c == '*') {
        return None;
    }
    Some((params_open + 1, e - 1))
}

/// The parameter list (inside its parentheses) of the function-pointer type `T (**)(PARAMS)` that the second argument
/// of the `M2C_FIELD(` whose `(` is at `open` ends with.
fn pointer_parameters(t: &[char], open: usize) -> Option<(usize, usize)> {
    let (fargs, _) = arguments(t, open)?;
    if fargs.len() != 3 {
        return None;
    }
    fn_ptr_type_params(t, fargs[1].0, fargs[1].1)
}

/// The parameter list of a cast function-pointer callee `((T (*)(PARAMS))expr)` or `(*(T (**)(PARAMS))expr)` whose
/// outer parentheses are `open..close`.
fn cast_pointer_parameters(t: &[char], open: usize, close: usize) -> Option<(usize, usize)> {
    let mut j = open + 1;
    while j < close && (t[j].is_whitespace() || t[j] == '*') {
        j += 1;
    }
    if j >= close || t[j] != '(' {
        return None;
    }
    let cast_close = close_of(t, j, close)?;
    fn_ptr_type_params(t, j + 1, cast_close)
}

type EditList = Vec<(usize, usize, Vec<char>)>;

fn spans_overlap(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

fn edits_disjoint(a: &EditList, b: &EditList) -> bool {
    !a.iter().any(|x| b.iter().any(|y| spans_overlap((x.0, x.1), (y.0, y.1))))
}

fn is_float_param(p: &str) -> bool {
    p == "f32" || p.starts_with("f32 ") || p == "float" || p.starts_with("float ")
}

fn is_float_zero(s: &str) -> bool {
    matches!(s, "0.0f" | "0.0F")
}

/// Collect single-call rewrites for `0 -> 0.0f` (`li_edits`) and `0.0f -> 0` (`move_edits`).
fn collect_edits(
    t: &[char],
    decl: (usize, usize),
    args: &[(usize, usize)],
    li_regs: &[usize],
    move_regs: &[usize],
    li_edits: &mut Vec<EditList>,
    move_edits: &mut Vec<EditList>,
) {
    let params: Vec<String> = {
        let inner = trimmed(t, decl);
        if inner.is_empty() {
            (0..args.len()).map(|_| "s32".to_string()).collect()
        } else {
            inner.split(',').map(|p| p.trim().to_string()).collect()
        }
    };
    if params.len() != args.len() || params.iter().any(|p| p == "..." || p == "void") {
        return;
    }
    for &n in li_regs {
        if n >= args.len() {
            continue;
        }
        let arg_text = trimmed(t, args[n]);
        let has_other_fzero = args.iter().enumerate().any(|(idx, &sp)| idx != n && is_float_zero(&trimmed(t, sp)));
        if arg_text == "0" {
            let mut new_params = params.clone();
            new_params[n] = "f32".to_string();
            let new_decl = (decl.0, decl.1, cs(&new_params.join(", ")));
            if has_other_fzero && !is_float_param(&params[n]) {
                // Keep `0` at the call site so IDO 7.1 does not CSE two `0.0f` literals into mtc1/mfc1.
                li_edits.push(vec![new_decl.clone()]);
            }
            li_edits.push(vec![
                new_decl,
                (args[n].0, args[n].1, cs(if n == 0 { "0.0f" } else { " 0.0f" })),
            ]);
        } else if is_float_zero(&arg_text) && is_float_param(&params[n]) && has_other_fzero {
            // Break IDO 7.1's CSE of duplicate `0.0f` arguments by passing `0` to the `f32` parameter.
            li_edits.push(vec![(args[n].0, args[n].1, cs(if n == 0 { "0" } else { " 0" }))]);
        }
    }
    for &n in move_regs {
        if n >= args.len()
            || !is_float_zero(&trimmed(t, args[n]))
            || !is_float_param(&params[n])
        {
            continue;
        }
        let mut new_params = params.clone();
        new_params[n] = "s32".to_string();
        move_edits.push(vec![
            (decl.0, decl.1, cs(&new_params.join(", "))),
            (args[n].0, args[n].1, cs(if n == 0 { "0" } else { " 0" })),
        ]);
    }
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let li_regs = li_zero_registers(asm);
    let move_regs = move_zero_registers(asm);
    if li_regs.is_empty() && move_regs.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let mut li_edits = vec![];
    let mut move_edits = vec![];
    let mut i = part.opening + 1;
    while i < part.end {
        if t[i] == '(' && i > 0 && t[i - 1] == ')' {
            // A call through a function-pointer field (`M2C_FIELD(obj, T (**)(PARAMS), K)(ARGS)`) or
            // a plain C function-pointer cast (`((T (*)(PARAMS))expr)(ARGS)` / `(*(T (**)(PARAMS))expr)(ARGS)`).
            if let Some(o) = open_of(t, i - 1) {
                let decl = if o >= 9 && t[o - 9..o].iter().collect::<String>() == "M2C_FIELD" {
                    pointer_parameters(t, o)
                } else {
                    cast_pointer_parameters(t, o, i - 1)
                };
                if let (Some(decl), Some((args, _))) = (decl, arguments(t, i)) {
                    collect_edits(t, decl, &args, &li_regs, &move_regs, &mut li_edits, &mut move_edits);
                }
            }
        } else if t[i] == '(' && i > 0 && is_ident(t[i - 1]) {
            let mut s = i;
            while s > 0 && is_ident(t[s - 1]) {
                s -= 1;
            }
            let callee: String = t[s..i].iter().collect();
            let keyword = matches!(callee.as_str(), "if" | "while" | "for" | "switch" | "return" | "sizeof");
            let direct = s == 0 || !matches!(t[s - 1], '.' | '>');
            if !keyword && direct && !callee.starts_with(|c: char| c.is_ascii_digit()) {
                if let (Some((args, _)), Some(decl)) = (arguments(t, i), declaration(t, &callee, part.opening)) {
                    collect_edits(t, decl, &args, &li_regs, &move_regs, &mut li_edits, &mut move_edits);
                }
            }
        }
        i += 1;
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |edits: &[(usize, usize, Vec<char>)]| {
        let cand = edit(source, edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };
    for e in &li_edits {
        push(e);
    }
    for e in &move_edits {
        push(e);
    }
    let mut pairs = 0;
    for a in &li_edits {
        for b in &move_edits {
            if pairs >= 8 {
                break;
            }
            if edits_disjoint(a, b) {
                let mut combined = Vec::with_capacity(a.len() + b.len());
                combined.extend(a.iter().cloned());
                combined.extend(b.iter().cloned());
                push(&combined);
                pairs += 1;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_arg_li_zero_float.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "jal func_A\nor $a1, $zero, $zero\nlw $a0, 0x18($sp)\naddiu      $a1, $zero, 0x0\njal func_B\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn unprototyped_callee_gets_a_float_parameter() {
        let src = "s32 func_B();\ns32 func_A();\nvoid f(s32 a) {\n    func_A(a, 0);\n    func_B(a + 0x80, 0);\n}\n";
        let out = run(src, ASM);
        assert!(out.iter().any(|s| s.contains("s32 func_B(s32, f32);") && s.contains("func_B(a + 0x80, 0.0f)")
            && s.contains("func_A(a, 0)")));
    }

    #[test]
    fn prototyped_callee_keeps_its_other_parameters() {
        let src = "void func_B(void *p, s32 x);\nvoid f(char *a) {\n    func_B(a, 0);\n}\n";
        let out = run(src, ASM);
        assert!(out.iter().any(|s| s.contains("void func_B(void *p, f32);") && s.contains("func_B(a, 0.0f)")));
    }

    #[test]
    fn move_form_zero_is_left_alone() {
        let src = "void func_B(void *p, s32 x);\nvoid f(char *a) {\n    func_B(a, 0);\n}\n";
        assert!(run(src, "jal func_B\nor $a1, $zero, $zero\n").is_empty());
    }

    #[test]
    fn a_function_pointer_call_gets_a_float_parameter_in_its_type() {
        let src = "void f(void *a, void *o) {\n    M2C_FIELD(o, M2C_UNK (**)(void *, M2C_UNK), 0x54)(a + 0xE28, 0);\n}\n";
        let out = run(src, ASM);
        assert!(out.iter().any(|s| s.contains("M2C_UNK (**)(void *, f32), 0x54)(a + 0xE28, 0.0f);")), "{out:?}");
    }

    #[test]
    fn a_plain_cast_function_pointer_call_gets_a_float_parameter() {
        let src = "void f(u8 *arg0, void *v) {\n    ((void (*)(s8 *, s32, u8 *))(*(s32 **)((s8 *)v + 0x54)))((s8 *)arg0 + 0x104, 0, arg0);\n}\n";
        let out = run(src, ASM);
        assert!(
            out.iter().any(|s| s.contains("((void (*)(s8 *, f32, u8 *))(*(s32 **)((s8 *)v + 0x54)))((s8 *)arg0 + 0x104, 0.0f, arg0);")),
            "{out:?}"
        );
    }

    #[test]
    fn a_dereferenced_cast_function_pointer_call_gets_a_float_parameter() {
        let src = "void f(u8 *arg0, void *v) {\n    (*(void (**)(s8 *, s32, u8 *))((s8 *)v + 0x54))((s8 *)arg0 + 0x104, 0, arg0);\n}\n";
        let out = run(src, ASM);
        assert!(
            out.iter().any(|s| s.contains("(*(void (**)(s8 *, f32, u8 *))((s8 *)v + 0x54))((s8 *)arg0 + 0x104, 0.0f, arg0);")),
            "{out:?}"
        );
    }

    #[test]
    fn move_zero_reverts_float_zero_and_pairs_with_cast_indirect_li_zero() {
        let src = "s32 func_A(s32, f32);\nvoid f(u8 *arg0) {\n    void *v;\n    func_A(arg0, 0.0f);\n    v = *(void **)((s8 *)arg0 + 0x1B4);\n    ((void (*)(s8 *, s32, u8 *))(*(s32 **)((s8 *)v + 0x54)))((s8 *)arg0 + *(s16 *)((s8 *)v + 0x50) + 0x104, 0, arg0);\n}\n";
        let out = run(src, ASM);
        assert!(
            out.iter().any(|s| s.contains("s32 func_A(s32, s32);")
                && s.contains("func_A(arg0, 0);")
                && s.contains("((void (*)(s8 *, f32, u8 *))(*(s32 **)((s8 *)v + 0x54)))((s8 *)arg0 + *(s16 *)((s8 *)v + 0x50) + 0x104, 0.0f, arg0);")),
            "{out:?}"
        );
    }

    #[test]
    fn a_pointer_call_with_another_argument_count_is_left_alone() {
        let src = "void f(void *a, void *o) {\n    M2C_FIELD(o, M2C_UNK (**)(void *), 0x54)(a + 0xE28, 0);\n}\n";
        assert!(run(src, ASM).is_empty());
    }

    #[test]
    fn sibling_fzero_emits_prototype_only_f32_retype() {
        let asm = "addiu $a0, $zero, 9\naddiu $a1, $zero, 3\naddiu $a2, $zero, 0\naddiu $a3, $zero, 0\njal func_B\n";
        let src = "void func_B(s32, s32, f32, void *, s32);\nvoid f(void) {\n    func_B(9, 3, 0.0f, 0, 0);\n}\n";
        let out = run(src, asm);
        assert!(
            out.iter().any(|s| s.contains("void func_B(s32, s32, f32, f32, s32);")
                && s.contains("func_B(9, 3, 0.0f, 0, 0);")),
            "{out:?}"
        );
    }

    #[test]
    fn duplicate_fzero_args_drop_one_to_integer_zero() {
        let asm = "addiu $a0, $zero, 9\naddiu $a1, $zero, 3\naddiu $a2, $zero, 0\naddiu $a3, $zero, 0\njal func_B\n";
        let src = "void func_B(s32, s32, f32, f32, s32);\nvoid f(void) {\n    func_B(9, 3, 0.0f, 0.0f, 0);\n}\n";
        let out = run(src, asm);
        assert!(
            out.iter().any(|s| s.contains("void func_B(s32, s32, f32, f32, s32);")
                && s.contains("func_B(9, 3, 0.0f, 0, 0);")),
            "{out:?}"
        );
    }
}
