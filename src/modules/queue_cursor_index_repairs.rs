//! queue_cursor_index_repairs.py: m2c's cursors over a work queue on the stack, written back as the indexed accesses
//! the counter already names. Complete for every argument (no keep-Python domain).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice, slice_from, Edit};
use super::wave3_m_util::{fullmatch, grp, span, Caps};
use super::{cs, escape};
use crate::scan::py_isalnum;

type Text = Vec<char>;

const FAMILY: &str = "queue_cursor_index";
const NM: &str = r"(?<![\w.>])(?<!->)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn count_step(ident: &str) -> String {
    format!(r"(?:({ident})\s*\+\+|\+\+\s*({ident})|({ident})\s*\+=\s*1)\s*;")
}

/// `_declaration_types(part)`.
fn declaration_types(body: &[char]) -> Vec<Text> {
    let mut found: Vec<Text> = vec![];
    for decl in re(&format!(r"(?:(?<=[;{{}}])|^)\s*(?:(?:unsigned|signed|const|struct)\s+)*{IDENT}\s+([^;(){{}}=]*);")).find_all(body) {
        let d = grp(body, &decl, 1).unwrap();
        for item in re(&format!(r"\**\s*({IDENT})\s*\[")).find_all(d) {
            let n = grp(d, &item, 1).unwrap().to_vec();
            if !found.contains(&n) {
                found.push(n);
            }
        }
    }
    found
}

/// `_block_end(clean, at, limit)`.
fn block_end(clean: &[char], at: usize, limit: usize) -> Option<usize> {
    let mut depth = 0;
    for pos in at..limit {
        if clean[pos] == '{' {
            depth += 1;
        } else if clean[pos] == '}' {
            if depth == 0 {
                return Some(pos);
            }
            depth -= 1;
        }
    }
    None
}

fn counter_moves(text: &[char], n: &str) -> usize {
    re(&format!(r"{NM}{n}\s*(?:\+\+|--|\+=|-=|=(?!=))|(?:\+\+|--)\s*{n}\b|(?&)\s*{n}\b")).find_all(text).len()
}

fn first_name(clean_region: &[char], s: &Caps) -> Text {
    for g in [2, 3, 4] {
        if let Some(x) = grp(clean_region, s, g) {
            return x.to_vec();
        }
    }
    vec![]
}

