//! reread_temporary_inline.py: a value m2c kept in a local ahead of the calls it is multiplied by, written whole at each read.
//! Complete for every argument (no keep-Python domain).
use super::accumulated_temporary_inline::{assigned, block_end, plain};
use super::integer_repair_support::{decl_regex, edit, locals_for, refs, view, IDENT, INTEGER};
use super::pattern_repairs::{group, re, rstrip, slice, span, Edit};
use super::wave3_m_util::{fullmatch, strip, sub};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "reread_temporary_inline";
const LIMIT: usize = 6;
const TYPE_WORDS: [&str; 12] = ["u8", "s8", "u16", "s16", "u32", "s32", "int", "short", "char", "unsigned", "signed", "long"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn rfind_before(t: &[char], ch: char, end: usize) -> isize {
    (0..end.min(t.len())).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

fn split_ws(t: &[char]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    let mut cur: Text = vec![];
    for &c in t {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `_sites(source, name)`: (local, child with that local's value written at each read) for each qualifying local.
fn sites(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let declared = locals_for(&part);
    let h0 = (rfind_before(clean, ';', part.opening).max(rfind_before(clean, '}', part.opening)) + 1) as usize;
    let header = slice(clean, h0, part.opening);
    let mut parameters: Vec<Text> = vec![];
    for hit in re(&format!(r"\b{INTEGER}\s+({IDENT})\s*(?=[,)])")).find_all(header) {
        let n = group(header, &hit, 1).to_vec();
        let amp = re(&format!(r"(?&)\s*{}\b", st(&n))).search(part.body(), 0).is_some();
        if !amp && !parameters.contains(&n) {
            parameters.push(n);
        }
    }
    let mut operands: Vec<Text> = declared.iter().map(|d| d.name(&part).to_vec()).collect();
    operands.extend(parameters);
    let call = re(r"\b(?!(?:if|while|for|switch|return|sizeof)\b)[A-Za-z_]\w*\s*\(");
    let statement = re(&format!(r"[ \t\n]*({IDENT})\s*(<<|>>|[-+*/%&|^])?=(?!=)([^;{{}}=]+);"));
    let label = re(&format!(r"(?<![?\w]){IDENT}\s*:(?!:)\s*(?!\s*\d)"));
    let qmark = re(r"\?[^;]*:");
    let narrow = cs(r"(?:unsigned\s+|signed\s+)?(?:char|short(?:\s+int)?)|[su](?:8|16)");
    let word = re(r"(?<!\w)[A-Za-z_]\w*");
    let mut result: Vec<(Text, Text)> = vec![];
    for decl in &declared {
        let local = decl.name(&part).to_vec();
        let mentions = refs(&part, decl);
        if mentions.len() < 3 {
            continue;
        }
        let first = mentions[0].0;
        match rstrip(slice(clean, part.opening, first)).last() {
            Some(c) if ";{}".contains(*c) => {}
            _ => continue,
        }
        let Some(found) = statement.match_at(clean, first) else { continue };
        if group(clean, &found, 1) != &local[..] || found[4].is_some() {
            continue;
        }
        let position = found[1].unwrap();
        let Some(bend) = block_end(&part, first) else { continue };
        let reads = &mentions[1..];
        if reads[0].0 < position || reads[reads.len() - 1].0 >= bend {
            continue;
        }
        let between = slice(clean, position, reads[reads.len() - 1].0);
        let tail = slice(clean, position, bend);
        if call.search(between, 0).is_none() || assigned(&local, tail) || label.search(&sub(&qmark, &[], between, 0), 0).is_some() {
            continue;
        }
        let (v0, v1) = span(&found, 3);
        let value = strip(&source[v0..v1]).to_vec();
        let bare = strip(&clean[v0..v1]);
        let others: Vec<Text> = operands.iter().filter(|o| **o != local).cloned().collect();
        if fullmatch(&[&cs(r"-?\w+")], 0, bare).is_some() || !plain(bare, &others) {
            continue;
        }
        let used: Vec<Text> = word
            .find_all(&value)
            .iter()
            .map(|m| value[m[0].unwrap()..m[1].unwrap()].to_vec())
            .filter(|w| !TYPE_WORDS.contains(&st(w).as_str()))
            .collect();
        if used.iter().any(|w| assigned(w, tail)) {
            continue;
        }
        let kind: Text = split_ws(decl.type_(&part)).join(&' ');
        let mut spelled: Text = [cs("(("), kind.clone(), cs(") ("), value.clone(), cs("))")].concat();
        if fullmatch(&[&narrow], 0, &kind).is_some() {
            spelled = [cs("((s32) "), spelled, cs(")")].concat();
        }
        let mut start = span(&found, 1).0;
        while start > 0 && (source[start - 1] == ' ' || source[start - 1] == '\t') {
            start -= 1;
        }
        let mut end = position;
        if (start == 0 || source[start - 1] == '\n') && source.get(end) == Some(&'\n') {
            end += 1;
        }
        let mut edits: Vec<Edit> = vec![(start, end, vec![])];
        for hit in reads {
            edits.push((hit.0, hit.1, spelled.clone()));
        }
        if let Some(line) = decl_regex().match_at(source, decl.start) {
            let (ls, le) = (line[0].unwrap(), line[1].unwrap());
            let begin = (rfind_before(source, '\n', ls) + 1) as usize;
            if strip(slice(source, begin, ls)).is_empty() && source.get(le) == Some(&'\n') {
                edits.push((begin, le + 1, vec![]));
            }
        }
        result.push((local, edit(source, &edits)));
    }
    result
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let found = sites(source, name);
    let mut children: Vec<Text> = vec![];
    if found.len() > 1 {
        let mut combined = source.to_vec();
        let mut done: Vec<Text> = vec![];
        loop {
            let left: Vec<(Text, Text)> = sites(&combined, name).into_iter().filter(|(l, _)| !done.contains(l)).collect();
            if left.is_empty() {
                break;
            }
            done.push(left[0].0.clone());
            combined = left[0].1.clone();
        }
        children.push(combined);
    }
    children.extend(found.iter().map(|(_, c)| c.clone()));
    let mut seen: Vec<Text> = vec![];
    for c in children {
        if !seen.contains(&c) {
            seen.push(c);
        }
    }
    seen.into_iter().filter(|c| c != source).take(LIMIT).map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "reread_temporary_inline.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
