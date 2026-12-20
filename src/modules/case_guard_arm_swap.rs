//! case_guard_arm_swap.py: a switch case's early-exit guard with its arm and the rest of the case exchanged.
//! Complete; `None` ("keep the Python") only where a scanner reports an index error (never for a located function).
use super::pattern_repairs::blank_tail;
use super::branch_polarity_repairs::negate_any;
use super::c_scan::{close, enclosing_block, header_before};
use super::cs;
use super::csource::strip;
use super::guard_shape_repairs::opposite;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice, Edit};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "case_guard_arm_swap";
const LIMIT: usize = 8;
const DECLARATION: &str = r"^\s*(?:(?:const|static|volatile|unsigned|signed|struct|union)\s+)*(?!(?:return|goto|else|case|break|continue)\b)[A-Za-z_]\w*(?:\s+|\s*\*+\s*)[A-Za-z_]\w*\s*(?:\[[^\]]*\])?\s*(?:=[^;]*)?;";

fn is_if() -> crate::pyre::Regex {
    re(r"\bif\s*\(")
}

fn ends_in(t: &[char], set: &str) -> bool {
    t.last().is_some_and(|c| set.contains(*c))
}

/// `_leaves(text)`.
fn leaves(text: &[char]) -> bool {
    let mut text = rstrip(text).to_vec();
    let brace = re(r"[{}]");
    while text.last() == Some(&'}') {
        let mut opened: Vec<usize> = vec![];
        for b in finditer(&brace, &text, 0, text.len() - 1) {
            let s = b[0].unwrap();
            if text[s] == '{' {
                opened.push(s);
            } else if !opened.is_empty() {
                opened.pop();
            }
        }
        let Some(&last) = opened.last() else { return false };
        let before = rstrip(&text[..last]);
        if !before.is_empty() && !ends_in(before, ";{}:") {
            return false;
        }
        text = rstrip(&text[last + 1..text.len() - 1]).to_vec();
    }
    re(r"(?:\A|[;{}:])\s*(?:return\b[^;{}]*|break|continue|goto\s+\w+)\s*;\Z").search(&text, 0).is_some()
}

/// `_case_end(clean, start, block_end)`.
fn case_end(clean: &[char], start: usize, block_end: usize) -> usize {
    let mark = re(r"[{}]|\b(?:case\b[^:;{}]*|default\s*):");
    let mut depth = 0i64;
    for hit in finditer(&mark, clean, start, block_end) {
        let s = hit[0].unwrap();
        let single = hit[1].unwrap() == s + 1;
        if single && clean[s] == '{' {
            depth += 1;
        } else if single && clean[s] == '}' {
            depth -= 1;
        } else if depth == 0 {
            return s;
        }
    }
    block_end
}

fn declares(t: &[char]) -> bool {
    re_m(DECLARATION).search(t, 0).is_some()
}

/// `_flatten(source, name)`.
fn flatten(source: &[char], name: &[char]) -> Text {
    let mut source = source.to_vec();
    let iff = is_if();
    for _ in 0..LIMIT {
        let Some(part) = view(&source, name) else { break };
        let clean = &part.clean;
        let mut edited = None;
        for hit in finditer(&iff, clean, part.opening, part.end) {
            let Some(outer) = enclosing_block(clean, hit[0].unwrap() as isize, part.opening as isize) else { break };
            if outer <= part.opening as isize {
                continue;
            }
            let outer = outer as usize;
            if !ends_in(rstrip(&clean[..outer]), ";{}:") {
                continue;
            }
            let Some(end) = close(clean, outer as isize, &['{'], &['}']) else { break };
            if end < 0 || declares(slice(clean, outer + 1, end as usize)) {
                continue;
            }
            let end = end as usize;
            edited = Some(edit(&source, &[(outer, outer + 1, vec![]), (end, end + 1, vec![])]));
            break;
        }
        match edited {
            Some(t) => source = t,
            None => break,
        }
    }
    source
}

fn trailing_blank(t: &[char]) -> Text {
    let m = blank_tail(t);
    t[m[0].unwrap()..m[1].unwrap()].to_vec()
}

fn strip_newlines(t: &[char]) -> &[char] {
    let a = t.iter().take_while(|&&c| c == '\n').count();
    let b = t.len() - t[a..].iter().rev().take_while(|&&c| c == '\n').count();
    &t[a..b]
}

