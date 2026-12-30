//! read_before_assign_repairs.py: a local that m2c's draft reads before its first assignment, the assignment moved up to that read.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, group, re, re_m, rstrip, slice, slice_from, span};
use super::integer_repair_support::{address_taken, view, View};
use super::statement_across_call::own_word;
use super::wave3_m_util::sub;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "read_before_assign";

const KEYWORDS: [&str; 32] = ["auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float", "for", "goto", "if", "int",
    "long", "register", "return", "short", "signed", "sizeof", "static", "struct", "switch", "typedef", "union", "unsigned", "void", "volatile", "while"];

fn keyword(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    KEYWORDS.contains(&s.as_str())
}

fn starts_with(t: &[char], p: &str) -> bool {
    super::csource::starts_at(t, 0, p)
}

/// `_statements(clean, opening, end)`: top-level statement `(start, stop)` spans.
fn statements(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    let (mut i, mut start, mut paren) = (opening + 1, opening + 1, 0i64);
    while i < end {
        let c = clean[i];
        if c == '(' {
            paren += 1;
        } else if c == ')' {
            paren -= 1;
        } else if c == '{' && paren == 0 {
            let Some(stop) = close(clean, i, '{', '}') else { return vec![] };
            i = stop;
            let rest = slice(clean, i, end);
            let follow = super::pattern_repairs::lstrip(rest);
            if starts_with(follow, "else") || starts_with(follow, "while") {
                continue;
            }
            spans.push((start, i));
            start = i;
            continue;
        } else if c == ';' && paren == 0 {
            spans.push((start, i + 1));
            start = i + 1;
        }
        i += 1;
    }
    spans.into_iter().filter(|&(a, b)| !strip(slice(clean, a, b)).is_empty()).collect()
}

