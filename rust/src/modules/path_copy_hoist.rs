//! Rust twin of `path_copy_hoist.py`: a copy every path through an `if` tree makes, written once after the tree.
//! `variants` answers `None` (`ni`) where a Python dependency raises (`embedded_if_tree_switch` trees nested deeper than
//! 200, or its constants beyond `int`; `goto_paths_written_out`'s missing function).
use super::csource::{blank, find, strip};
use super::embedded_if_tree_switch::{self, if_item};
use super::escape;
use super::goto_paths_written_out;
use super::goto_structure_repairs;
use super::goto_walk_break;
use super::if_tree_switch_repairs::{Fail, Item};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span};
use crate::scan::py_isspace;

type Text = Vec<char>;

const HOIST: &str = "path_copy_hoist";
const SWITCH: &str = "path_copy_hoist_switch";
const LIMIT: usize = 6;
const MAX_BASES: usize = 6;
const NAME: &str = r"[A-Za-z_]\w*";

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn copy_re() -> crate::pyre::Regex {
    re_m(&format!(r"^[ \t]*({NAME})\s*=(?!=)\s*({NAME}|-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*)\s*;"))
}

fn returns(items: &[Item]) -> bool {
    let ret = re(r"return\b");
    items.iter().any(|item| match item {
        Item::Plain(x) => ret.match_at(x, 0).is_some(),
        Item::If { then, other, .. } => returns(then) || returns(other.as_deref().unwrap_or(&[])),
    })
}

fn squash(x: &[char]) -> Text {
    x.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn always(items: &[Item], copy: &[char]) -> bool {
    items.iter().any(|item| match item {
        Item::Plain(x) => squash(x) == copy,
        Item::If { then, other, .. } => always(then, copy) && always(other.as_deref().unwrap_or(&[]), copy),
    })
}

/// `_own(clean, body_start, name)`.
fn own(clean: &[char], body_start: usize, name: &[char]) -> bool {
    let n = s(&escape(name));
    if re(&format!(r"(?<![&\w])&\s*{n}\b")).search(clean, 0).is_some() {
        return false;
    }
    // clean.rfind(')', 0, body_start); then clean.rfind('(', 0, that) (-1 meaning "all but the last char")
    let rc = clean[..body_start.min(clean.len())].iter().rposition(|&c| c == ')').map_or(-1isize, |p| p as isize);
    let limit = if rc < 0 { clean.len() as isize - 1 } else { rc };
    let lp = if limit <= 0 { -1 } else { clean[..limit as usize].iter().rposition(|&c| c == '(').map_or(-1, |p| p as isize) };
    let pstart = (lp + 1) as usize;
    let parameters: &[char] = if pstart >= body_start { &[] } else { &clean[pstart..body_start] };
    if re(&format!(r"\b{n}\s*[,)]")).search(parameters, 0).is_some() {
        return true;
    }
    let declared = re_m(&format!(r"^[ \t]*(?!(?:return|goto|else|case)\b)(?:{NAME}[ \t]+)+[ \t*]*\b{n}\s*(?:;|=(?!=))"));
    declared.search(&clean[body_start..], 0).is_some()
}

/// `_hoists(source, name)`: `[(start of the tree, source with one tree's copies written once after it)]`; `None` is `ni`.
fn hoists(source: &[char], name: &[char]) -> Option<Vec<(usize, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0);
    let Some(opening) = opening else { return Some(vec![]) };
    let last = match close(&clean, opening, '{', '}') {
        Some(l) if l != 0 => l,
        _ => return Some(vec![]),
    };
    let mut results: Vec<(usize, Text)> = vec![];
    let mut covered: Vec<(Text, Vec<(usize, usize)>)> = vec![];
    let if_re = re(r"(?<![\w])if\s*\(");
    let cre = copy_re();
    for hit in finditer(&if_re, &clean, opening, last) {
        let start = hit[0].unwrap();
        let before = rstrip(slice(&clean, opening + 1, start));
        if let Some(&c) = before.last() {
            if !";{}".contains(c) {
                continue;
            }
        }
        let (item, end) = match if_item(source, &clean, start, last, 0) {
            Ok(x) => x,
            Err(Fail::Bail) => continue,
            Err(Fail::Ni) => return None,
        };
        let region = &clean[start..end.min(clean.len())];
        let mut copies: Vec<((Text, Text), Vec<Vec<Option<usize>>>)> = vec![];
        for m in finditer(&cre, region, 0, region.len()) {
            let key = (group(region, &m, 1).to_vec(), group(region, &m, 2).to_vec());
            match copies.iter_mut().find(|(k, _)| *k == key) {
                Some(e) => e.1.push(m),
                None => copies.push((key, vec![m])),
            }
        }
        for ((target, value), found) in &copies {
            let cov = covered.iter().find(|(k, _)| k == target).map(|(_, v)| v.clone()).unwrap_or_default();
            if found.len() < 2 || target == value || cov.iter().any(|&(a, b)| a <= start && start < b) {
                continue;
            }
            let tn = s(&escape(target));
            if re(&format!(r"\b{tn}\b")).find_all(region).len() != found.len() || !own(&clean, opening, target) {
                continue;
            }
            if value[0].is_alphabetic() || value[0] == '_' {
                let v = s(&escape(value));
                let changed = format!(r"\b{v}\b\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{v}\b|\b{v}\s*(?:\+\+|--)");
                if re(&changed).search(region, 0).is_some() || !own(&clean, opening, value) {
                    continue;
                }
            }
            let mut statement = target.clone();
            statement.push('=');
            statement.extend_from_slice(value);
            statement.push(';');
            if returns(std::slice::from_ref(&item)) || !always(std::slice::from_ref(&item), &statement) {
                continue;
            }
            let mut text = source[start..end].to_vec();
            for m in found.iter().rev() {
                let (a, mut b) = span(m, 0);
                if region.get(b) == Some(&'\n') {
                    b += 1;
                }
                let mut next = text[..a].to_vec();
                next.extend_from_slice(&text[b..]);
                text = next;
            }
            let ls = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let raw = &source[ls..start];
            let indent: Text = if strip(raw).is_empty() { raw.to_vec() } else { raw.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect() };
            match covered.iter_mut().find(|(k, _)| k == target) {
                Some(e) => e.1.push((start, end)),
                None => covered.push((target.clone(), vec![(start, end)])),
            }
            let mut out = source[..start].to_vec();
            out.extend(text);
            out.push('\n');
            out.extend_from_slice(&indent);
            out.extend_from_slice(target);
            out.extend(t(" = "));
            out.extend_from_slice(value);
            out.push(';');
            out.extend_from_slice(&source[end..]);
            results.push((start, out));
        }
    }
    Some(results)
}