fn lead_blank(t: &[char]) -> usize {
    t.iter().take_while(|&&c| c == ' ' || c == '\t').count()
}

/// `variants(source, name)`; `Err` where the helpers would index outside the text.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    if source.len() > 128000 {
        return Ok(vec![]);
    }
    let source = flatten(source, name);
    let source = &source[..];
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let (clean, body) = (&part.clean, part.opening);
    let iff = is_if();
    let mut found: Vec<(usize, usize, Text)> = vec![];
    for hit in finditer(&iff, clean, body, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let closing = close(clean, he as isize - 1, &['('], &[')']).ok_or(())?;
        let block = if closing >= 0 { re(r"\s*\{").match_at(clean, closing as usize + 1) } else { None };
        let Some(block) = block else { continue };
        if !ends_in(rstrip(&clean[..hs]), ";{}:") {
            continue;
        }
        let opening = block[1].unwrap() - 1;
        let after = close(clean, opening as isize, &['{'], &['}']).ok_or(())?;
        let outer = enclosing_block(clean, hs as isize, body as isize).ok_or(())?;
        if after < 0 || outer <= body as isize {
            continue;
        }
        let (after, outer) = (after as usize, outer as usize);
        let header = header_before(clean, outer as isize).ok_or(())?;
        let header = strip(&header);
        if !(header.starts_with(&cs("switch")) || header.last() == Some(&':')) {
            continue;
        }
        let outer_end = close(clean, outer as isize, &['{'], &['}']).ok_or(())?;
        if outer_end < 0 {
            continue;
        }
        let end = case_end(clean, after + 1, outer_end as usize);
        let (arm, rest) = (slice(clean, opening + 1, after), slice(clean, after + 1, end));
        if re(r"\s*else\b").match_at(rest, 0).is_some() || !leaves(arm) || !leaves(rest) {
            continue;
        }
        let condition = strip(slice(source, he, closing as usize)).to_vec();
        let inverse = match opposite(&condition) {
            Some(i) if !i.is_empty() => i,
            _ => negate_any(&condition).unwrap_or_default(),
        };
        if inverse.is_empty() {
            continue;
        }
        let indent = trailing_blank(&source[..hs]);
        let first: Text = rstrip(strip_newlines(slice(source, opening + 1, after))).to_vec();
        let second: Text = rstrip(strip_newlines(slice(source, after + 1, end))).to_vec();
        let shift = lead_blank(&first) as isize - lead_blank(&second) as isize;
        let pad = vec![' '; shift.max(0) as usize];
        // re.sub(r'(?m)^(?=[ \t]*\S)', pad, second)
        let mut shifted: Text = vec![];
        for (i, &c) in second.iter().enumerate() {
            if i == 0 || second[i - 1] == '\n' {
                let skip = lead_blank(&second[i..]);
                if second.get(i + skip).is_some_and(|&n| !crate::scan::py_isspace(n)) {
                    shifted.extend_from_slice(&pad);
                }
            }
            shifted.push(c);
        }
        let first = if declares(arm) {
            let mut t = indent.clone();
            t.extend(cs("{\n"));
            t.extend_from_slice(&first);
            t.push('\n');
            t.extend_from_slice(&indent);
            t.push('}');
            t
        } else {
            first
        };
        let tail = trailing_blank(&source[..end.min(source.len())]);
        let mut text = cs("if (");
        text.extend_from_slice(&inverse);
        text.extend(cs(") {\n"));
        text.extend_from_slice(&shifted);
        text.push('\n');
        text.extend_from_slice(&indent);
        text.extend(cs("}\n"));
        text.extend_from_slice(&first);
        text.push('\n');
        text.extend_from_slice(&tail);
        found.push((hs, end, text));
    }
    let mut out: Vec<(String, Text)> = found.iter().take(LIMIT).map(|item| (FAMILY.to_string(), edit(source, &[item.clone()]))).collect();
    let (mut apart, mut last): (Vec<Edit>, isize) = (vec![], -1);
    for item in &found {
        if item.0 as isize >= last {
            apart.push(item.clone());
            last = item.1 as isize;
        }
    }
    if apart.len() > 1 {
        out.insert(0, (FAMILY.to_string(), edit(source, &apart)));
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "case_guard_arm_swap.variants" => {
            let r = variants(&text(a[0]), &text(a[1])).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
