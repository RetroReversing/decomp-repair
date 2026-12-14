//! Guards that only repeat their loop's own test, written as the plain `while` the game had:
//!
//! - a wait on a polled value, `if (v == G) { while (G == v) {} }`, as `while (v == G) {}` (both operand orders);
//! - m2c's guarded countdown, `if (n > 0) { i = n - 1; do { BODY } while (i-- > 0); }`, as
//!   `while (n-- > 0) { BODY }` when neither `n` nor `i` is read in the body or after the loop.
//!
//! Found on a 16-instruction delay loop built by SN64 GCC 2.8.1 (`-G0 -mips3 -O2`): the target polls a volatile
//! counter once per test (`lw; lw; bne` then an inner `lw; beq` loop with its own `lui`) and keeps the countdown in
//! `$a0` with `move $v0,$a0` before each test. The saved best had both guards (275). The wait collapsed alone
//! scored 115 (105 with the guard's operand order), the countdown alone left the extra compare; both together were
//! exact (275 -> 0). Hypothesis: the guard's extra read of the volatile global is a separate test block, and the
//! `i = n - 1` copy gives the counter a second pseudo that the target never had. The combination is offered first,
//! then each rewrite alone.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, re, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_loop_while_collapse",
    families: &["guarded_loop_while_collapse"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guarded_loop_while_collapse";
const LIMIT: usize = 8;
const OPERAND: &str = r"[A-Za-z_][\w.\[\]]*(?:->[\w.\[\]]+)*";

type Text = Vec<char>;

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn norm(t: &[char]) -> String {
    t.iter().filter(|c| !c.is_whitespace()).collect()
}

/// Whether `name` appears as a whole identifier in `t[from..to]`.
fn mentioned(t: &[char], name: &str, from: usize, to: usize) -> bool {
    let n: Vec<char> = name.chars().collect();
    let mut i = from;
    while i + n.len() <= to {
        if t[i..i + n.len()] == n[..] && (i == 0 || !is_ident(t[i - 1])) && (i + n.len() >= t.len() || !is_ident(t[i + n.len()])) {
            return true;
        }
        i += 1;
    }
    false
}

/// Each wait site: the guard's span and its two orders of `while (A op B) {}`.
fn wait_sites(source: &[char], name: &[char]) -> Vec<(usize, usize, Vec<Text>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let rx = re(&format!(
        r"\bif\s*\(\s*({OPERAND})\s*(==|!=)\s*({OPERAND})\s*\)\s*\{{\s*while\s*\(\s*({OPERAND})\s*(==|!=)\s*({OPERAND})\s*\)\s*(?:\{{\s*\}}|;)\s*\}}"
    ));
    let mut out = vec![];
    for hit in finditer(&rx, clean, part.opening, part.end) {
        let (a, op, b) = (norm(group(clean, &hit, 1)), norm(group(clean, &hit, 2)), norm(group(clean, &hit, 3)));
        let (c, op2, d) = (norm(group(clean, &hit, 4)), norm(group(clean, &hit, 5)), norm(group(clean, &hit, 6)));
        if op != op2 || !((a == c && b == d) || (a == d && b == c)) || a == b {
            continue;
        }
        let (s, e) = span(&hit, 0);
        let forms = vec![cs(&format!("while ({a} {op} {b}) {{}}")), cs(&format!("while ({b} {op} {a}) {{}}"))];
        out.push((s, e, forms));
    }
    out
}

/// Each guarded countdown: its span and `while (n-- > 0) { BODY }`, plus the counter's declaration line to drop.
fn countdown_sites(source: &[char], name: &[char]) -> Vec<Vec<Edit>> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let head = re(r"\bif\s*\(\s*([A-Za-z_]\w*)\s*>\s*0\s*\)\s*\{\s*([A-Za-z_]\w*)\s*=\s*\1\s*-\s*1\s*;\s*do\s*\{");
    let tail = re(r"\s*while\s*\(\s*([A-Za-z_]\w*)\s*--\s*(?:>|!=)\s*0\s*\)\s*;\s*\}");
    let mut out = vec![];
    for hit in finditer(&head, clean, part.opening, part.end) {
        let (s, e) = span(&hit, 0);
        let n = text(group(clean, &hit, 1));
        let i = text(group(clean, &hit, 2));
        if n == i {
            continue;
        }
        let brace = e - 1;
        let Some(body_end) = close(clean, brace, '{', '}') else { continue };
        let Some(t) = tail.match_at(clean, body_end) else { continue };
        if text(&clean[t[2].unwrap()..t[3].unwrap()]) != i {
            continue;
        }
        let end = t[1].unwrap();
        if mentioned(clean, &n, brace + 1, body_end - 1) || mentioned(clean, &i, brace + 1, body_end - 1) {
            continue;
        }
        if mentioned(clean, &n, end, part.end) || mentioned(clean, &i, end, part.end) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        // `i` elsewhere only in its own declaration line: drop that line.
        let decl = re(&format!(r"(?m)^[ \t]*[A-Za-z_][\w \t]*[ \t*]{i}[ \t]*;[ \t]*\n"));
        let mut other = false;
        let mut k = part.opening;
        while k < s {
            if mentioned(clean, &i, k, k + i.len()) {
                let line_start = clean[..k].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                match decl.match_at(clean, line_start) {
                    Some(m) if m[1].unwrap() > k && !edits.iter().any(|x| x.0 == line_start) => {
                        edits.push((line_start, m[1].unwrap(), vec![]));
                    }
                    Some(_) => {}
                    None => other = true,
                }
            }
            k += 1;
        }
        if other {
            continue;
        }
        let body = text(&source[brace + 1..body_end - 1]);
        edits.push((s, end, cs(&format!("while ({n}-- > 0) {{{body}}}"))));
        out.push(edits);
    }
    out
}