fn goto_count(x: &[char]) -> usize {
    re(r"\bgoto\b").find_all(x).len()
}

fn bases(source: &[char], name: &[char]) -> Option<Vec<Text>> {
    let mut loops: Vec<Text> = goto_walk_break::variants(source, name).into_iter().map(|(_, x)| x).collect();
    loops.push(source.to_vec());
    let want = t("goto_backward_loop");
    loops.extend(goto_structure_repairs::variants(source, name).into_iter().filter(|(f, _)| *f == want).map(|(_, x)| x));
    let mut found: Vec<Text> = vec![];
    for base in loops {
        found.push(base.clone());
        found.extend(goto_paths_written_out::variants(&base, name)?.into_iter().map(|(_, x)| x));
    }
    let mut uniq: Vec<Text> = vec![];
    for x in found {
        if !uniq.contains(&x) {
            uniq.push(x);
        }
    }
    uniq.sort_by_key(|x| goto_count(x));
    uniq.truncate(MAX_BASES);
    Some(uniq)
}

fn all(text: &[char], name: &[char]) -> Option<Text> {
    let mut text = text.to_vec();
    for _ in 0..LIMIT {
        let found = hoists(&text, name)?;
        match found.into_iter().next() {
            Some((_, x)) => text = x,
            None => break,
        }
    }
    Some(text)
}

fn repeats(source: &[char], name: &[char]) -> bool {
    let Some(sp) = find(source, name) else { return false };
    let region = blank(&source[sp.0..sp.1]);
    let cre = copy_re();
    let found: Vec<(Text, Text)> = finditer(&cre, &region, 0, region.len()).iter().map(|m| (group(&region, m, 1).to_vec(), group(&region, m, 2).to_vec())).collect();
    let mut uniq: Vec<&(Text, Text)> = vec![];
    for f in &found {
        if !uniq.contains(&f) {
            uniq.push(f);
        }
    }
    found.len() != uniq.len()
}

fn dedup(v: Vec<(String, Text)>) -> Vec<(String, Text)> {
    let mut out: Vec<(String, Text)> = vec![];
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    if !repeats(source, name) {
        return Some(vec![]);
    }
    let (mut switched, mut hoisted): (Vec<(String, Text)>, Vec<(String, Text)>) = (vec![], vec![]);
    for base in bases(source, name)? {
        for (start, text) in hoists(&base, name)? {
            hoisted.push((HOIST.to_string(), all(&text, name)?));
            hoisted.push((HOIST.to_string(), text.clone()));
            for (_, child) in embedded_if_tree_switch::variants(&text, name)? {
                if child[..start.min(child.len())] == text[..start.min(text.len())] && child.len() >= start && child[start..].starts_with(&t("switch")) {
                    switched.push((SWITCH.to_string(), all(&child, name)?));
                    switched.push((SWITCH.to_string(), child.clone()));
                }
            }
        }
    }
    let mut out = dedup(switched);
    out.truncate(LIMIT);
    let mut h = dedup(hoisted);
    h.truncate(LIMIT);
    out.extend(h);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "path_copy_hoist.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, x)| tuple(&[fs(&t(f)), fs(x)])))
        }
        _ => None,
    }
}
