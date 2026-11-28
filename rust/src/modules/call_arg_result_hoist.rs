//! call_arg_result_hoist.py: a call argument that is another call's result with arithmetic or a mask, computed in a
//! local just before the call. `None` (hand back to Python): `brace_pairs`/`statements` out of range, a mask literal
//! Python's `int(x, 0)` rejects, or a function whose `view` vanishes after the edit.
use super::arm_block_support::{brace_pairs, statements, KEYWORDS};
use super::csource::{find_char, rfind_char, strip};
use super::integer_repair_support::{edit, split_args, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close_paren, group, lstrip, re, rstrip, slice, slice_from};
use super::wave3_m_util::{fullmatch, int0};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "call_arg_result_hoist";
const LIMIT: usize = 12;
const MIN_ARGS: usize = 5;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn decl_re() -> String {
    format!(r"(?:(?:unsigned|signed|struct|const|static)\s+)*{IDENT}(?:\s*\*+\s*|\s+){IDENT}\s*(?:\[[^\]]*\])?\s*;")
}

fn top_equals(text: &[char]) -> isize {
    let mut depth = 0i64;
    for (at, &c) in text.iter().enumerate() {
        if "([{".contains(c) {
            depth += 1;
        } else if ")]}".contains(c) {
            depth -= 1;
        } else if c == '=' && depth == 0 {
            // `text[at-1:at] not in '=!<>'`: at 0 the slice is empty, which is "in" any string
            let before_ok = at > 0 && !"=!<>".contains(text[at - 1]);
            if before_ok && text.get(at + 1) != Some(&'=') {
                return at as isize;
            }
        }
    }
    -1
}

/// `_hoistable(arg)`: `(stage expression, mask)`.
fn hoistable(arg: &[char]) -> Option<(Text, Option<Text>)> {
    let mut text = strip(arg).to_vec();
    let mut mask = None;
    let (a, b) = (cs(r"(.*?)\s*&\s*("), cs(&format!(r"{NUMBER})")));
    if let Some(m) = fullmatch(&[&a, &b], crate::pyre::DOTALL, &text) {
        let body = strip(group(&text, &m, 1)).to_vec();
        mask = Some(group(&text, &m, 2).to_vec());
        text = body;
    }
    while text.first() == Some(&'(') && close_paren(&text, 0) == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    let start = re(&format!(r"\(?\s*({IDENT}\s*\()")).match_at(&text, 0)?;
    let call = group(&text, &start, 1);
    if !(text.len() >= call.len() && &text[..call.len()] == call) {
        return None;
    }
    let end = close_paren(&text, start[1].unwrap() - 1)?;
    let tail = cs(&format!(r"\s*[-+]\s*{NUMBER}\s*"));
    fullmatch(&[&tail], 0, slice_from(&text, end))?;
    let inner = slice(&text, start[1].unwrap(), end - 1);
    if re(r"\+\+|--|(?<![=!<>])=(?!=)").search(inner, 0).is_some() {
        return None;
    }
    Some((text, mask))
}

type Site = (usize, usize, usize, Text, Option<Text>);

fn sites(part: &View) -> Option<Vec<Site>> {
    let clean = &part.clean;
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize)? {
        Some(p) if !p.is_empty() => p,
        _ => return Some(vec![]),
    };
    let mut pairs = pairs;
    pairs.sort();
    let kw: Vec<&str> = KEYWORDS.iter().copied().filter(|k| *k != "return").collect();
    let kwre = re(&format!(r"(?:{})\b", kw.join("|")));
    let decl = cs(&decl_re());
    let call_re = re(&format!(r"\s*(?:return\s+)?{IDENT}\s*\("));
    let mut found = vec![];
    for (bo, bc) in pairs {
        for (start, end) in statements(clean, bo as isize + 1, bc as isize)? {
            let text = rstrip(slice(clean, start, end));
            if text.last() != Some(&';') || kwre.match_at(text, 0).is_some() || fullmatch(&[&decl], 0, text).is_some() {
                continue;
            }
            let body = &text[..text.len() - 1];
            let equals = top_equals(body);
            let rhs_at = start + if equals >= 0 { equals as usize + 1 } else { 0 };
            let rhs = slice(clean, rhs_at, start + body.len());
            let Some(call) = call_re.match_at(rhs, 0) else { continue };
            let rlen = rstrip(rhs).len();
            if close_paren(rhs, call[1].unwrap() - 1) != Some(rlen) {
                continue;
            }
            let args_at = rhs_at + call[1].unwrap();
            let args = slice(clean, args_at, rhs_at + rlen - 1);
            if re(r"\+\+|--").search(args, 0).is_some() {
                continue;
            }
            let spans = split_args(args);
            if spans.len() < MIN_ARGS {
                continue;
            }
            for &(first, last) in spans.iter().rev() {
                if let Some((stage, mask)) = hoistable(slice(args, first, last)) {
                    found.push((start, args_at + first, args_at + last, stage, mask));
                    break;
                }
            }
        }
    }
    Some(found)
}