/// `_assigned(text, var)`.
fn assigned(text: &[char], var: &[char]) -> bool {
    let v: String = escape(var).iter().collect();
    re(&format!(r"(?<![\w.>]){v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(text, 0).is_some()
        || re(&format!(r"(?:\+\+|--)\s*{v}\b|\b{v}\s*(?:\+\+|--)")).search(text, 0).is_some()
}

fn index_of(t: &[char], c: char) -> usize {
    t.iter().position(|&x| x == c).unwrap()
}

/// Whether `text` calls nothing and stores only into this function's own words: memory reads the same after it.
fn writes_only_locals(part: &View, text: &[char]) -> bool {
    if re(r"\b(?!M2C_FIELD\b|if\b|for\b|while\b|switch\b|sizeof\b)[A-Za-z_]\w*\s*\(|\)\s*\(").search(text, 0).is_some() {
        return false;
    }
    re(r"\+\+|--|(?<![=!<>])(?:<<|>>|[-+*/%&|^])?=(?!=)").find_all(text).iter().all(|m| {
        let before = &text[..m[0].unwrap()];
        let start = before.iter().rposition(|c| matches!(c, ';' | '{' | '}' | ')')).map_or(0, |p| p + 1);
        let lhs: String = before[start..].iter().collect();
        own_word(part, lhs.trim()).is_some()
    })
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = match close(&clean, opening, '{', '}') { Some(e) if e != 0 => e - 1, _ => return vec![] };
    let stmts = statements(&clean, opening, end);
    let decl_re = re(r"(?:(?:register\s+|static\s+|volatile\s+|const\s+|unsigned\s+|signed\s+)*(?:struct\s+|union\s+|enum\s+)?[A-Za-z_]\w*[\s*]+([A-Za-z_]\w*)\s*(?:\[[^\]]*\]\s*)*;)\Z");
    let mut declared: Vec<Text> = vec![];
    let mut first_code: Option<usize> = None;
    for (index, &(a, b)) in stmts.iter().enumerate() {
        let text = strip(slice(&clean, a, b));
        let decl = decl_re.match_at(text, 0);
        match decl {
            Some(m) if !keyword(group(text, &m, 1)) => declared.push(group(text, &m, 1).to_vec()),
            // A declaration the pattern above does not read (`s32 a, b;`, `u16 i = 0;`, `Fn (*call)(void *);`, a
            // struct's body) is still not code: counted as the first statement, it made every declaration after it a
            // place to move an assignment to, above the locals it names (45,651 of 48,666 measured trials did not
            // compile).
            _ if super::candidate_shape::declaration(text) => {}
            _ => {
                if first_code.is_none() { first_code = Some(index); }
            }
        }
    }
    let Some(first_code) = first_code else { return vec![] };
    let ident = re(r"[A-Za-z_]\w*");
    let mut result: Vec<(Text, Text)> = vec![];
    for var in &declared {
        let v: String = escape(var).iter().collect();
        let word = re(&format!(r"\b{v}\b"));
        let assign = re(&format!(r"\s*{v}\s*=(?!=)"));
        let (mut first_read, mut first_assign): (Option<usize>, Option<usize>) = (None, None);
        for index in first_code..stmts.len() {
            let (a, b) = stmts[index];
            let text = slice(&clean, a, b);
            if assign.match_at(text, 0).is_some() && rstrip(text).last() == Some(&';') && first_assign.is_none() {
                let rhs = slice_from(text, index_of(text, '=') + 1);
                if word.search(rhs, 0).is_some() { break; }
                first_assign = Some(index);
                break;
            }
            if word.search(text, 0).is_some() && first_read.is_none() {
                first_read = Some(index);
            }
        }
        let (Some(first_assign), Some(first_read)) = (first_assign, first_read) else { continue };
        let (a, b) = stmts[first_assign];
        let moved = strip(slice(source, a, b)).to_vec();
        let clean_stmt = slice(&clean, a, b);
        let rhs_all = slice_from(clean_stmt, index_of(clean_stmt, '=') + 1);
        let rhs_names: BTreeSet<Text> = ident.find_all(rhs_all).iter().map(|m| group(rhs_all, m, 0).to_vec()).filter(|n| !keyword(n)).collect();
        // A call or a step stays where it is, and a local whose address is handed out is written by whoever holds it.
        let Some(part) = view(source, name) else { continue };
        let spelled: String = var.iter().collect();
        let steps = re(r"\+\+|--|(?<![=!<>])=(?!=)|\b(?!M2C_FIELD\b|sizeof\b)[A-Za-z_]\w*\s*\(");
        let cast = re(r"\(\s*(?:[su](?:8|16|32)|f32|f64|int|unsigned|void)\s*\**\s*\)");
        let plain = sub(&cast, &[], rhs_all, 0);
        if address_taken(part.body(), &cs(&spelled)) || steps.search(&plain, 0).is_some() {
            continue;
        }
        // Read from anywhere but this function's own words, it is the same value above a statement only when that
        // statement neither calls nor stores anywhere but in a local.
        let steady = re(r"->|\.[A-Za-z_]|\[|M2C_|(?:^|[(+\-*/%&|^<>=!~,?:])\s*\*").search(&plain, 0).is_none()
            && rhs_names.iter().all(|n| {
                let n: String = n.iter().collect();
                // the address of a local or a global is the same everywhere
                matches!(n.as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "f32" | "NULL")
                    || own_word(&part, &n).is_some()
                    || re(&format!(r"(?:^|[(=,+\-])\s*(?&)\s*{n}\b(?!\s*(?:\.|->|\[))")).find_all(&plain).len()
                        == re(&format!(r"\b{n}\b")).find_all(&plain).len()
            });
        let mut targets = vec![first_read];
        if first_code != first_read { targets.push(first_code); }
        for target in targets {
            let mut between: Text = vec![];
            for &(x, y) in &stmts[target..first_assign] {
                between.extend_from_slice(slice(&clean, x, y));
            }
            if rhs_names.iter().any(|other| assigned(&between, other)) || assigned(&between, var) { continue; }
            if !steady && !writes_only_locals(&part, &between) { continue; }
            if re_m(r"\b(?:goto|return|break|continue)\b|^\s*\w+\s*:(?!:)").search(&between, 0).is_some() { continue; }
            if between.iter().any(|&c| c == '{' || c == '}') && target != first_read { continue; }
            // C89: nothing may be moved to ahead of a declaration (a block-scoped one later in the function counts)
            if stmts[target..first_assign].iter().any(|&(x, y)| super::candidate_shape::declaration(slice(&clean, x, y))) { continue; }
            let ta = stmts[target].0;
            let stripped = slice(source, ta, stmts[target].1);
            let lead = stripped.iter().take_while(|&&c| py_isspace(c)).count();
            let indent = &stripped[..lead];
            let insert = ta + lead;
            let line_indent: &[char] = match indent.iter().rposition(|&c| c == '\n') { Some(p) => &indent[p + 1..], None => indent };
            let mut text: Text = slice(source, 0, insert).to_vec();
            text.extend_from_slice(&moved);
            text.push('\n');
            text.extend_from_slice(line_indent);
            text.extend_from_slice(slice(source, insert, a));
            text.extend_from_slice(slice_from(source, b));
            if text != source && !result.iter().any(|(_, t)| *t == text) {
                result.push((cs(FAMILY), text));
            }
        }
    }
    let _ = span;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "read_before_assign_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, text)| text.iter().collect()).collect()
    }

    #[test]
    fn the_assignment_moves_up_to_the_read() {
        let source = "void f(s32 a) {\n    s32 x;\n    s32 y;\n    y = x + 1;\n    x = a;\n    g(y);\n}\n";
        let found = run(source);
        assert_eq!(found, vec!["void f(s32 a) {\n    s32 x;\n    s32 y;\n    x = a;\n    y = x + 1;\n    g(y);\n}\n".to_string()]);
    }

    #[test]
    fn never_above_a_declaration() {
        // each of these declarations used to count as the first statement
        for extra in ["s32 p, q;", "u16 i = 0;", "Fn (*call)(void *);", "struct { s32 a; s32 b; } pair;", "Mesh *mesh = a->mesh;"] {
            let source = format!("void f(Thing *a) {{\n    s32 x;\n    {extra}\n    s32 y;\n    s32 z;\n    y = x + 1;\n    x = a->n;\n    g(y);\n}}\n");
            let found = run(&source);
            assert!(!found.is_empty(), "{extra}");
            for text in found {
                assert!(super::super::candidate_shape::problems(&cs(&source), &cs(&text), &cs("f")).is_empty(), "{extra}: {text}");
            }
        }
    }

    #[test]
    fn a_value_that_would_differ_there_stays() {
        let src = |read: &str, set: &str| format!("void f(s32 *p, s32 a) {{\n    s32 x;\n    s32 y;\n    {read}\n    x = {set};\n    g(y, x);\n}}\n");
        assert!(!run(&src("y = x + 1;", "*p")).is_empty());
        for (read, set) in [("y = x + 1;", "g()"), ("*p = x;", "*p"), ("y = h(x);", "p[0]"), ("y = x++;", "a"), ("y = k(&x);", "a"), ("x += 2;", "a")] {
            assert!(run(&src(read, set)).is_empty(), "{read} {set}");
        }
    }
}
