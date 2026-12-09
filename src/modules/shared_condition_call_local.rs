//! shared_condition_call_local: one call tested in the conditions of two or more separate `if` statements
//! (`if (fabsf(dx * dx + dz * dz) < n)` in a switch arm, the same `fabsf(...)` against another bound after the switch),
//! its result kept in one function-level local that every site sets just before its test.
//!
//! A call's value tested where it is made is a pseudo born and dead in one block, so local-alloc.c ties the call's
//! result (`abs.s`) to its operand's register and ranks the operand's chain by its own references. One local the
//! function sets in two blocks is a global pseudo: `combine_regs` refuses to tie a register that has no local quantity,
//! the operand's chain loses the reference, and the block's other short values take the low registers first. An SN GCC
//! 2.8.1 `-O2` N64 script interpreter (745 instructions) had `abs.s $f2, $f1` in one arm, and after the switch the
//! distance chain in `$f2` with the squared bound in `$f1`, where both inline tests gave `abs.s $f1, $f1` and the two
//! registers swapped: one `dist` set at both sites fixed all eleven rows at once (a function-level `dx`/`dz`, a block
//! `d` of the sum, the helper as a macro or an inline function all left them). Each site alone keeps its value block-local,
//! so the child sets every site of one call together. Observed on one function.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, group, re, slice, slice_from, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shared_condition_call_local",
    families: &["shared_condition_call_local"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "shared_condition_call_local";
const LIMIT: usize = 4;
const TYPES: &str = r"(?:unsigned\s+(?:char|short|int|long)|signed\s+(?:char|short|int|long)|[su](?:8|16|32|64)|f32|f64|float|double|char|short|int|long)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// One test of the call: the `if` keyword's position, the call's span in the text, and the call as written.
#[derive(Clone, Debug)]
struct Site {
    at: usize,
    call: (usize, usize),
    text: String,
}

/// The type a call returns, from a prototype or definition in the file; the float builtins GCC folds when nothing in the
/// file declares them. `None` for `void`, a pointer or anything not a plain scalar.
fn returns(clean: &[char], callee: &str) -> Option<String> {
    let pattern = format!(r"(?:\A|(?<=[;{{}}\n]))\s*(?:extern\s+|static\s+)?({TYPES})\s+{}\s*\(", st(&escape(&cs(callee))));
    if let Some(m) = re(&pattern).search(clean, 0) {
        return Some(st(group(clean, &m, 1)).split_whitespace().collect::<Vec<_>>().join(" "));
    }
    match callee {
        "__builtin_fabsf" | "fabsf" | "__builtin_sqrtf" | "sqrtf" => Some("f32".into()),
        "__builtin_fabs" | "fabs" | "__builtin_sqrt" | "sqrt" => Some("f64".into()),
        _ => None,
    }
}

/// Every `if` statement (not an `else if`, not the unbraced body of another statement) whose whole condition is one
/// comparison with a call as one operand: `if (f(x) < y)` or `if (y >= f(x))`. Short-circuit operators and `?:` leave it
/// out: the call would no longer run exactly when the test does.
fn sites(clean: &[char], source: &[char], lo: usize, hi: usize) -> Vec<(String, Site)> {
    let keyword = re(r"(?<![\w])if\s*\(");
    let call_at_start = re(&format!(r"^\s*({IDENT})\s*\("));
    let compare = re(r"^\s*(?:<=|>=|==|!=|<(?!<)|>(?!>))");
    let call_at_end = re(&format!(r"(?:<=|>=|==|!=|(?<![<-])<|(?<![>-])>)\s*({IDENT})\s*\($"));
    let mut out = vec![];
    for m in keyword.find_all(slice(clean, lo, hi)) {
        let at = lo + m[0].unwrap();
        let before = slice(clean, lo.saturating_sub(1), at).iter().rposition(|c| !c.is_whitespace());
        match before.map(|p| clean[lo.saturating_sub(1) + p]) {
            Some(';' | '{' | '}' | ':') => {}
            _ => continue,
        }
        let open = lo + m[1].unwrap() - 1;
        let Some(end) = close_paren(clean, open) else { continue };
        if end > hi {
            continue;
        }
        let (c0, c1) = (open + 1, end - 1);
        let condition = slice(clean, c0, c1);
        let text = st(condition);
        if text.contains("&&") || text.contains("||") || text.contains('?') {
            continue;
        }
        let mut call = None;
        if let Some(c) = call_at_start.search(condition, 0) {
            let paren = c0 + c[1].unwrap() - 1;
            if let Some(stop) = close_paren(clean, paren) {
                if compare.search(slice(clean, stop, c1), 0).is_some() {
                    call = Some((c0 + c[2].unwrap(), stop, st(group(condition, &c, 1))));
                }
            }
        }
        if call.is_none() && condition.last() == Some(&')') {
            // the call is the right-hand operand: walk back to its `(`
            let mut depth = 0i64;
            let mut start = None;
            for i in (c0..c1).rev() {
                depth += (clean[i] == ')') as i64 - (clean[i] == '(') as i64;
                if depth == 0 {
                    start = Some(i);
                    break;
                }
            }
            if let Some(paren) = start {
                if let Some(e) = call_at_end.search(slice(clean, c0, paren + 1), 0) {
                    // the left operand is plain: `f(a) < g(b)` has no single call to keep
                    if !slice(clean, c0, c0 + e[0].unwrap()).contains(&'(') {
                        call = Some((c0 + e[2].unwrap(), c1, st(group(slice(clean, c0, paren + 1), &e, 1))));
                    }
                }
            }
        }
        let Some((s, e, callee)) = call else { continue };
        let written: String = st(slice(source, s, e));
        let key: String = written.chars().filter(|c| !c.is_whitespace()).collect();
        out.push((format!("{callee}\u{0}{key}"), Site { at, call: (s, e), text: written }));
    }
    out
}

/// A name the function does not use yet, after the callee (`__builtin_fabsf` gives `fabsf_value`).
fn fresh(clean: &[char], callee: &str) -> String {
    let base = callee.trim_start_matches('_').trim_start_matches("builtin_");
    let base = if base.is_empty() { "call" } else { base };
    for n in 0..100 {
        let name = if n == 0 { format!("{base}_value") } else { format!("{base}_value{n}") };
        if re(&format!(r"(?<![\w]){name}(?![\w])")).search(clean, 0).is_none() {
            return name;
        }
    }
    format!("{base}_value_shared")
}

/// The indentation of the line that holds `at` when only whitespace precedes it there.
fn indent(source: &[char], at: usize) -> Option<String> {
    let first = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let lead = slice(source, first, at);
    lead.iter().all(|c| *c == ' ' || *c == '\t').then(|| st(lead))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let found = sites(clean, source, lo, hi);
    let mut keys: Vec<&String> = vec![];
    for (key, _) in &found {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    // where the declaration goes: the start of the body's first line with code
    let Some(first) = slice(clean, lo, hi).iter().position(|c| !c.is_whitespace()).map(|p| lo + p) else { return vec![] };
    let Some(body_indent) = indent(source, first) else { return vec![] };
    let line_start = first - body_indent.chars().count();
    let mut out: Vec<(String, Text)> = vec![];
    for key in keys {
        let group_sites: Vec<&Site> = found.iter().filter(|(k, _)| k == key).map(|(_, s)| s).collect();
        if group_sites.len() < 2 {
            continue;
        }
        let callee = key.split('\u{0}').next().unwrap_or("");
        let Some(kind) = returns(&clean[..part.opening], callee).or_else(|| returns(slice_from(clean, part.end), callee)) else {
            continue;
        };
        let local = fresh(clean, callee);
        let mut edits: Vec<Edit> = vec![(line_start, line_start, cs(&format!("{body_indent}{kind} {local};\n")))];
        let mut ok = true;
        for site in &group_sites {
            let Some(pad) = indent(source, site.at) else {
                ok = false;
                break;
            };
            edits.push((site.at, site.at, cs(&format!("{local} = {};\n{pad}", site.text))));
            edits.push((site.call.0, site.call.1, cs(&local)));
        }
        if !ok {
            continue;
        }
        let text = edit(source, &edits);
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY.to_string(), text));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_condition_call_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "f32 __builtin_fabsf(f32);\n\ns32 f(Rec *s, Rec *p, s32 k) {\n    s32 hit;\n\n    hit = 0;\n    switch (k) {\n    case 1: {\n        f32 dx = p->x - s->x;\n        f32 n = (f32)(k * k);\n        if (__builtin_fabsf(dx * dx + 1.0f) < n) {\n            hit = 1;\n        }\n        break;\n    }\n    }\n    if (s->r != 0.0f) {\n        f32 dx = p->x - s->x;\n        if (__builtin_fabsf(dx * dx + 1.0f) < s->r * s->r) {\n            hit = 2;\n        }\n    }\n    return hit;\n}\n";

    #[test]
    fn both_tests_of_the_call_set_one_function_local() {
        let k = kids(SRC);
        assert_eq!(k.len(), 1, "{k:?}");
        let c = &k[0];
        assert!(c.starts_with("f32 __builtin_fabsf(f32);\n\ns32 f(Rec *s, Rec *p, s32 k) {\n    f32 fabsf_value;\n    s32 hit;\n"), "{c}");
        assert!(c.contains("        fabsf_value = __builtin_fabsf(dx * dx + 1.0f);\n        if (fabsf_value < n) {\n"), "{c}");
        assert!(c.contains("        fabsf_value = __builtin_fabsf(dx * dx + 1.0f);\n        if (fabsf_value < s->r * s->r) {\n"), "{c}");
    }

    #[test]
    fn a_call_on_the_right_and_a_prototype_type() {
        let src = "s16 g(s32);\nvoid f(s32 a) {\n    if (a > g(a + 1)) {\n        h();\n    }\n    if (3 <= g(a+1)) {\n        h();\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("    s16 g_value;\n    g_value = g(a + 1);\n    if (a > g_value) {\n"), "{}", k[0]);
        assert!(k[0].contains("    g_value = g(a+1);\n    if (3 <= g_value) {\n"), "{}", k[0]);
    }

    #[test]
    fn one_test_an_else_if_or_a_short_circuit_is_left_alone() {
        // a single site keeps its value block-local: nothing to share
        assert!(kids("f32 __builtin_fabsf(f32);\nvoid f(f32 x) {\n    if (__builtin_fabsf(x) < 1.0f) {\n        h();\n    }\n}\n").is_empty());
        // `else if` would need a block; `&&` runs the call only sometimes
        let src = "f32 __builtin_fabsf(f32);\nvoid f(f32 x, s32 c) {\n    if (c) {\n        h();\n    } else if (__builtin_fabsf(x) < 1.0f) {\n        h();\n    }\n    if (c && __builtin_fabsf(x) < 2.0f) {\n        h();\n    }\n    if (__builtin_fabsf(x) < 3.0f) {\n        h();\n    }\n}\n";
        assert!(kids(src).is_empty(), "{:?}", kids(src));
        // a void callee has no value to keep
        assert!(kids("void g(s32);\nvoid f(s32 a) {\n    if (g(a) < 1) {\n    }\n    if (g(a) < 2) {\n    }\n}\n").is_empty());
    }
}
