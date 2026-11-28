//! pointer_table_deref.py: a byte table the target loads a pointer from, read through that pointer in the C too.
//! `int(text, 0)` of the literals the patterns accept is `int0`; a literal Python rejects (`010`) or that does not fit
//! makes the whole call `None` (the Python keeps the answer).
use super::csource::{blank, find, splitlines, strip, sub};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, splice, span, Edit};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
const LIMIT: usize = 8;

/// `int(text, 0)` for `-?(0x...|digits)`; `None` where Python raises (leading zeros) or the value is huge.
pub(super) fn int0(t: &[char]) -> Option<i128> {
    let (neg, t) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    let v = if t.len() > 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        i128::from_str_radix(&t[2..].iter().collect::<String>(), 16).ok()?
    } else {
        if !t.iter().all(|c| c.is_ascii_digit()) || t.is_empty() {
            return None;
        }
        if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
            return None;
        }
        t.iter().collect::<String>().parse::<i128>().ok()?
    };
    Some(if neg { -v } else { v })
}

/// `_offsets(asm)`: `{symbol: offsets the target accesses through a word loaded from it}`; `None`: an offset literal
/// Python's `int(x, 0)` would reject.
pub fn offsets(asm: &[char]) -> Option<BTreeMap<Text, BTreeSet<i128>>> {
    let load_rx = re(r"\blw\s+\$(\w+)\s*,\s*%lo\(\s*([A-Za-z_]\w*)\s*\)");
    let access_rx = re(r"\b(?:lbu|lb|lhu|lh|lw|lwc1|ldc1|sb|sh|sw|swc1|sdc1)\s+\$\w+\s*,\s*(-?(?:0x[0-9A-Fa-f]+|\d+))\(\$(\w+)\)");
    let writes_rx = re(r"^\s*(?!(?:sb|sh|sw|swc1|sdc1|b\w*|j|jr)\b)[a-z][\w.]*\s+\$(\w+)\b");
    let comment = re(r"/\*.*?\*/");
    let mut holds: BTreeMap<Text, Text> = BTreeMap::new();
    let mut found: BTreeMap<Text, BTreeSet<i128>> = BTreeMap::new();
    for raw in splitlines(asm) {
        let replaced = sub(&comment, raw, &[' ']);
        let line = strip(&replaced);
        if let Some(access) = access_rx.search(line, 0) {
            let reg = group(line, &access, 2);
            if let Some(sym) = holds.get(reg) {
                found.entry(sym.clone()).or_default().insert(int0(group(line, &access, 1))?);
            }
        }
        if let Some(written) = writes_rx.match_at(line, 0) {
            holds.remove(group(line, &written, 1));
        }
        if let Some(load) = load_rx.search(line, 0) {
            holds.insert(group(line, &load, 1).to_vec(), group(line, &load, 2).to_vec());
        }
        if line.starts_with(&['j', 'a', 'l']) {
            holds.clear();
        }
    }
    Some(found)
}

/// `_terms(text)`: the `+` terms of `text`, with parentheses around a whole sum opened.
pub fn terms(text: &[char]) -> Vec<Text> {
    let mut text: &[char] = strip(text);
    while text.first() == Some(&'(') && matches!(close(text, 0, '(', ')'), Some(c) if c == text.len() - 1 || c == text.len()) {
        text = strip(&text[1..text.len() - 1]);
    }
    let (mut parts, mut depth, mut last): (Vec<Text>, i64, usize) = (vec![], 0, 0);
    for (pos, &ch) in text.iter().enumerate() {
        depth += (ch == '(' || ch == '[') as i64 - (ch == ')' || ch == ']') as i64;
        // `text[pos - 1:pos]` is empty at 0 (the slice is `[-1:0]`)
        let prev = if pos == 0 { None } else { Some(text[pos - 1]) };
        let next = text.get(pos + 1).copied();
        if ch == '+' && depth == 0 && prev != Some('+') && next != Some('+') && next != Some('=') {
            parts.push(strip(&text[last..pos]).to_vec());
            last = pos + 1;
        }
    }
    parts.push(strip(&text[last..]).to_vec());
    if parts.len() > 1 && parts[0].first() == Some(&'(') {
        let mut head = terms(&parts[0]);
        head.extend(parts.drain(1..));
        return head;
    }
    parts
}

