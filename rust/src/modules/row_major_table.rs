//! row_major_table.py: a table of rows addressed as `table[row][column]`, where m2c walked a word and an address.
//! Complete for every argument of `variants(source, name)`, except that the Python raises on a product like `x = row * 010;`
//! (a decimal with a leading zero) and on numbers over 128 bits: `variants` returns `None` there (the dispatch says `ni`).
use super::csource::blank;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, re, slice, Edit};
use super::wave3_m_util::{fullmatch, int0, strip};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "row_major_table";
const STOP: &str = r"[^;{}]";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn gr<'a>(t: &'a [char], m: &[Option<usize>], n: usize) -> &'a [char] {
    &t[m[2 * n].unwrap()..m[2 * n + 1].unwrap()]
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn operand(text: &[char]) -> bool {
    let text = strip(text);
    if fullmatch(&[&cs(&format!("{IDENT}|{NUMBER}"))], 0, text).is_some() {
        return true;
    }
    if text.first() == Some(&'(') && close(text, 0, '(', ')') == Some(text.len()) {
        return true;
    }
    text.starts_with(&cs("*(")) && close(text, 1, '(', ')') == Some(text.len())
}

type Spans = Vec<(Text, (usize, usize))>;

fn externs(clean: &[char]) -> (Spans, Spans) {
    let mut put = |v: &mut Spans, k: Text, s: (usize, usize)| match v.iter_mut().find(|(n, _)| *n == k) {
        Some(e) => e.1 = s,
        None => v.push((k, s)),
    };
    let (mut words, mut arrays): (Spans, Spans) = (vec![], vec![]);
    let w = re(&format!(r"(?m)^[ \t]*extern\s+(?:s32|u32|int)\s+({IDENT})\s*;[ \t]*$"));
    for hit in w.find_all(clean) {
        put(&mut words, gr(clean, &hit, 1).to_vec(), (hit[0].unwrap(), hit[1].unwrap()));
    }
    let a = re(&format!(r"(?m)^[ \t]*extern\s+(?:u8|s8|char|unsigned char)\s+({IDENT})\s*\[\s*\]\s*;[ \t]*$"));
    for hit in a.find_all(clean) {
        put(&mut arrays, gr(clean, &hit, 1).to_vec(), (hit[0].unwrap(), hit[1].unwrap()));
    }
    (words, arrays)
}

fn get<'a, T>(v: &'a [(Text, T)], k: &[char]) -> Option<&'a T> {
    v.iter().find(|(n, _)| n == k).map(|(_, x)| x)
}

fn statement_end(clean: &[char], at: usize, limit: usize) -> Option<usize> {
    if let Some(hit) = re(r"if\s*\(").match_at(clean, at) {
        return close(clean, hit[1].unwrap() - 1, '(', ')');
    }
    let end = (at..limit.min(clean.len())).find(|&i| clean[i] == ';')?;
    if slice(clean, at, end).contains(&'{') { None } else { Some(end + 1) }
}

fn reads(clean: &[char], after: usize, pointer: &[char], limit: usize, skippable: &[&Text]) -> Option<Vec<(usize, usize)>> {
    let mut at = after;
    let assign = re(&format!(r"({IDENT})\s*=\s*({IDENT})\s*;"));
    loop {
        while at < limit && py_isspace(clean[at]) { at += 1; }
        if let Some(hit) = assign.match_at(clean, at) {
            if skippable.iter().any(|s| s[..] == *gr(clean, &hit, 2)) {
                at = hit[1].unwrap();
                continue;
            }
        }
        break;
    }
    let end = statement_end(clean, at, limit).filter(|&e| e != 0)?;
    let word = esc(pointer);
    let bounded = &clean[..limit.min(clean.len())];
    let again = re(&format!(r"(?<![\w.>]){word}\s*=(?!=)")).search(bounded, after);
    let region = again.map_or(limit, |m| m[0].unwrap());
    let spans: Vec<(usize, usize)> = re(&format!(r"\(\s*\*\s*{word}\s*\)|\*\s*{word}\b"))
        .find_all(slice(clean, at, end))
        .iter()
        .map(|h| (at + h[0].unwrap(), at + h[1].unwrap()))
        .collect();
    for &(begin, _) in &spans {
        let lead = super::wave3_m_util::rstrip(&clean[..begin]);
        if let Some(&c) = lead.last() {
            if c.is_alphanumeric() || "_)]".contains(c) {
                return None;
            }
        }
    }
    let wr = re(&format!(r"\b{word}\b"));
    let named = wr.find_all(slice(clean, after, region)).len();
    let covered: usize = spans.iter().map(|&(a, b)| wr.find_all(slice(clean, a, b)).len()).sum();
    if !spans.is_empty() && named == covered { Some(spans) } else { None }
}

