//! Rust-only repair: drop an integer cast on a pointer/array call argument and retype that callee parameter to `void *`.
//!
//! When m2c guesses an integer parameter (`s32`, `u32`, `int`, `M2C_UNK`) on a callee prototype—even if the callee itself
//! was already matched with that integer parameter—callers pass stack arrays or addresses through an integer cast like
//! `func_802AAE40(..., (s32)sp5C, ...)`. Under IDO 7.1 `-O2`, casting a local array's address to `s32` in a call argument
//! causes uopt/ugen to allocate an extra stack slot / spill register, shifting the frame (e.g., on Aero Fighters Assault
//! `func_802C3978`: 315 -> 15, and `func_802C3744`: 318 -> 18, before the remaining stack-gap fix reaches 0).
//!
//! Purely source-driven (no matched callee required): for each candidate-owned top-level callee prototype whose parameter
//! `k` is a plain 32-bit integer type, if every call site to that callee in the function passes `(<int_type>)<ptr_expr>`
//! at position `k`—where `<ptr_expr>` is a local array, a pointer local/parameter, an address-of expression (`&x`), or a
//! pointer cast—retype parameter `k` in the local prototype to `void *` and drop the outer integer cast at every call.
use super::csource::{blank, find};
use super::integer_repair_support::split_args;
use super::pattern_repairs::{finditer, group, re, re_m, span, splice, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "callee_int_cast_ptr_arg",
    families: &["callee_int_cast_ptr_arg"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "callee_int_cast_ptr_arg";
const LIMIT: usize = 6;
const NOT_CALLS: [&str; 10] = ["if", "while", "for", "switch", "return", "sizeof", "do", "else", "case", "defined"];
const TYPE_WORDS: [&str; 23] = [
    "void", "char", "short", "int", "long", "float", "double", "signed", "unsigned", "const", "volatile", "s8", "u8", "s16", "u16",
    "s32", "u32", "s64", "u64", "f32", "f64", "struct", "union",
];

fn trim_ws(t: &[char]) -> String {
    t.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn params(list: &[char]) -> Vec<String> {
    let t = trim_ws(list);
    if t.is_empty() || t == "void" {
        return vec![];
    }
    let c = cs(&t);
    split_args(&c).into_iter().map(|(a, b)| trim_ws(&c[a..b])).collect()
}

fn param_type(p: &str) -> String {
    let p = p.trim();
    let tail = p.rfind(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(0, |i| i + 1);
    let last = &p[tail..];
    if tail == 0 || last.is_empty() || TYPE_WORDS.contains(&last) {
        return p.to_string();
    }
    let head = p[..tail].trim_end();
    if head.is_empty() || head == "struct" || head == "union" {
        return p.to_string();
    }
    head.to_string()
}

fn is_plain_int_type(t: &str) -> bool {
    let norm = t.split_whitespace().collect::<Vec<_>>().join(" ");
    matches!(
        norm.as_str(),
        "s32" | "u32" | "int" | "unsigned int" | "unsigned" | "signed int" | "signed" | "long" | "unsigned long" | "M2C_UNK" | "M2C_UNK32" | "UNK_TYPE"
    )
}

/// Find the matching closing paren for `open_paren` in blanked C source.
fn matching_paren(clean: &[char], open_paren: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &ch) in clean.iter().enumerate().skip(open_paren) {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Collect pointer parameters, pointer locals, and array locals declared inside the function.
fn collect_ptr_and_array_names(clean: &[char], fs: usize, fe: usize) -> Vec<String> {
    let mut names: Vec<String> = vec![];
    let mut add = |s: String| {
        if !s.is_empty() && !TYPE_WORDS.contains(&s.as_str()) && !names.contains(&s) {
            names.push(s);
        }
    };
    let func = &clean[fs..fe];
    if let Some(brace) = func.iter().position(|&c| c == '{') {
        // Function parameters: look inside the parameter list `(...)`.
        if let Some(open) = func[..brace].iter().position(|&c| c == '(') {
            if let Some(close) = matching_paren(func, open) {
                let plist = &func[open + 1..close];
                for (a, b) in split_args(plist) {
                    let seg = trim_ws(&plist[a..b]);
                    if seg.contains('*') || seg.contains('[') {
                        let before_bracket = seg.split('[').next().unwrap_or(&seg).trim();
                        if let Some(m) = re(r"([A-Za-z_]\w*)$").search(&cs(before_bracket), 0) {
                            add(group(&cs(before_bracket), &m, 1).iter().collect());
                        }
                    }
                }
            }
        }
        let body = &func[brace..];
        // Pointer locals: `T *name;` or `T *name = ...;`
        let ptr_re = re_m(
            r"^[ \t]*(?:(?:register|static|const|volatile|unsigned|signed)[ \t]+)*(?:(?:struct|union)[ \t]+)?[A-Za-z_]\w*[ \t]*\*+[ \t]*([A-Za-z_]\w*)[ \t]*(?:[;,=])",
        );
        for m in finditer(&ptr_re, body, 0, body.len()) {
            add(group(body, &m, 1).iter().collect());
        }
        // Array locals: `T name[...];`
        let arr_re = re_m(
            r"^[ \t]*(?:(?:register|static|const|volatile|unsigned|signed)[ \t]+)*(?:(?:struct|union)[ \t]+)?[A-Za-z_]\w*[ \t]+([A-Za-z_]\w*)[ \t]*\[",
        );
        for m in finditer(&arr_re, body, 0, body.len()) {
            add(group(body, &m, 1).iter().collect());
        }
    }
    names
}

/// If `arg` (slice of `source`, with `clean_arg` its blanked twin) is `(<int_type>)<inner>` where `<inner>` is
/// clearly a pointer or array expression with no unparenthesized binary operator outside `<inner>`, return the
/// `(start, end)` sub-slice offsets within `arg` of `<inner>`.
fn strip_int_cast_of_ptr(clean_arg: &[char], ptr_names: &[String]) -> Option<(usize, usize)> {
    let mut a = 0;
    let mut b = clean_arg.len();
    while a < b && clean_arg[a].is_whitespace() {
        a += 1;
    }
    while b > a && clean_arg[b - 1].is_whitespace() {
        b -= 1;
    }
    if a >= b || clean_arg[a] != '(' {
        return None;
    }
    let close = matching_paren(clean_arg, a)?;
    let cast_ty = trim_ws(&clean_arg[a + 1..close]);
    if !is_plain_int_type(&cast_ty) {
        return None;
    }
    let mut ia = close + 1;
    while ia < b && clean_arg[ia].is_whitespace() {
        ia += 1;
    }
    if ia >= b {
        return None;
    }
    let inner = &clean_arg[ia..b];
    if !is_pointer_expr(inner, ptr_names) {
        return None;
    }
    Some((ia, b))
}

/// Check that `expr` is a single pointer/array expression without a trailing binary operator.
fn is_pointer_expr(expr: &[char], ptr_names: &[String]) -> bool {
    let mut s = 0;
    let mut e = expr.len();
    while s < e && expr[s].is_whitespace() {
        s += 1;
    }
    while e > s && expr[e - 1].is_whitespace() {
        e -= 1;
    }
    if s >= e {
        return false;
    }
    // Strip enclosing redundant parens only if the first `(` matches the final `)`.
    if expr[s] == '(' {
        if let Some(close) = matching_paren(expr, s) {
            if close + 1 == e {
                return is_pointer_expr(&expr[s + 1..close], ptr_names);
            }
            // Pointer cast: `(T *)operand` with no top-level binary operator after the cast.
            let cast_ty = trim_ws(&expr[s + 1..close]);
            if cast_ty.contains('*') && !has_top_level_binop(&expr[close + 1..e]) {
                return true;
            }
            return false;
        }
        return false;
    }
    if has_top_level_binop(&expr[s..e]) {
        return false;
    }
    // Address-of expression: `&x`, `&x[0]`, `&p->f`
    if expr[s] == '&' && (s + 1 < e && expr[s + 1] != '&') {
        return true;
    }
    // Plain identifier of a known pointer or array local/parameter.
    let text: String = expr[s..e].iter().collect();
    ptr_names.iter().any(|n| n == &text)
}

/// True if `expr` contains any binary operator at paren/bracket depth 0 (excluding leading unary `&`, `*`, `+`, `-`).
fn has_top_level_binop(expr: &[char]) -> bool {
    let mut depth = 0i32;
    let mut seen_token = false;
    let mut i = 0;
    while i < expr.len() {
        let ch = expr[i];
        match ch {
            '(' | '[' => {
                depth += 1;
                seen_token = true;
            }
            ')' | ']' => {
                depth -= 1;
                seen_token = true;
            }
            ' ' | '\t' | '\n' | '\r' => {}
            '-' if depth == 0 && i + 1 < expr.len() && expr[i + 1] == '>' => {
                i += 1;
            }
            '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '<' | '>' | '?' | ':' | ',' | '=' if depth == 0 => {
                if seen_token {
                    return true;
                }
            }
            _ => {
                seen_token = true;
            }
        }
        i += 1;
    }
    false
}

fn called(body: &[char], name: &[char]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    for m in finditer(&re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\("), body, 0, body.len()) {
        let n = group(body, &m, 1).to_vec();
        let s: String = n.iter().collect();
        if n != name && !NOT_CALLS.contains(&s.as_str()) && !TYPE_WORDS.contains(&s.as_str()) && !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((fs, fe)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let body = &clean[fs..fe];
    let ptr_names = collect_ptr_and_array_names(&clean, fs, fe);
    let mut all_edits: Vec<Edit> = vec![];
    let mut out: Vec<(Text, Text)> = vec![];

    for callee in called(body, name) {
        let c: String = callee.iter().collect();
        let e: String = escape(&callee).iter().collect();
        let decls: Vec<_> = finditer(
            &re_m(&format!(
                r"^([ \t]*(?:(?:extern|static)[ \t]+)*)([A-Za-z_][\w \t*]*?)[ \t]*\b{e}[ \t]*\(([^(){{}};]*)\)[ \t]*;"
            )),
            &clean,
            0,
            clean.len(),
        )
        .into_iter()
        .filter(|m| span(m, 0).1 <= fs || span(m, 0).0 >= fe)
        .collect();
        let [decl] = decls.as_slice() else { continue };
        let sret = trim_ws(group(&clean, decl, 2));
        let sparams = params(group(&clean, decl, 3));
        if sparams.is_empty() {
            continue;
        }

        // Collect all call sites of `callee` in `body` with their argument spans (in `source` coordinates).
        let mut call_args: Vec<Vec<(usize, usize)>> = vec![];
        let mut arity_ok = true;
        for m in finditer(&re(&format!(r"(?<![\w.>]){e}\s*\(")), body, 0, body.len()) {
            let open = fs + span(&m, 0).1 - 1;
            let Some(close) = matching_paren(&clean, open) else {
                arity_ok = false;
                break;
            };
            let inner = &clean[open + 1..close];
            let spans: Vec<(usize, usize)> = split_args(inner)
                .into_iter()
                .map(|(a, b)| (open + 1 + a, open + 1 + b))
                .collect();
            if spans.len() != sparams.len() {
                arity_ok = false;
                break;
            }
            call_args.push(spans);
        }
        if !arity_ok || call_args.is_empty() {
            continue;
        }

        let mut types = sparams.clone();
        let mut callee_edits: Vec<Edit> = vec![];
        let mut changed = false;

        for (k, sp) in sparams.iter().enumerate() {
            if !is_plain_int_type(&param_type(sp)) {
                continue;
            }
            let mut arg_edits: Vec<Edit> = vec![];
            let mut all_match = true;
            for site in &call_args {
                let (as_, ae) = site[k];
                if let Some((ia, ib)) = strip_int_cast_of_ptr(&clean[as_..ae], &ptr_names) {
                    let repl = source[as_ + ia..as_ + ib].to_vec();
                    // Preserve leading/trailing whitespace outside the argument span.
                    let mut trim_s = as_;
                    while trim_s < ae && clean[trim_s].is_whitespace() {
                        trim_s += 1;
                    }
                    let mut trim_e = ae;
                    while trim_e > trim_s && clean[trim_e - 1].is_whitespace() {
                        trim_e -= 1;
                    }
                    arg_edits.push((trim_s, trim_e, repl));
                } else {
                    all_match = false;
                    break;
                }
            }
            if all_match {
                types[k] = "void *".to_string();
                callee_edits.extend(arg_edits);
                changed = true;
            }
        }

        if !changed {
            continue;
        }

        let list = types.join(", ");
        let star = if sret.ends_with('*') { "" } else { " " };
        let line = format!("{}{sret}{star}{c}({list});", group(source, decl, 1).iter().collect::<String>());
        callee_edits.push((span(decl, 0).0, span(decl, 0).1, cs(&line)));
        callee_edits.sort_by(|a, b| b.0.cmp(&a.0));
        out.push((cs(FAMILY), splice(source.to_vec(), &callee_edits)));
        all_edits.extend(callee_edits);
        if out.len() >= LIMIT {
            break;
        }
    }

    if out.len() > 1 {
        all_edits.sort_by(|a, b| b.0.cmp(&a.0));
        out.push((cs(FAMILY), splice(source.to_vec(), &all_edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callee_int_cast_ptr_arg.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn retypes_local_array_int_cast_arg_to_void_ptr() {
        let src = "\
void *func_802AAE40(s32, s32, s32, f32);

void func_802C3978(void *arg0) {
    f32 sp5C[16];
    func_802AAE40(*(s32 *)arg0, (s32)sp5C, 0x10, 1.0f);
    func_802AAE40(*(s32 *)arg0, (s32)sp5C, 0x10, 2.0f);
}
";
        let v = kids(src, "func_802C3978");
        assert_eq!(v.len(), 1);
        assert!(v[0].contains("void *func_802AAE40(s32, void *, s32, f32);"));
        assert!(v[0].contains("func_802AAE40(*(s32 *)arg0, sp5C, 0x10, 1.0f);"));
        assert!(v[0].contains("func_802AAE40(*(s32 *)arg0, sp5C, 0x10, 2.0f);"));
    }

    #[test]
    fn retypes_address_of_and_pointer_param_casts() {
        let src = "\
void helper(s32, u32);

void f(void *arg0) {
    s32 x;
    helper((s32)&x, (u32)arg0);
}
";
        let v = kids(src, "f");
        assert_eq!(v.len(), 1);
        assert!(v[0].contains("void helper(void *, void *);"));
        assert!(v[0].contains("helper(&x, arg0);"));
    }

    #[test]
    fn skips_plain_integer_or_arithmetic_expression() {
        let src = "\
void helper(s32, s32);

void f(void *arg0) {
    s32 n = 3;
    f32 sp5C[16];
    helper((s32)n, (s32)sp5C + 4);
}
";
        assert!(kids(src, "f").is_empty());
    }

    #[test]
    fn skips_when_not_every_call_site_casts_pointer() {
        let src = "\
void helper(s32);

void f(void) {
    f32 sp5C[16];
    helper((s32)sp5C);
    helper(0);
}
";
        assert!(kids(src, "f").is_empty());
    }
}
