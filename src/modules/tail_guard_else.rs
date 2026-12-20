//! tail_guard_else.py: a void function's `if (c) { A; return; } REST` nested in its last block, written as `if`/`else`.
//! Complete.
use super::pattern_repairs::blank_tail;
use super::c_scan::{close, enclosing_block, header_before};
use super::guard_shape_repairs::opposite;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, lstrip, re, rstrip, slice};
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::pyre::DOTALL;
use crate::scan::py_isspace;
use crate::unicode::isalnum;

type Text = Vec<char>;

const FAMILY: &str = "tail_guard_else";
const LIMIT: usize = 6;

fn closer(clean: &[char], at: isize, l: char, r: char) -> isize {
    close(clean, at, &[l], &[r]).unwrap_or(-1)
}

/// `\belse$` after `rstrip` (also `\belse\s*$` on the unstripped text).
fn ends_with_else(t: &[char]) -> bool {
    let t = rstrip(t);
    let n = t.len();
    n >= 4 && t[n - 4..] == cs("else")[..] && (n == 4 || !(isalnum(t[n - 5]) || t[n - 5] == '_'))
}

fn conditional(clean: &[char], opening: usize) -> bool {
    if ends_with_else(&clean[..opening]) {
        return true;
    }
    let header = header_before(clean, opening as isize).unwrap_or_default();
    let header = lstrip(&header);
    header.starts_with(&cs("if")) || header.starts_with(&cs("else if"))
}

fn after_chain(clean: &[char], mut position: usize) -> Option<usize> {
    let else_ = re(r"\s*else\b");
    let if_ = re(r"\s*if\s*\(");
    let brace = re(r"\s*\{");
    while let Some(hit) = else_.match_at(clean, position) {
        position = hit[1].unwrap();
        if let Some(condition) = if_.match_at(clean, position) {
            let c = closer(clean, condition[1].unwrap() as isize - 1, '(', ')') + 1;
            if c == 0 {
                return None;
            }
            position = c as usize;
        }
        let block = brace.match_at(clean, position)?;
        let c = closer(clean, block[1].unwrap() as isize - 1, '{', '}') + 1;
        if c == 0 {
            return None;
        }
        position = c as usize;
    }
    Some(position)
}

fn in_tail(clean: &[char], mut opening: usize, body: usize) -> bool {
    let tail = re(r"\s*(?:return\s*;\s*)?\}");
    while opening != body {
        if !conditional(clean, opening) {
            return false;
        }
        let after = closer(clean, opening as isize, '{', '}');
        let after = if after >= 0 { after_chain(clean, after as usize + 1) } else { None };
        let Some(after) = after else { return false };
        if tail.match_at(clean, after).is_none() {
            return false;
        }
        let next = enclosing_block(clean, opening as isize, body as isize).unwrap_or(-1);
        if next < 0 {
            return false;
        }
        opening = next as usize;
    }
    true
}

fn trailing_blank(t: &[char]) -> Text {
    let m = blank_tail(t);
    t[m[0].unwrap()..m[1].unwrap()].to_vec()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if source.len() > 128000 {
        return vec![];
    }
    let (clean, body) = (&part.clean, part.opening);
    let mut out: Vec<(String, Text)> = vec![];
    let (if_, brace, rest_else) = (re(r"\bif\s*\("), re(r"\s*\{"), re(r"\s*else\b"));
    let goto = re(r"\bgoto\b|(?m:^\s*(?!case\b|default\b)\w+\s*:(?!:))");
    let ret = re(r"\breturn\b");
    for hit in finditer(&if_, clean, body, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let closing = closer(clean, he as isize - 1, '(', ')');
        let block = if closing >= 0 { brace.match_at(clean, closing as usize + 1) } else { None };
        let Some(block) = block else { continue };
        if ends_with_else(&clean[..hs]) {
            continue;
        }
        let closing = closing as usize;
        let opening = block[1].unwrap() - 1;
        let after = closer(clean, opening as isize, '{', '}');
        if after < 0 {
            continue;
        }
        let after = after as usize;
        let inner = slice(clean, opening + 1, after);
        let arm = fullmatch(&[&cs(r"(.*?)\breturn\s*;\s*")], DOTALL, inner);
        let outer = enclosing_block(clean, hs as isize, body as isize).unwrap_or(-1);
        let end = if outer > body as isize { closer(clean, outer, '{', '}') } else { -1 };
        let Some(arm) = arm else { continue };
        if end < 0 {
            continue;
        }
        let (outer, end) = (outer as usize, end as usize);
        let arm1 = &inner[arm[2].unwrap()..arm[3].unwrap()];
        let rest = slice(clean, after + 1, end);
        let both: Text = [arm1, rest].concat();
        if strip(arm1).is_empty() || strip(rest).is_empty() || rest_else.match_at(rest, 0).is_some() || goto.search(&both, 0).is_some()
            || ret.search(arm1, 0).is_some() || !in_tail(clean, outer, body)
        {
            continue;
        }
        let condition = strip(slice(source, he, closing)).to_vec();
        let Some(inverse) = opposite(&condition).filter(|t| !t.is_empty()) else { continue };
        let indent = trailing_blank(&source[..hs]);
        let first = rstrip(slice(source, opening + 1, opening + 1 + arm1.len())).to_vec();
        let tail = slice(source, after + 1, end);
        let (lo, hi) = (
            tail.iter().position(|&c| c != '\n').unwrap_or(tail.len()),
            tail.iter().rposition(|&c| c != '\n').map_or(0, |p| p + 1),
        );
        let stripped = rstrip(if lo < hi { &tail[lo..hi] } else { &[] });
        let mut second: Text = vec![];
        for (k, line) in stripped.split(|&c| c == '\n').enumerate() {
            if k > 0 {
                second.push('\n');
            }
            let lead = line.iter().take_while(|&&c| c == ' ' || c == '\t').count();
            if line.get(lead).is_some_and(|&c| !py_isspace(c)) {
                second.extend(cs("    "));
            }
            second.extend_from_slice(line);
        }
        let close_indent = trailing_blank(&source[..end]);
        let mut nl_second = vec!['\n'];
        nl_second.extend_from_slice(&second);
        let pairs: [(Text, Text, Text); 2] = [(inverse, nl_second.clone(), first.clone()), (condition, first.clone(), nl_second)];
        for (test, one, two) in pairs {
            let mut text = cs("if (");
            text.extend(test);
            text.extend(cs(") {"));
            text.extend(one);
            text.push('\n');
            text.extend_from_slice(&indent);
            text.extend(cs("} else {"));
            text.extend(two);
            text.push('\n');
            text.extend_from_slice(&indent);
            text.extend(cs("}\n"));
            text.extend_from_slice(&close_indent);
            out.push((FAMILY.to_string(), edit(source, &[(hs, end, text)])));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tail_guard_else.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
