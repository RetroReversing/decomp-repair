//! byte_sign_test.py: a byte's (or halfword's) sign bit tested as `& 0x80` (`& 0x8000`), written as a signed value
//! compared with zero. `variants(source, name, arch)`; `arch` other than `mips` gives nothing.
use super::csource::find;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape, rx};

const FAMILY: &str = "byte_sign_test";
const HALFWORD: &str = "halfword_sign_test";
const UNSIGNED: &str = r"(?:u8|unsigned\s+char)";
const SIGNED: &str = r"(?:s8|signed\s+char)";

type Text = Vec<char>;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name, arch='mips')`.
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Vec<(String, Text)> {
    if arch != cs("mips").as_slice() || find(source, name).is_none() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let mut out: Vec<(String, Text)> = vec![];
    let decl_re = re_m(&format!(r"^[ \t]*({UNSIGNED}|{SIGNED})[ \t]+([A-Za-z_]\w*)[ \t]*;"));
    let unsigned_re = re(UNSIGNED);
    let region = slice(&part.clean, part.opening, part.end);
    for declaration in finditer(&decl_re, region, 0, region.len()) {
        let local = group(region, &declaration, 2).to_vec();
        let body = slice(&part.clean, part.opening + 1, part.end - 1);
        let esc = escape(&local);
        let tests = sign_tests(body, &esc, r"(?:0x80|128)");
        let masks_re = rx(&[&cs(r"\b"), &esc, &cs(r"\s*&\s*(?:0x80|128)\b")], 0);
        let masks = finditer(&masks_re, body, 0, body.len()).len();
        if tests.is_empty() || masks != tests.len() {
            continue;
        }
        let mut edits: Vec<Edit> = tests.iter().map(|test| test.edit(part.opening + 1, &local)).collect();
        let kind = group(region, &declaration, 1);
        if unsigned_re.match_at(kind, 0).is_some() {
            let start = part.opening + span(&declaration, 1).0;
            edits.push((start, start + kind.len(), cs("s8")));
        }
        let child = edit(source, &edits);
        if child != source {
            out.push((FAMILY.to_string(), child));
        }
    }
    // A signed byte parameter tested the same way (`s8 arg1` ... `if (arg1 & 0x80)`): a 0x48-step angle wrap,
    // SN GCC 2.7.2 -O1, `bgez` on the shifted byte for `< 0` where `& 0x80` gave `andi` (400 -> 0).
    let head = slice(&part.clean, 0, part.opening);
    let params_re = re(&format!(r"[(,]\s*{SIGNED}\s+([A-Za-z_]\w*)\s*(?=[,)])"));
    let body = slice(&part.clean, part.opening + 1, part.end - 1);
    for param in finditer(&params_re, head, 0, head.len()) {
        let local = group(head, &param, 1).to_vec();
        let esc = escape(&local);
        let tests = sign_tests(body, &esc, r"(?:0x80|128)");
        let masks_re = rx(&[&cs(r"\b"), &esc, &cs(r"\s*&\s*(?:0x80|128)\b")], 0);
        if tests.is_empty() || finditer(&masks_re, body, 0, body.len()).len() != tests.len() {
            continue;
        }
        let edits: Vec<Edit> = tests.iter().map(|test| test.edit(part.opening + 1, &local)).collect();
        let child = edit(source, &edits);
        if child != source {
            out.push((FAMILY.to_string(), child));
        }
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for o in out {
        if !seen.contains(&o) {
            seen.push(o);
        }
    }
    seen.truncate(6);
    seen.extend(halfwords(source, &part));
    seen
}

/// One `LOCAL & sign` term of a condition, with its `!` and parentheses, as a span of the body.
struct SignTest {
    start: usize,
    end: usize,
    negated: bool,
    /// The term is the whole condition of an `if` or `while`, whose own parentheses stay around the comparison.
    whole: bool,
}

impl SignTest {
    /// The term rewritten as `value` compared with zero; `at` is where the body starts in the source.
    fn edit(&self, at: usize, value: &[char]) -> Edit {
        let op = if self.negated { ">=" } else { "<" };
        let inner = join(&[value, &cs(" "), &cs(op), &cs(" 0")]);
        let text = if self.whole { inner } else { join(&[&cs("("), &inner, &cs(")")]) };
        (at + self.start, at + self.end, text)
    }
}

/// Every `name & mask` in `body` that stands as a truth value: a condition of its own or one operand of `&&`/`||`,
/// possibly parenthesised and negated. Read by the parentheses around the term, so `if (!(v & 0x8000) && ...)` keeps
/// the `if`'s own.
fn sign_tests(body: &[char], name: &[char], mask: &str) -> Vec<SignTest> {
    let term = rx(&[&cs(r"(?<![\w.>])"), name, &cs(r"\s*&\s*"), &cs(mask), &cs(r"(?!\w)")], 0);
    let before = |at: usize| (0..at).rev().find(|&i| !body[i].is_whitespace());
    let after = |at: usize| (at..body.len()).find(|&i| !body[i].is_whitespace());
    let opens_condition = |paren: usize| {
        let head: String = body[..paren].iter().collect();
        let head = head.trim_end();
        ["if", "while"].iter().any(|k| head.strip_suffix(k).is_some_and(|h| !h.ends_with(|c: char| c.is_alphanumeric() || c == '_')))
    };
    let joined = |at: Option<usize>, side: usize| at.is_some_and(|i| matches!(body[i], '&' | '|') && body.get(if side == 0 { i.wrapping_sub(1) } else { i + 1 }) == Some(&body[i]));
    let mut out = vec![];
    for hit in finditer(&term, body, 0, body.len()) {
        let (mut start, mut end) = span(&hit, 0);
        let (mut negated, mut whole) = (false, false);
        // the term's own parentheses, then its `!`
        if let (Some(open), Some(close)) = (before(start), after(end)) {
            if body[open] == '(' && body[close] == ')' {
                if opens_condition(open) {
                    whole = true;
                } else {
                    (start, end) = (open, close + 1);
                    if let Some(bang) = before(start).filter(|&i| body[i] == '!') {
                        (start, negated) = (bang, true);
                    }
                }
            }
        }
        if !whole {
            let (left, right) = (before(start), after(end));
            let condition = left.is_some_and(|i| body[i] == '(' && opens_condition(i)) && right.is_some_and(|i| body[i] == ')');
            let operand = (left.is_some_and(|i| body[i] == '(') || joined(left, 0)) && (right.is_some_and(|i| body[i] == ')') || joined(right, 1));
            if !condition && !operand {
                continue;
            }
            whole = condition;
        }
        out.push(SignTest { start, end, negated, whole });
    }
    out
}

/// `_halfwords`: each 16-bit local's `& 0x8000` conditions written as the signed halfword compared with zero.
fn halfwords(source: &[char], part: &View) -> Vec<(String, Text)> {
    let body = slice(&part.clean, part.opening + 1, part.end - 1);
    let decl = re_m(r"^[ \t]*(?:u16|s16|unsigned\s+short|short)[ \t]+([A-Za-z_]\w*)[ \t]*;");
    let mut locals: Vec<Text> = vec![];
    for m in finditer(&decl, body, 0, body.len()) {
        let l = group(body, &m, 1).to_vec();
        if !locals.contains(&l) {
            locals.push(l);
        }
    }
    let mut out = vec![];
    for local in locals {
        let value = join(&[&cs("(s16) "), &local]);
        let edits: Vec<Edit> = sign_tests(body, &local, r"(?:0x8000|32768)[uU]?").iter().map(|test| test.edit(part.opening + 1, &value)).collect();
        if !edits.is_empty() {
            out.push((HALFWORD.to_string(), edit(source, &edits)));
        }
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_sign_test.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs("mips")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn signed_byte_parameter_sign_test() {
        let src = "void f(s16 i, s8 v) {\n    s8 w;\n    w = v;\n    if (v & 0x80) {\n        w = v + 0x48;\n    }\n    T[i] = w;\n}\n";
        let out = run(src);
        assert!(out.iter().any(|c| c.contains("if (v < 0) {")), "{out:?}");
    }

    #[test]
    fn a_sign_test_that_is_one_conjunct_keeps_the_ifs_parenthesis() {
        let src = "void f(void) {\n    s16 v;\n    v = g();\n    if (!(v & 0x8000) && (h() <= 0)) {\n        k();\n    }\n    while (i && (v & 0x8000)) {\n        k();\n    }\n}\n";
        let out = run(src);
        assert!(out.iter().any(|c| c.contains("if (((s16) v >= 0) && (h() <= 0)) {") && c.contains("while (i && ((s16) v < 0)) {")), "{out:?}");
        let whole = run("void f(void) {\n    s16 v;\n    v = g();\n    if (!(v & 0x8000)) {\n        k();\n    }\n}\n");
        assert!(whole.iter().any(|c| c.contains("if ((s16) v >= 0) {")), "{whole:?}");
    }

    #[test]
    fn unsigned_byte_parameter_left_alone() {
        assert!(run("void f(u8 v) {\n    if (v & 0x80) {\n        g();\n    }\n}\n").is_empty());
    }
}