type Product = (Text, i128, (usize, usize));

fn product_defs(clean: &[char], part: &View) -> Result<Vec<(Text, Product)>, ()> {
    let body = &clean[part.opening..part.end.min(clean.len())];
    let mut found: Vec<(Text, Product)> = vec![];
    let r = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*({IDENT})\s*\*\s*({NUMBER})\s*;"));
    for hit in r.find_all(body) {
        let k: Text = gr(body, &hit, 3).iter().copied().collect::<Text>();
        let trimmed: &[char] = {
            let mut e = k.len();
            while e > 0 && "uUlL".contains(k[e - 1]) { e -= 1; }
            &k[..e]
        };
        let n = int0(trimmed).map_err(|_| ())?.ok_or(())? as i128;
        let v = (gr(body, &hit, 2).to_vec(), n, (part.opening + hit[0].unwrap(), part.opening + hit[1].unwrap()));
        let t = gr(body, &hit, 1).to_vec();
        match found.iter_mut().find(|(n, _)| *n == t) {
            Some(e) => e.1 = v,
            None => found.push((t, v)),
        }
    }
    let mut seen: Vec<(Text, usize)> = vec![];
    for hit in re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)")).find_all(body) {
        let t = gr(body, &hit, 1).to_vec();
        match seen.iter_mut().find(|(n, _)| *n == t) {
            Some(e) => e.1 += 1,
            None => seen.push((t, 1)),
        }
    }
    Ok(found.into_iter().filter(|(t, _)| get(&seen, t) == Some(&1)).collect())
}

fn assigned_between(clean: &[char], name: &[char], start: usize, end: usize) -> bool {
    let n = esc(name);
    re(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)")).search(slice(clean, start, end), 0).is_some()
}

type EditRow = (Text, usize, usize, Text);

/// `Ok(None)`: the Python's `_scan` returns None (a table needing two row lengths, or an `int()` ValueError inside its `try`).
fn scan(part: &View, words: &Spans, arrays: &Spans) -> Result<Option<(Vec<(Text, i128)>, Vec<EditRow>)>, ()> {
    let (clean, limit, first) = (&part.clean, part.end, part.opening);
    let products = product_defs(clean, part)?;
    let mut strides: Vec<(Text, i128)> = vec![];
    let mut edits: Vec<EditRow> = vec![];
    let scope = &clean[first..limit.min(clean.len())];
    let skip: Vec<&Text> = arrays.iter().map(|(n, _)| n).collect();
    // add(); false: the Python's ValueError
    let mut add = |table: &[char], k: i128, rows: Vec<(usize, usize, Text)>| -> bool {
        match strides.iter().find(|(n, _)| n == table) {
            Some((_, old)) if *old != k => return false,
            Some(_) => {}
            None => strides.push((table.to_vec(), k)),
        }
        edits.extend(rows.into_iter().map(|(a, b, t)| (table.to_vec(), a, b, t)));
        true
    };
    let intk = |t: &[char]| -> Result<Option<i128>, ()> {
        let mut e = t.len();
        while e > 0 && "uUlL".contains(t[e - 1]) { e -= 1; }
        match int0(&t[..e]) {
            Err(()) => Ok(None),
            Ok(None) => Err(()),
            Ok(Some(n)) => Ok(Some(n as i128)),
        }
    };
    let r1 = re(&format!(
        r"({IDENT})\s*=\s*\(?\s*&\s*({IDENT})\s*\)?\s*\+\s*({STOP}+?)\s*\*\s*({NUMBER})\s*;\s*\1\s*\+=\s*({STOP}+?)\s*;"
    ));
    for hit in r1.find_all(scope) {
        let (start, end) = (first + hit[0].unwrap(), first + hit[1].unwrap());
        let Some(k) = intk(gr(scope, &hit, 4))? else { return Ok(None) };
        let g = gr(scope, &hit, 2);
        let rd = if get(words, g).is_some() && operand(gr(scope, &hit, 3)) { reads(clean, end, gr(scope, &hit, 1), limit, &skip) } else { None };
        if let Some(rd) = rd.filter(|_| k >= 2) {
            let sub = cs(&format!("{}[{}][{}]", st(g), st(strip(gr(scope, &hit, 3))), st(strip(gr(scope, &hit, 5)))));
            let mut rows = vec![(start, end, vec![])];
            rows.extend(rd.into_iter().map(|(a, b)| (a, b, sub.clone())));
            if !add(g, k, rows) { return Ok(None); }
        }
    }
    let r2 = re(&format!(r"({IDENT})\s*=\s*&\s*({IDENT})\s*;\s*\1\s*\+=\s*({IDENT})\s*;\s*\1\s*\+=\s*({STOP}+?)\s*;"));
    for hit in r2.find_all(scope) {
        let (start, end) = (first + hit[0].unwrap(), first + hit[1].unwrap());
        let (g, t) = (gr(scope, &hit, 2), gr(scope, &hit, 3));
        let Some(prod) = get(&products, t) else { continue };
        if get(words, g).is_none() {
            continue;
        }
        let (row, k, span) = prod;
        let rd = reads(clean, end, gr(scope, &hit, 1), limit, &skip);
        if let Some(rd) = rd {
            if span.1 <= start && !assigned_between(clean, row, span.1, end) {
                let sub = cs(&format!("{}[{}][{}]", st(g), st(row), st(strip(gr(scope, &hit, 4)))));
                let mut rows = vec![(start, end, vec![])];
                rows.extend(rd.into_iter().map(|(a, b)| (a, b, sub.clone())));
                if !add(g, *k, rows) { return Ok(None); }
            }
        }
    }
    let r3 = re(&format!(
        r"\*\s*\(\s*(?:s32|u32|int)\s*\*\s*\)\s*\(\s*({STOP}+?)\s*\*\s*4\s*\+\s*\(\s*({IDENT})\s*\*\s*4\s*\+\s*({IDENT})\s*\)\s*\)"
    ));
    for hit in r3.find_all(scope) {
        let (start, end) = (first + hit[0].unwrap(), first + hit[1].unwrap());
        let (b, t, base) = (gr(scope, &hit, 1), gr(scope, &hit, 2), gr(scope, &hit, 3));
        let Some(prod) = get(&products, t) else { continue };
        if !operand(b) {
            continue;
        }
        let (row, k, span) = prod;
        let sets: Vec<_> = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*({IDENT})\s*;", esc(base))).find_all(scope);
        if sets.len() != 1 || get(arrays, gr(scope, &sets[0], 1)).is_none() || assigned_between(clean, row, span.1, end) {
            continue;
        }
        let table = gr(scope, &sets[0], 1).to_vec();
        let sub = cs(&format!("{}[{}][{}]", st(&table), st(row), st(strip(b))));
        if !add(&table, *k, vec![(start, end, sub), (first + sets[0][0].unwrap(), first + sets[0][1].unwrap(), vec![])]) {
            return Ok(None);
        }
    }
    Ok(Some((strides, edits)))
}

