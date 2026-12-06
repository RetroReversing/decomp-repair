//! Rust-only repair: a call argument `0` that the target loads as `addiu $aN, $zero, 0` is a `0.0f` passed to an
//! `f32` parameter.
//!
//! IDO 7.1 loads an integer zero argument as `move $aN, $zero` (`or`), but the bits of a float zero headed for an
//! integer argument register (a float after an integer argument) as `li $aN, 0`, which is `addiu $aN, $zero, 0`.
//! An N64 game built as C++ had two calls stuck at 200 on that one row (one of them a virtual call); retyping the
//! callee's parameter to `f32` and passing `0.0f` matched both. Writing `(s16)0`, `(void *)0`, an enum, a zero local
//! or `'\0'` all stay `move`. Only direct calls are rewritten here: the callee's prototype (or a new one when it is
//! declared `T f();`) gets `f32` at that position, the call `0.0f`.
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

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let regs = li_zero_registers(asm);
    if regs.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut i = part.opening + 1;
    while i < part.end {
        if t[i] == '(' && i > 0 && is_ident(t[i - 1]) {
            let mut s = i;
            while s > 0 && is_ident(t[s - 1]) {
                s -= 1;
            }
            let callee: String = t[s..i].iter().collect();
            let keyword = matches!(callee.as_str(), "if" | "while" | "for" | "switch" | "return" | "sizeof");
            let direct = s == 0 || !matches!(t[s - 1], '.' | '>');
            if !keyword && direct && !callee.starts_with(|c: char| c.is_ascii_digit()) {
                if let (Some((args, _)), Some(decl)) = (arguments(t, i), declaration(t, &callee, part.opening)) {
                    for &n in &regs {
                        if n >= args.len() || trimmed(t, args[n]) != "0" {
                            continue;
                        }
                        let params: Vec<String> = {
                            let inner = trimmed(t, decl);
                            if inner.is_empty() {
                                (0..args.len()).map(|_| "s32".to_string()).collect()
                            } else {
                                inner.split(',').map(|p| p.trim().to_string()).collect()
                            }
                        };
                        if params.len() != args.len() || params.iter().any(|p| p == "..." || p == "void") {
                            continue;
                        }
                        let mut new_params = params.clone();
                        new_params[n] = "f32".to_string();
                        let edits = vec![
                            (decl.0, decl.1, cs(&new_params.join(", "))),
                            (args[n].0, args[n].1, cs(if n == 0 { "0.0f" } else { " 0.0f" })),
                        ];
                        let cand = edit(source, &edits);
                        if cand != source && seen.insert(cand.clone()) {
                            out.push((cs(FAMILY), cand));
                        }
                    }
                }
            }
        }
        i += 1;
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
}