fn fresh(clean: &[char]) -> String {
    let mut name = "t".to_string();
    while re(&format!(r"\b{name}\b")).search(clean, 0).is_some() {
        name.push('_');
    }
    name
}

fn declare(source: &[char], part: &View, declaration: &str) -> Option<Text> {
    let clean = &part.clean;
    let mut last: Option<usize> = None;
    let decl = cs(&decl_re());
    for (start, end) in statements(clean, part.opening as isize + 1, part.end as isize - 1)? {
        let s = strip(slice(clean, start, end));
        let first: &[char] = s.split(|&c| crate::scan::py_isspace(c)).find(|w| !w.is_empty()).unwrap_or(&[]);
        if fullmatch(&[&decl], 0, s).is_none() || KEYWORDS.iter().any(|k| cs(k) == first) {
            break;
        }
        last = Some(end);
    }
    let at = match last {
        Some(l) => find_char(source, '\n', l) + 1,
        None => find_char(source, '\n', part.opening) + 1,
    } as usize;
    let rest = slice_from(source, at);
    let n = rest.iter().take_while(|c| **c == ' ' || **c == '\t').count();
    let indent = if n > 0 { rest[..n].to_vec() } else { cs("    ") };
    let mut out = slice(source, 0, at).to_vec();
    out.extend(indent);
    out.extend(cs(declaration));
    out.push('\n');
    out.extend_from_slice(rest);
    Some(out)
}

fn child(source: &[char], part: &View, name: &[char], site: &Site, kind: &str, keep_mask: bool) -> Option<Text> {
    let (start, first, last, stage, mask) = site;
    let local = fresh(&part.clean);
    let line = (rfind_char(source, '\n', *start) + 1) as usize;
    let seg = slice(source, line, *start);
    let indent = if strip(seg).is_empty() { seg.to_vec() } else { cs("    ") };
    let arg = slice(source, *first, *last);
    let lead = &arg[..arg.len() - lstrip(arg).len()];
    let trail = &arg[rstrip(arg).len()..];
    let mut new_arg = lead.to_vec();
    match mask {
        Some(m) if keep_mask && !m.is_empty() => new_arg.extend(cs(&format!("{local} & {}", st(m)))),
        _ => new_arg.extend(cs(&local)),
    }
    new_arg.extend_from_slice(trail);
    let mut head = cs(&format!("{local} = "));
    head.extend_from_slice(stage);
    head.extend(cs(";\n"));
    head.extend(indent);
    let c = edit(source, &[(*start, *start, head), (*first, *last, new_arg)]);
    let v = view(&c, name)?;
    declare(&c, &v, &format!("{kind} {local};"))
}

/// `variants(source, name)`; `None`: hand back to Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if strip(part.body()).is_empty() {
        return Some(vec![]);
    }
    let mut out: Vec<Text> = vec![];
    for site in sites(&part)?.iter().take(LIMIT / 3) {
        out.push(child(source, &part, name, site, "s32", true)?);
        if let Some(m) = &site.4 {
            let mut t = m.clone();
            while matches!(t.last(), Some('u' | 'U' | 'l' | 'L')) {
                t.pop();
            }
            let v = int0(&t).ok()?;
            if v == Some(0xFF) {
                out.push(child(source, &part, name, site, "u8", true)?);
                out.push(child(source, &part, name, site, "u8", false)?);
            }
        }
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    Some(seen.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_arg_result_hoist.variants" => match variants(&text(a[0]), &text(a[1])) {
            Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".to_string()),
        },
        _ => Some("ni".to_string()),
    }
}
