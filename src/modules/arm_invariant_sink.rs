//! arm_invariant_sink.py: a value computed before a branch that only one arm uses, sunk into that arm.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::local_weight_ladder::{declaration, split_declarations, units};
use super::pattern_repairs::{group, lstrip, re, re_m, slice, slice_from};
use super::{cs, escape};
use crate::pyre::{Regex, DOTALL};
use std::collections::BTreeSet;

const FAMILY: &str = "arm_invariant_sink";
const LIMIT: usize = 8;
const CASTS: [&str; 12] = ["u8", "u16", "u32", "s8", "s16", "s32", "int", "char", "short", "long", "unsigned", "signed"];

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_close(clean, opening)`: the index of the `}` closing the `{` at `opening`, -1 when there is none.
fn close_at(clean: &[char], opening: usize) -> isize {
    let mut depth = 0;
    for (index, &c) in clean.iter().enumerate().skip(opening) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return index as isize;
            }
        }
    }
    -1
}

fn find_from(clean: &[char], c: char, from: usize) -> Option<usize> {
    clean.iter().skip(from).position(|&x| x == c).map(|p| p + from)
}

type Arms = (usize, isize, Option<usize>, isize);

/// `_next_if`: `Err` when the Python would raise (`ni`), `Ok(None)` for its `None`.
fn next_if(clean: &[char], start: usize, limit: usize) -> Result<Option<Arms>, ()> {
    let (mut depth, mut index) = (0i32, start);
    let if_paren = re(r"if\s*\(");
    while index < limit {
        let c = clean[index];
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth < 0 {
                return Ok(None);
            }
        } else if depth == 0
            && clean[index..].starts_with(&['i', 'f'])
            && !(index > 0 && crate::scan::py_isalnum(clean[index - 1]) || index > 0 && clean[index - 1] == '_')
            && if_paren.match_at(slice(clean, index, index + 8), 0).is_some()
        {
            let paren = find_from(clean, '(', index).ok_or(())?;
            let mut level = 0i32;
            let mut k = None;
            for j in paren..limit {
                level += (clean[j] == '(') as i32 - (clean[j] == ')') as i32;
                k = Some(j);
                if level == 0 {
                    break;
                }
            }
            let k = k.ok_or(())?;
            let Some(then_open) = find_from(clean, '{', k) else { return Ok(None) };
            if !strip(slice(clean, k + 1, then_open)).is_empty() {
                return Ok(None);
            }
            let then_close = close_at(clean, then_open);
            if then_close < 0 {
                return Ok(None);
            }
            let rest = lstrip(slice_from(clean, (then_close + 1) as usize));
            if !re(r"else\b").match_at(rest, 0).is_some() {
                return Ok(Some((then_open, then_close, None, 0)));
            }
            // `else h();` as the last thing in the file has no brace after it: not two arms, and no reason to give up.
            let Some(else_open) = find_from(clean, '{', then_close as usize) else { return Ok(None) };
            if strip(slice(clean, (then_close + 1) as usize, else_open)) != ['e', 'l', 's', 'e'] {
                return Ok(None);
            }
            return Ok(Some((then_open, then_close, Some(else_open), close_at(clean, else_open))));
        }
        index += 1;
    }
    Ok(None)
}

/// `_first_statement`.
fn first_statement(clean: &[char], opening: usize, closing: isize) -> usize {
    let mut at = opening + 1;
    let region: &[char] = if closing < 0 { &[] } else { slice(clean, opening + 1, closing as usize) };
    for line in region.split(|&c| c == '\n').skip(1) {
        let rest = slice_from(clean, at);
        at += rest.iter().position(|&c| c == '\n').unwrap_or(rest.len()) + 1;
        if declaration(line).is_none() {
            break;
        }
    }
    at
}

fn rstrip_semis(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && t[b - 1] == ';' {
        b -= 1;
    }
    &t[..b]
}

fn lead(t: &[char]) -> Text {
    t.iter().take_while(|&&c| c == ' ' || c == '\t').cloned().collect()
}

/// `variants(source, name)`: `Err` where the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let base = split_declarations(source, name);
    let part = view(&base, name);
    let (found, tracked) = units(&base, name);
    let Some(part) = part else { return Ok(vec![]) };
    if found.is_empty() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let assign_one: Regex = crate::pyre::Regex::new(&cs(&format!(r"^({IDENT})\s*=(?!=)\s*([^=].*)$")), DOTALL).map_err(|_| ())?;
    let ident = re(IDENT);
    let bad = re(r"[\[\]]|(?:^|[(,=+\-*/&|!~<>?:])\s*\*|->|\.|\+\+|--|\(\s*\)");
    let whole = slice(clean, part.opening, part.end);
    let mut result: Vec<(String, Text)> = vec![];
    for (start, end, text, _) in &found {
        let stripped = strip(rstrip_semis(strip(text)));
        let Some(m) = assign_one.match_at(stripped, 0) else { continue };
        let (x, expr) = (group(stripped, &m, 1), group(stripped, &m, 2));
        if !tracked.contains(x) {
            continue;
        }
        let words: BTreeSet<Text> = ident
            .find_all(expr)
            .iter()
            .map(|c| expr[c[0].unwrap()..c[1].unwrap()].to_vec())
            .filter(|w| !CASTS.contains(&st(w).as_str()))
            .collect();
        if words.is_empty() || !words.is_subset(&tracked) || bad.search(expr, 0).is_some() || words.contains(x) {
            continue;
        }
        let xe = esc(x);
        if re(&format!(r"(?<![\w.>]){xe}\s*=(?!=)")).find_all(whole).len() != 1 || re(&format!(r"[(,=]\s*&\s*{xe}\b")).search(whole, 0).is_some() {
            continue;
        }
        let Some((then_open, then_close, else_open, else_close)) = next_if(clean, *end, part.end)? else { continue };
        let block_end = then_open;
        let uses: Vec<usize> = re(&format!(r"(?<![\w.>]){xe}\b")).find_all(slice(clean, *end, part.end)).iter().map(|c| end + c[0].unwrap()).collect();
        let in_then = |u: usize| (then_open as isize) < u as isize && (u as isize) < then_close;
        let in_else = |u: usize| else_open.is_some_and(|o| (o as isize) < u as isize && (u as isize) < else_close);
        let (a, b) = (uses.iter().filter(|&&u| in_then(u)).count(), uses.iter().filter(|&&u| in_else(u)).count());
        if uses.is_empty() || a + b != uses.len() || (a > 0 && b > 0) {
            continue;
        }
        let span = slice(clean, *end, block_end);
        if words.iter().any(|w| {
            let we = esc(w);
            re(&format!(r"(?<![\w.>]){we}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+\s*{we}|{we}\s*\+\+")).search(span, 0).is_some()
        }) {
            continue;
        }
        let (opening, closing) = if a > 0 { (then_open, then_close) } else { (else_open.unwrap(), else_close) };
        let line_start = base[..*start].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
        let line_end: isize = find_from(&base, '\n', *end).map(|p| p as isize).unwrap_or(-1);
        let indent = lead(&base[line_start..*start]);
        let after = find_from(&base, '\n', opening).map(|p| p + 1).unwrap_or(0);
        let mut arm_indent = lead(&base[after..]);
        if arm_indent.is_empty() {
            arm_indent = indent.clone();
            arm_indent.extend(cs("    "));
        }
        let declared = re_m(&format!(r"^[ \t]*((?:{IDENT}[ \t]+)*{IDENT}[ \t]*\**[ \t]*){xe}[ \t]*;")).search(whole, 0);
        let Some(declared) = declared else { continue };
        let ty = super::pattern_repairs::rstrip(group(whole, &declared, 1)).to_vec();
        let mut decl = arm_indent.clone();
        decl.extend_from_slice(&ty);
        if ty.last() != Some(&'*') {
            decl.push(' ');
        }
        decl.extend_from_slice(x);
        decl.extend(cs(";\n"));
        let assignment = strip(expr).to_vec();
        let first = first_statement(clean, opening, closing);
        let decl_line = re_m(&format!(r"^[ \t]*(?:{IDENT}[ \t]+)*{IDENT}[ \t]*\**[ \t]*{xe}[ \t]*;[ \t]*\n")).search(slice(&base, part.opening, part.end), 0);
        for scoped in [true, false] {
            let mut body: Text = vec![];
            if scoped {
                body.extend(cs("do { "));
            }
            body.extend_from_slice(x);
            body.extend(cs(" = "));
            body.extend_from_slice(&assignment);
            body.push(';');
            if scoped {
                body.extend(cs(" } while (0);"));
            }
            let mut ins1 = cs("\n");
            let mut d = decl.clone();
            while d.last() == Some(&'\n') {
                d.pop();
            }
            ins1.extend(d);
            let mut ins2 = arm_indent.clone();
            ins2.extend(body);
            ins2.push('\n');
            let mut changes = vec![((line_start), (line_end + 1) as usize, vec![]), (opening + 1, opening + 1, ins1), (first, first, ins2)];
            if let Some(dl) = &decl_line {
                let at = part.opening + dl[0].unwrap();
                changes.push((at, part.opening + dl[1].unwrap(), vec![]));
            }
            result.push((FAMILY.into(), edit(&base, &changes)));
        }
    }
    result.truncate(LIMIT);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_invariant_sink.variants" => {
            let Ok(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        n if n.starts_with("arm_invariant_sink.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_else_without_braces_is_answered() {
        let source = |last: &str| cs(&format!("void f(s32 a, s32 b) {{\n    s32 x;\n\n    x = a + 1;\n    if (b) {{\n        g(x);\n    }} {last}\n}}\n"));
        assert_eq!(variants(&source("else\n        h();"), &cs("f")), Ok(vec![]));
        assert!(variants(&source("else {\n        h();\n    }"), &cs("f")).is_ok_and(|v| !v.is_empty()));
    }
}