#[allow(clippy::too_many_arguments)]
fn rewrite(clean: &[char], lo: usize, hi: usize, arrays: &[Text], cursor: &[char], array: &[char], index: &[char], start: usize, end: usize) -> Option<Vec<Edit>> {
    let stop = block_end(clean, end, hi)?;
    let region = slice(clean, end, stop);
    let cur = st(cursor);
    let stores: Vec<Caps> = finditer(
        &re(&format!(r"{NM}\*\s*{cur}\s*\+\+\s*=(?!=)([^;{{}}]*);\s*{}", count_step(IDENT))),
        region,
        0,
        region.len(),
    );
    let mut n: Text = index.to_vec();
    if n == ['0'] {
        let mut names: Vec<Text> = vec![];
        for s in &stores {
            let x = first_name(region, s);
            if !names.contains(&x) {
                names.push(x);
            }
        }
        if names.len() != 1 {
            return None;
        }
        n = names.pop().unwrap();
        let before = slice(clean, lo, start);
        let ns = st(&n);
        let writes = re(&format!(r"{NM}{ns}\s*(?:=(?!=)|\+\+|\+=|-=|--)|(?:\+\+|--)\s*{ns}\b|(?&)\s*{ns}\b")).find_all(before);
        let last = writes.last()?;
        re(&format!(r"{ns}\s*=\s*0\s*;")).match_at(slice_from(before, last[0].unwrap()), 0)?;
    }
    if arrays.contains(&n) || n == cursor || fullmatch(&[&cs(IDENT)], 0, &n).is_none() {
        return None;
    }
    if stores.iter().any(|s| first_name(region, s) != n) {
        return None;
    }
    let ns = st(&n);
    let mut edits: Vec<Edit> = vec![];
    let mut spans: Vec<(usize, usize)> = vec![];
    for s in &stores {
        let (g1s, g1e) = span(s, 1);
        let mut rep = array.to_vec();
        rep.extend(cs(&format!("[{ns}] =")));
        rep.extend_from_slice(&region[g1s..g1e]);
        rep.push(';');
        edits.push((end + s[0].unwrap(), end + g1e + 1, rep));
        spans.push((s[0].unwrap(), g1e + 1));
    }
    let steps = finditer(&re(&format!(r"(?<![\w.>*])(?<!->){cur}\s*\+\+\s*;|\+\+\s*{cur}\s*;|{NM}{cur}\s*\+=\s*1\s*;")), region, 0, region.len());
    let pair = count_step(&ns);
    for step in &steps {
        let (ss, se) = span(step, 0);
        let paired = re(&format!(r"\s*{pair}")).match_at(slice_from(region, se), 0).is_some() || re(&format!(r"{pair}\s*$")).search(&region[..ss], 0).is_some();
        if !paired {
            return None;
        }
        edits.push((end + ss, end + se, vec![]));
        spans.push((ss, se));
    }
    for u in re(&format!(r"{NM}{cur}\b")).find_all(region) {
        let (us, ue) = span(&u, 0);
        if spans.iter().any(|&(a, b)| a <= us && us < b) {
            continue;
        }
        let before = rstrip(&region[..us]);
        let after = slice_from(region, ue);
        let prev = if before.len() >= 2 { Some(before[before.len() - 2]) } else { None };
        let bad = before.last() != Some(&'*')
            || prev.map_or(false, py_isalnum)
            || prev.map_or(true, |c| ")]_".contains(c))
            || re(r"\s*(?:\+\+|--|\[|[-+*/&|^<>]?=(?!=))").match_at(after, 0).is_some();
        if bad {
            return None;
        }
        let mut rep = array.to_vec();
        rep.extend(cs(&format!("[{ns}]")));
        edits.push((end + before.len() - 1, end + ue, rep));
    }
    if counter_moves(region, &ns) != stores.len() + steps.len() || (stores.is_empty() && steps.is_empty() && edits.is_empty()) {
        return None;
    }
    Some(edits)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|goto|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let arrays = declaration_types(part.body());
    if arrays.is_empty() {
        return vec![];
    }
    let (lo, hi, clean) = (part.opening + 1, part.end - 1, &part.clean);
    let names: Vec<String> = arrays.iter().map(|a| st(&escape(a))).collect();
    let names = names.join("|");
    let mut edits: Vec<Edit> = vec![];
    let mut cursors: Vec<Text> = vec![];
    let region = slice(clean, lo, hi);
    let hit_re = re(&format!(
        r"(?:(?<=[;{{}}])|^)\s*(?P<c>{IDENT})\s*=\s*(?:(?&)\s*(?P<a>{names})\s*\[\s*(?P<x>{IDENT}|0)\s*\]|(?P<b>{names}))\s*;"
    ));
    for hit in hit_re.find_all(region) {
        let cursor = grp(region, &hit, 1).unwrap().to_vec();
        if arrays.contains(&cursor) {
            continue;
        }
        let array = grp(region, &hit, 2).or_else(|| grp(region, &hit, 4)).unwrap().to_vec();
        let index = grp(region, &hit, 3).map(|x| x.to_vec()).unwrap_or_else(|| cs("0"));
        let (hs, he) = span(&hit, 0);
        if let Some(found) = rewrite(clean, lo, hi, &arrays, &cursor, &array, &index, lo + hs, lo + he) {
            edits.extend(found);
            edits.push((lo + hs, lo + he, vec![]));
            if !cursors.contains(&cursor) {
                cursors.push(cursor);
            }
        }
    }
    if cursors.is_empty() {
        return vec![];
    }
    let rewritten = edit(clean, &edits);
    let mut drops: Vec<(Text, Caps)> = vec![];
    let body = part.body();
    for cursor in &cursors {
        let cn = st(cursor);
        let mentions = re(&format!(r"{NM}{cn}\b")).find_all(slice(&rewritten, lo, hi)).len();
        let declaration = re(&format!(
            r"(?:(?<=[;{{}}])|^)\s*((?:(?:unsigned|signed|const|struct)\s+)*{IDENT})\s+([^;(){{}}=\[\]]*\b{cn}\b[^;(){{}}=\[\]]*);"
        ))
        .search(body, 0);
        match declaration {
            Some(d) if mentions == 1 => drops.push((cursor.clone(), d)),
            _ => return vec![],
        }
    }
    let mut by_declaration: Vec<(usize, Caps, Vec<Text>)> = vec![];
    for (cursor, d) in &drops {
        let key = d[0].unwrap();
        if !by_declaration.iter().any(|(k, _, _)| *k == key) {
            let list = grp(body, d, 2).unwrap();
            let items: Vec<Text> = list.split(|&c| c == ',').map(|i| super::wave3_m_util::strip(i).to_vec()).collect();
            by_declaration.push((key, d.clone(), items));
        }
        let entry = by_declaration.iter_mut().find(|(k, _, _)| *k == key).unwrap();
        let pat = cs(&format!(r"\**\s*{}", st(&escape(cursor))));
        entry.2.retain(|i| fullmatch(&[&pat], 0, i).is_none());
    }
    for (_, d, items) in &by_declaration {
        let mut rep: Text = vec![];
        if !items.is_empty() {
            rep.extend_from_slice(grp(body, d, 1).unwrap());
            rep.push(' ');
            rep.extend(items.join(&[',', ' '][..]));
            rep.push(';');
        }
        edits.push((lo + d[0].unwrap(), lo + d[1].unwrap(), rep));
    }
    vec![(FAMILY.to_string(), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "queue_cursor_index_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
