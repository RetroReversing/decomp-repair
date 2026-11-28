//! guarded_arm_tail_return.py: a one-armed `if` before a short tail that returns, written as two paths that each end
//! with that tail. Complete for every argument (`header` is unused by the Python too).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, span};
use super::wave3_m_util::{fullmatch, lstrip, rfind_ch, strip, rstrip};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "guarded_arm_tail_return";
const LIMIT: usize = 8;
const MAX_ARM: usize = 4;
const MAX_TAIL: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

/// `_statements(clean, start, end)`: the `(start, end)` of each `;`-ended statement, stopping at the first brace.
fn statements(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut depth, mut begin, mut out) = (0i64, start, vec![]);
    for pos in start..end {
        match clean[pos] {
            '(' => depth += 1,
            ')' => depth -= 1,
            '{' | '}' => return out,
            ';' if depth == 0 => {
                while py_isspace(clean[begin]) {
                    begin += 1;
                }
                out.push((begin, pos + 1));
                begin = pos + 1;
            }
            _ => {}
        }
    }
    out
}

fn plain(text: &[char]) -> bool {
    let control = re(&format!(
        r"[{{}}]|\b(?:if|else|for|while|do|switch|case|default|goto|break|continue|return|asm)\b|(?:^|;)\s*{IDENT}\s*:(?!:)"
    ));
    let decl = re(&format!(
        r"(?:^|;)\s*(?:(?:const|volatile|static|register)\s+)*(?:(?:struct|union|enum|unsigned|signed)\s+)?{IDENT}\s+\**\s*{IDENT}\s*(?:\[[^\]]*\]\s*)?[=;]"
    ));
    control.search(text, 0).is_none() && decl.search(text, 0).is_none()
}

fn negated(condition: &[char]) -> Text {
    if let Some(m) = full(r"\s*([^!=<>&|?()]+?)\s*(==|!=)\s*([^!=<>&|?()]+?)\s*", condition) {
        let op = if group(condition, &m, 2) == ['=', '='] { "!=" } else { "==" };
        return cs(&format!("{} {op} {}", st(group(condition, &m, 1)), st(group(condition, &m, 3))));
    }
    if full(&format!(r"\s*{IDENT}\s*"), condition).is_some() {
        return cs(&format!("!{}", st(strip(condition))));
    }
    cs(&format!("!({})", st(strip(condition))))
}

fn block(stmts: &[Text], pad: &[char]) -> Text {
    let mut o = vec![];
    for s in stmts {
        o.extend_from_slice(pad);
        o.extend_from_slice(s);
        o.push('\n');
    }
    o
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut result = vec![];
    let region = &clean[part.opening + 1..part.end];
    let if_re = re(r"\bif\s*\(");
    let else_end = re(r"\belse\s*$");
    let brace_re = re(r"\s*\{");
    let else_re = re(r"\s*else\b");
    for hit in finditer(&if_re, region, 0, region.len()) {
        let start = part.opening + 1 + hit[0].unwrap();
        if else_end.search(&clean[..start], 0).is_some() {
            continue;
        }
        let paren = part.opening + 1 + hit[1].unwrap() - 1;
        let Some(paren_end) = close(clean, paren, '(', ')') else { continue };
        let Some(b) = brace_re.match_at(clean, paren_end) else { continue };
        let opening = b[1].unwrap() - 1;
        let Some(closing) = close(clean, opening, '{', '}') else { continue };
        if else_re.match_at(clean, closing).is_some() {
            continue;
        }
        let body = &clean[opening + 1..closing - 1];
        if rstrip(body).last() != Some(&';') || body.iter().filter(|&&c| c == ';').count() > MAX_ARM || !plain(body) {
            continue;
        }
        let (mut tail, mut returned) = (vec![], None);
        for (begin, end) in statements(clean, closing, part.end) {
            let text = &clean[begin..end];
            if re(r"return\b").match_at(text, 0).is_some() {
                returned = Some((begin, end));
                break;
            }
            if tail.len() >= MAX_TAIL || !plain(text) {
                break;
            }
            tail.push((begin, end));
        }
        let Some(returned) = returned else { continue };
        let call = re(&format!(r"\b(?!sizeof\b){IDENT}\s*\("));
        if tail.is_empty() || !tail.iter().any(|&(a, b)| call.search(&clean[a..b], 0).is_some()) {
            continue;
        }
        let line = rfind_ch(source, '\n', 0, start).map_or(0, |p| p + 1);
        let indent = &source[line..start];
        if !strip(indent).is_empty() {
            continue;
        }
        let mut inner = indent.to_vec();
        inner.extend(cs("  "));
        let mut shared: Vec<Text> = tail.iter().map(|&(a, b)| source[a..b].to_vec()).collect();
        shared.push(source[returned.0..returned.1].to_vec());
        let arm: Vec<Text> = statements(clean, opening + 1, closing - 1).iter().map(|&(a, b)| source[a..b].to_vec()).collect();
        let condition = &source[paren + 1..paren_end - 1];
        let mut arm_shared = arm.clone();
        arm_shared.extend(shared.clone());
        let mut tail_first = cs("if (");
        tail_first.extend(negated(condition));
        tail_first.extend(cs(")\n"));
        tail_first.extend_from_slice(indent);
        tail_first.extend(cs("{\n"));
        tail_first.extend(block(&shared, &inner));
        tail_first.extend_from_slice(indent);
        tail_first.extend(cs("}\n"));
        tail_first.extend(block(&arm_shared, indent));
        let mut arm_first = cs("if (");
        arm_first.extend_from_slice(condition);
        arm_first.extend(cs(")\n"));
        arm_first.extend_from_slice(indent);
        arm_first.extend(cs("{\n"));
        arm_first.extend(block(&arm_shared, &inner));
        arm_first.extend_from_slice(indent);
        arm_first.extend(cs("}\n"));
        arm_first.extend(block(&shared, indent));
        for text in [tail_first, arm_first] {
            let t = lstrip(&text[..text.len() - 1]).to_vec();
            result.push((FAMILY.to_string(), edit(source, &[(start, returned.1, t)])));
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    let _ = span;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_arm_tail_return.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