fn apply(source: &[char], strides: &[(Text, i128)], edits: &[EditRow], words: &Spans, arrays: &Spans, chosen: &[Text]) -> Option<Text> {
    let mut pairs: Vec<Edit> = vec![];
    for (table, a, b, text) in edits {
        if chosen.contains(table) && !pairs.contains(&(*a, *b, text.clone())) {
            pairs.push((*a, *b, text.clone()));
        }
    }
    pairs.sort();
    if pairs.is_empty() || pairs.windows(2).any(|w| w[1].0 < w[0].1) {
        return None;
    }
    for table in chosen {
        let (start, end) = *get(words, table).or_else(|| get(arrays, table)).unwrap();
        let k = get(strides, table).unwrap();
        pairs.push((start, end, cs(&format!("extern s32 {}[][{k}];", st(table)))));
    }
    pairs.sort();
    let text = edit(source, &pairs);
    let b = blank(&text);
    for table in chosen {
        if re(&format!(r"\b{}\b(?!\s*\[)", esc(table))).search(&b, 0).is_some() {
            return None;
        }
    }
    Some(text)
}

/// `variants(source, name)`; `None`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm__|setjmp|longjmp)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let (words, arrays) = externs(&part.clean);
    let found = if words.is_empty() {
        None
    } else {
        match scan(&part, &words, &arrays) {
            Ok(f) => f,
            Err(()) => return None, // product_defs or a huge number: the Python raises or differs
        }
    };
    let Some((strides, edits)) = found.filter(|f| !f.0.is_empty()) else { return Some(vec![]) };
    let mut out = vec![];
    let all: Vec<Text> = strides.iter().map(|(t, _)| t.clone()).collect();
    let whole = apply(source, &strides, &edits, &words, &arrays, &all).filter(|t| !t.is_empty());
    if let Some(w) = &whole {
        out.push((cs(FAMILY), w.clone()));
    }
    if strides.len() > 1 {
        let mut sorted = all.clone();
        sorted.sort();
        for table in sorted {
            let single = apply(source, &strides, &edits, &words, &arrays, &[table]);
            if let Some(s) = single.filter(|s| !s.is_empty() && Some(s) != whole.as_ref()) {
                out.push((cs(FAMILY), s));
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "row_major_table.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
#[allow(dead_code)]
fn _unused() { let _ = finditer; }
