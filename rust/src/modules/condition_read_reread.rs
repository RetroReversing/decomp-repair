//! condition_read_reread.py: a narrow local that holds a memory read and is only tested, written as the read at each test.
//! `variants(source, name)`; `None` where Python's `int(text, 0)` raises (a decimal mask with a leading zero).
use super::csource::strip;
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View, IDENT};
use super::pattern_repairs::{close, close_paren, contains, finditer, lstrip, py_int, re, rstrip};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
const FAMILY: &str = "condition_read_reread";
const LIMIT: usize = 8;

/// `_NARROW`: the type spelling to its mask (`None` inside is "no mask").
fn narrow(kind: &[char]) -> Option<Option<i128>> {
    Some(match st(kind).as_str() {
        "u8" | "unsigned char" => Some(0xFF),
        "u16" | "unsigned short" => Some(0xFFFF),
        "s8" | "s16" | "signed char" | "signed short" | "short" | "char" => None,
        _ => return None,
    })
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn squash(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn call_rx() -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>])(?!(?:if|while|for|switch|return|sizeof)\b){IDENT}\s*\(|[\)\]]\s*\(\s*\)"))
}

fn assign_rx() -> crate::pyre::Regex {
    re(r"(?<![=!<>])(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--")
}

fn conditions(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut found = vec![];
    for hit in finditer(&re(r"\bif\s*\("), clean, start, end) {
        if let Some(stop) = close_paren(clean, hit[1].unwrap() - 1).filter(|&s| s != 0) {
            found.push((hit[1].unwrap(), stop - 1));
        }
    }
    found
}

fn block_end(clean: &[char], at: usize, end: usize) -> usize {
    let mut depth = 0i64;
    for hit in finditer(&re(r"[{}]"), clean, at, end) {
        let p = hit[0].unwrap();
        if clean[p] == '{' {
            depth += 1;
        } else if depth == 0 {
            return p;
        } else {
            depth -= 1;
        }
    }
    end
}

fn path(clean: &[char], start: usize, use_: usize) -> Text {
    let text = &clean[start..use_];
    let (mut pieces, mut position): (Text, usize) = (vec![], 0);
    for hit in re(r"\{").find_all(text) {
        let h = hit[0].unwrap();
        if h < position {
            continue;
        }
        if let Some(stop) = close(text, h, '{', '}').filter(|&s| s != 0) {
            if re(r"\s*else\b").match_at(&text[stop..], 0).is_some() {
                pieces.extend_from_slice(&text[position..h]);
                position = stop;
            }
        }
    }
    pieces.extend_from_slice(&text[position..]);
    pieces
}

fn quiet(path: &[char], names: &BTreeSet<Text>, reads: &BTreeSet<Text>) -> bool {
    if call_rx().search(path, 0).is_some() {
        return false;
    }
    let plain = re(&format!(r"(?:^|[;{{}}:)]|\belse\b)\s*(?:(?:{IDENT})\s+)?({IDENT})\s*$"));
    for hit in assign_rx().find_all(path) {
        let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
        if st(&path[a..b]) == "++" || st(&path[a..b]) == "--" {
            return false;
        }
        let before = &path[..a];
        let Some(t) = plain.search(before, 0) else { return false };
        let target = before[t[2].unwrap()..t[3].unwrap()].to_vec();
        if !names.contains(&target) || reads.contains(&target) {
            return false;
        }
    }
    true
}

struct Web {
    decl: Decl,
    set: (usize, usize),
    read: Text,
    uses: Vec<(usize, usize)>,
}

