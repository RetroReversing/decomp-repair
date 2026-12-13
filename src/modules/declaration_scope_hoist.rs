//! declaration_scope_hoist.py: a local declared at the start of an inner block, moved to the function's own declarations in
//! `spXX` order. Complete.
use super::declaration_scope_sink_repairs::blocks;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "declaration_scope_hoist";
const LIMIT: usize = 6;
const KEYWORDS: [&str; 6] = ["return", "case", "else", "goto", "sizeof", "do"];

/// One `DECLARATION` match: whole span, `type` span and `name` span.
#[derive(Clone)]
struct Decl {
    start: usize,
    end: usize,
    ty: (usize, usize),
    name: (usize, usize),
}

/// `OFFSET.match(name)`: the hex digits of `spXX` as a comparable key (no leading zeros, so longer is larger).
fn offset(name: &[char]) -> Option<(usize, Text)> {
    if name.len() < 3 || name[0] != 's' || name[1] != 'p' || !name[2..].iter().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let digits: Text = name[2..].iter().map(|c| c.to_ascii_lowercase()).collect();
    let lead = digits.iter().take_while(|&&c| c == '0').count();
    let digits: Text = digits[lead..].to_vec();
    Some((digits.len(), digits))
}

fn line_of(clean: &[char], m: &Decl) -> (usize, usize) {
    let start = clean[..m.ty.0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let end = (m.end..clean.len()).find(|&i| clean[i] == '\n').map_or(clean.len(), |i| i + 1);
    (start, end)
}

fn count(clean: &[char], c: char, a: usize, b: usize) -> i64 {
    slice(clean, a, b).iter().filter(|&&x| x == c).count() as i64
}

fn where_(top: &[Text], local: &[char]) -> usize {
    let mine = offset(local);
    let mut last_named: Option<usize> = None;
    for (index, other) in top.iter().enumerate() {
        if let (Some(m), Some(t)) = (&mine, offset(other)) {
            if t > *m {
                return index;
            }
            last_named = Some(index);
        }
    }
    if mine.is_some() {
        if let Some(l) = last_named {
            return l + 1;
        }
    }
    top.len()
}

fn statement_block(clean: &[char], all: &[(usize, usize)], position: usize) -> bool {
    let holders = all.iter().filter(|b| b.0 < position && position < b.1);
    let Some(opening) = holders.map(|b| b.0).max() else { return false };
    re(r"\b(?:struct|union|enum)\b[^{};()]*$").search(slice(clean, opening.saturating_sub(120), opening), 0).is_none()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let all = blocks(clean, part.opening, part.end);
    let Some(outer) = all.iter().find(|b| b.0 == part.opening) else { return vec![] };
    let (body_start, body_end) = (part.opening + 1, outer.1);
    let decl_re = re(&format!(r"\s*((?:(?:unsigned|signed|const|register)\s+)*{IDENT}(?:\s+{IDENT})?[\s*]*?)\b({IDENT})\s*;"));
    let control = re(r"\b(?:return|goto|break|continue|case|default|else|typedef|extern|static)\b");
    let (mut top, mut inner): (Vec<Decl>, Vec<Decl>) = (vec![], vec![]);
    for m in finditer(&decl_re, clean, body_start, body_end) {
        let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), ty: (m[2].unwrap(), m[3].unwrap()), name: (m[4].unwrap(), m[5].unwrap()) };
        let ty = &clean[d.ty.0..d.ty.1];
        let last_word = strip(ty).split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).next_back().unwrap_or(&[]);
        if control.search(ty, 0).is_some() || KEYWORDS.iter().any(|k| last_word == &cs(k)[..]) {
            continue;
        }
        let before: Text = {
            let p = &clean[..d.ty.0];
            let mut e = p.len();
            while e > 0 && py_isspace(p[e - 1]) {
                e -= 1;
            }
            p[..e].last().map_or(vec![], |&c| vec![c])
        };
        if !(before.is_empty() || [';', '{', '}'].contains(&before[0])) {
            continue;
        }
        let depth = count(clean, '{', body_start, d.start) - count(clean, '}', body_start, d.start);
        if depth == 0 {
            let (start, end) = line_of(clean, &d);
            if strip(slice(clean, start, d.ty.0)).is_empty() && strip(slice(clean, d.end, end)).is_empty() {
                top.push(d);
            }
        } else if statement_block(clean, &all, d.start) {
            inner.push(d);
        }
    }
    if inner.is_empty() || top.is_empty() {
        return vec![];
    }
    let region = slice(clean, body_start, body_end);
    let mut seen: Vec<(Text, usize)> = vec![];
    for m in re(&format!(r"(?<![\w.>])({IDENT})[\s*]+({IDENT})\s*[;,\[=](?!=)")).find_all(region) {
        let kind = &region[m[2].unwrap()..m[3].unwrap()];
        if KEYWORDS.iter().any(|k| kind == &cs(k)[..]) {
            continue;
        }
        let local = region[m[4].unwrap()..m[5].unwrap()].to_vec();
        match seen.iter_mut().find(|(k, _)| *k == local) {
            Some(e) => e.1 += 1,
            None => seen.push((local, 1)),
        }
    }
    let movable: Vec<Decl> = inner
        .iter()
        .filter(|d| {
            let n = &clean[d.name.0..d.name.1];
            seen.iter().find(|(k, _)| k == n).map(|e| e.1) == Some(1)
                && re(&format!(r"(?&)\s*{}\b", escape(n).iter().collect::<String>())).search(region, 0).is_none()
        })
        .cloned()
        .collect();
    if movable.is_empty() {
        return vec![];
    }
    let last_top = top.iter().map(|d| line_of(clean, d).1).max().unwrap();
    let moved = |chosen: &[Decl]| -> Text {
        let mut order: Vec<(Text, usize, Option<Text>)> = top.iter().map(|d| (clean[d.name.0..d.name.1].to_vec(), line_of(clean, d).0, None)).collect();
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut by_start: Vec<&Decl> = chosen.iter().collect();
        by_start.sort_by_key(|d| d.start);
        for d in by_start {
            let (mut start, mut end) = line_of(clean, d);
            if !strip(slice(source, start, d.ty.0)).is_empty() || !strip(slice(source, d.end, end)).is_empty() {
                (start, end) = (d.ty.0, d.end);
            }
            edits.push((start, end, vec![]));
        }
        let first = line_of(clean, &top[0]).0;
        let indent: Text = source[first.min(source.len())..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut by_key: Vec<&Decl> = chosen.iter().collect();
        by_key.sort_by_key(|d| match offset(&clean[d.name.0..d.name.1]) {
            Some(k) => k,
            None => (16, cs("1000000000000000")), // 1 << 60
        });
        for d in by_key {
            let nm = clean[d.name.0..d.name.1].to_vec();
            let names: Vec<Text> = order.iter().map(|e| e.0.clone()).collect();
            let index = where_(&names, &nm);
            let at = if index < order.len() { order[index].1 } else { last_top };
            let mut text = indent.clone();
            text.extend_from_slice(strip(&source[d.ty.0..d.end]));
            text.push('\n');
            order.insert(index, (nm, at, Some(text)));
        }
        let mut inserts: Vec<(usize, Text)> = vec![];
        for (_, at, text) in &order {
            if let Some(text) = text {
                match inserts.iter_mut().find(|(k, _)| k == at) {
                    Some(e) => e.1.extend_from_slice(text),
                    None => inserts.push((*at, text.clone())),
                }
            }
        }
        for (at, text) in inserts {
            edits.push((at, at, text));
        }
        edit(source, &edits)
    };
    let mut found = vec![];
    if movable.len() > 1 {
        found.push((FAMILY.to_string(), moved(&movable)));
    }
    for d in movable.iter().take(LIMIT) {
        found.push((FAMILY.to_string(), moved(std::slice::from_ref(d))));
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "declaration_scope_hoist.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