fn end_of(clean: &[char], opening: usize) -> Option<usize> {
    let stop = close(clean, opening, '(', ')')?;
    Some(if clean[stop - 1] == ')' { stop } else { stop + 1 })
}

fn index_of(clean: &[char], ch: char, from: usize) -> usize {
    (from..clean.len()).find(|&i| clean[i] == ch).unwrap()
}

fn edits_for(source: &[char], clean: &[char], sp: (usize, usize), symbol: &[char], offsets: &BTreeSet<i128>) -> Option<Vec<Edit>> {
    let cast = re(r"\*\s*(?=\(\s*\(?\s*(?:(?:unsigned|signed|struct)\s+)?[A-Za-z_]\w*\s*\*)");
    let number_rx = re(r"\s*(0[xX][0-9a-fA-F]+|\d+)\s*$");
    let ws_open = re(r"\s*\(");
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(&cast, clean, sp.0, sp.1) {
        let opening = index_of(clean, '(', hit[1].unwrap() - 1);
        let Some(stop) = end_of(clean, opening) else { continue };
        let inner = strip(slice(clean, opening + 1, stop - 1));
        let (cast_at, cast_stop, outer_stop) = if inner.first() == Some(&'(') {
            let cast_at = index_of(clean, '(', opening + 1);
            (cast_at, end_of(clean, cast_at), Some(stop))
        } else {
            (opening, Some(stop), None)
        };
        let Some(cast_stop) = cast_stop else { continue };
        if rstrip(slice(clean, cast_at + 1, cast_stop - 1)).last() != Some(&'*') {
            continue;
        }
        let Some(rest) = ws_open.match_at(clean, cast_stop) else { continue };
        let start = rest[1].unwrap() - 1;
        let Some(end) = end_of(clean, start) else { continue };
        if matches!(outer_stop, Some(o) if end > o) {
            continue;
        }
        let ts = terms(slice(source, start + 1, end - 1));
        if ts.len() < 2 || ts[0] != symbol {
            continue;
        }
        let last = ts.last().unwrap();
        let Some(number) = number_rx.match_at(last, 0) else { continue };
        let digits = group(last, &number, 1);
        if !offsets.contains(&int0(digits)?) {
            continue;
        }
        let base: Text = ts[..ts.len() - 1].iter().enumerate().flat_map(|(k, t)| {
            let mut v = if k > 0 { cs(" + ") } else { vec![] };
            v.extend(t);
            v
        }).collect();
        let digits_s: String = digits.iter().collect();
        let base_s: String = base.iter().collect();
        let text = if ts.len() > 2 { format!("(*(u8 **)({base_s}) + {digits_s})") } else { format!("(*(u8 **){base_s} + {digits_s})") };
        edits.push((start, end, cs(&text)));
    }
    Some(edits)
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut e = edits.to_vec();
    e.sort();
    e.reverse();
    splice(source.to_vec(), &e)
}

/// `variants(source, name, asm='', header='')`; `None` where `int(x, 0)` raises.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let mut declared = blank(header);
    declared.push('\n');
    declared.extend_from_slice(&clean);
    let mut per: Vec<Vec<Edit>> = vec![];
    for (symbol, offs) in offsets(asm)? {
        let sym: String = escape(&symbol).iter().collect();
        if re(&format!(r"\b(?:u8|s8|char)\s+{sym}\s*\[")).search(&declared, 0).is_none() {
            continue;
        }
        let edits = edits_for(source, &clean, sp, &symbol, &offs)?;
        if !edits.is_empty() {
            per.push(edits);
        }
    }
    let mut out: Vec<Text> = vec![];
    if per.len() > 1 {
        let all: Vec<Edit> = per.iter().flatten().cloned().collect();
        out.push(apply(source, &all));
    }
    out.extend(per.iter().map(|e| apply(source, e)));
    out.truncate(LIMIT);
    Some(out.into_iter().map(|c| (cs("pointer_table_deref"), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let atext = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "pointer_table_deref._terms" => Some(list(&terms(&text(a[0])), |t| s(t))),
        "pointer_table_deref.variants" => {
            Some(variants(&text(a[0]), &text(a[1]), &atext(a[2]), &text(a[3])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