fn webs(part: &View) -> Vec<Web> {
    let clean = &part.clean;
    let declared = locals_for(part);
    let names: BTreeSet<Text> = declared.iter().map(|d| d.name(part).to_vec()).collect();
    let mut found = vec![];
    for decl in &declared {
        let kind = squash(decl.type_(part));
        if narrow(&kind).is_none() {
            continue;
        }
        let name = decl.name(part).to_vec();
        let n = st(&name);
        let set_rx = re(&format!(r"(?<=[;{{}}])\s*\b{n}\s*=(?!=)\s*(?P<read>[^;{{}}]+);"));
        let gr = set_rx.names["read"];
        let sets: Vec<Vec<Option<usize>>> = set_rx.find_all(&clean[..part.end]).into_iter().filter(|h| h[0].unwrap() > part.opening).collect();
        let every = refs(part, decl);
        for (index, hit) in sets.iter().enumerate() {
            let (rs, re_) = (hit[2 * gr].unwrap(), hit[2 * gr + 1].unwrap());
            let read = strip(&part.source[rs..re_]).to_vec();
            let masked = strip(&clean[rs..re_]).to_vec();
            if !(masked.first() == Some(&'*') || (masked.len() >= 2 && masked[0] == '(' && masked[1] == '*') || contains(&masked, "->"))
                || call_rx().search(&masked, 0).is_some()
                || assign_rx().search(&masked, 0).is_some()
                || re(&format!(r"\b{n}\b")).search(&masked, 0).is_some()
            {
                continue;
            }
            let mut stop = block_end(clean, hit[1].unwrap(), part.end);
            if index + 1 < sets.len() {
                stop = stop.min(sets[index + 1][0].unwrap());
            }
            let uses: Vec<(usize, usize)> = every.iter().copied().filter(|&(s, _)| hit[1].unwrap() <= s && s < stop).collect();
            let conds = conditions(clean, hit[1].unwrap(), stop);
            if uses.len() < 2 || !uses.iter().all(|&(s, _)| conds.iter().any(|&(a, b)| a <= s && s < b)) {
                continue;
            }
            let reads: BTreeSet<Text> = re(IDENT).find_all(&masked).iter().map(|m| masked[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
            if !uses.iter().all(|&(s, _)| quiet(&path(clean, hit[1].unwrap(), s), &names, &reads)) {
                continue;
            }
            found.push(Web { decl: decl.clone(), set: (hit[0].unwrap(), hit[1].unwrap()), read, uses });
        }
    }
    found
}

/// `int(text, 0)` of `0x..` or decimal digits; `None` = ValueError.
fn int0(t: &[char]) -> Option<i128> {
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(t, 10)
}

fn rewrite(part: &View, chosen: &[&Web]) -> Option<Text> {
    let clean = &part.clean;
    let mut changes: Vec<(usize, usize, Text)> = vec![];
    let mut taken: BTreeMap<Text, usize> = BTreeMap::new();
    let tail_rx = re(r"\s*&\s*(0[xX][0-9A-Fa-f]+|\d+)\b");
    for w in chosen {
        let (start, stop) = w.set;
        let mask = narrow(&squash(w.decl.type_(part))).unwrap();
        let gap = start + clean[start..stop].len() - lstrip(&clean[start..stop]).len();
        let line = super::csource::rfind_char(&part.source, '\n', gap);
        let alone = line >= start as isize && strip(&part.source[line as usize..gap]).is_empty();
        changes.push((if alone { line as usize } else { gap }, stop, vec![]));
        for &(a, b0) in &w.uses {
            let mut b = b0;
            let mut text: Text = [cs("("), w.read.clone(), cs(")")].concat();
            let tail = tail_rx.match_at(clean, b);
            let before = rstrip(&clean[..a]);
            if let (Some(t), Some(m)) = (&tail, mask) {
                let value = int0(&clean[t[2].unwrap()..t[3].unwrap()])?;
                if value == m && before.last() == Some(&'(') && lstrip(&clean[t[1].unwrap()..]).first() == Some(&')') {
                    text = w.read.clone();
                    b = t[1].unwrap();
                }
            }
            changes.push((a, b, text));
        }
        *taken.entry(w.decl.name(part).to_vec()).or_insert(0) += w.uses.len() + 1;
    }
    for w in chosen {
        let name = w.decl.name(part).to_vec();
        if taken.get(&name).copied() != Some(refs(part, &w.decl).len()) {
            continue;
        }
        let a = super::csource::rfind_char(&part.source, '\n', w.decl.start);
        let a = if a > part.opening as isize && strip(&part.source[a as usize..w.decl.start]).is_empty() { a as usize } else { w.decl.start };
        let item = (a, w.decl.end, vec![]);
        if !changes.contains(&item) {
            changes.push(item);
        }
    }
    let _ = escape;
    Some(edit(&part.source, &changes))
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut all = webs(&part);
    all.truncate(LIMIT);
    let mut chosen: Vec<Vec<&Web>> = vec![];
    if all.len() > 1 {
        chosen.push(all.iter().collect());
    }
    chosen.extend(all.iter().map(|w| vec![w]));
    let mut out: Vec<(Text, Text)> = vec![];
    for group in chosen {
        let text = rewrite(&part, &group)?;
        let item = (cs(FAMILY), text.clone());
        if text != source && !out.contains(&item) {
            out.push(item);
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "condition_read_reread.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