/// `variants(source, name)`: every collapse together first (with each wait order), then each alone.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let waits = wait_sites(source, name);
    let counts = countdown_sites(source, name);
    if waits.is_empty() && counts.is_empty() {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |edits: Vec<Edit>, out: &mut Vec<(Text, Text)>| {
        let child = edit(source, &edits);
        if child != source && !out.iter().any(|(_, c)| *c == child) && out.len() < LIMIT {
            out.push((cs(FAMILY), child));
        }
    };
    // The combination: the waits rewritten first, then the countdowns found again on that text.
    let combine = |order: usize| -> Text {
        let edits: Vec<Edit> = waits.iter().map(|w| (w.0, w.1, w.2[order].clone())).collect();
        let waited = edit(source, &edits);
        let again: Vec<Edit> = countdown_sites(&waited, name).into_iter().flatten().collect();
        edit(&waited, &again)
    };
    if !waits.is_empty() && !counts.is_empty() {
        for order in 0..2 {
            let child = combine(order);
            if child != source && !out.iter().any(|(_, c)| *c == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    for order in 0..2 {
        let edits: Vec<Edit> = waits.iter().map(|w| (w.0, w.1, w.2[order].clone())).collect();
        if !edits.is_empty() {
            push(edits, &mut out);
        }
    }
    for c in &counts {
        push(c.clone(), &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_loop_while_collapse.variants" => Some(list(&variants(&text_of(a[0]), &text_of(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

fn text_of(s: &str) -> Text {
    super::fmt::text(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = "extern volatile s32 D_8009DE10;\n\nvoid func_80052A5C(s32 arg0) {\n    s32 i;\n    s32 v;\n\n    if (arg0 > 0) {\n        i = arg0 - 1;\n        do {\n            v = D_8009DE10;\n            if (v == D_8009DE10) {\n                while (D_8009DE10 == v) {}\n            }\n        } while (i-- > 0);\n    }\n}\n";

    #[test]
    fn collapses_both_guards_together_first() {
        let out = variants(&cs(SAVED), &cs("func_80052A5C"));
        let first: String = out[0].1.iter().collect();
        assert!(first.contains("while (arg0-- > 0) {"), "{first}");
        assert!(first.contains("while (v == D_8009DE10) {}"), "{first}");
        assert!(!first.contains("if ("), "{first}");
        assert!(!first.contains("s32 i;"), "{first}");
        // each alone too
        assert!(out.iter().any(|(_, c)| {
            let c: String = c.iter().collect();
            c.contains("i = arg0 - 1;") && c.contains("while (v == D_8009DE10) {}")
        }));
        assert!(out.iter().any(|(_, c)| {
            let c: String = c.iter().collect();
            c.contains("while (arg0-- > 0) {") && c.contains("if (v == D_8009DE10)")
        }));
    }

    #[test]
    fn keeps_a_countdown_whose_argument_is_read_after() {
        let src = "void f(s32 n) {\n    s32 i;\n    if (n > 0) {\n        i = n - 1;\n        do {\n            g();\n        } while (i-- > 0);\n    }\n    h(n);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn keeps_a_guard_with_another_test() {
        let src = "void f(s32 v) {\n    if (v == A) {\n        while (B == v) {}\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
