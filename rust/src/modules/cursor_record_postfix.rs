//! cursor_record_postfix.py: a display-list cursor `p = G; G += K;` written as the postfix step of a global pointer to a
//! K-byte word record. Public Python-named function: `variants(source, name, header='')`. `None` ("keep the Python")
//! where Python's `int(literal, 0)` raises (a literal such as `08`) or the literal does not fit an `i128`.
use super::cs;
use super::csource::blank;
use super::escape;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, span};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Edit = (usize, usize, Text);

const FAMILY: &str = "cursor_record_postfix";
const VIEW_FAMILY: &str = "cursor_record_view";
const MAX_GLOBALS: usize = 3;
const MAX_CHILDREN: usize = 8;
const MIN_BYTES: i128 = 4;
const MAX_BYTES: i128 = 32;
const MAX_GAP: usize = 4;

const INT32: &str = r"(?:s32|u32|int|unsigned(?:\s+int)?|signed(?:\s+int)?|long|unsigned\s+long)";
const BYTE_PTR: &str = r"(?:void|[su]8|char|(?:unsigned|signed)\s+char)";

fn word() -> String {
    format!(r"(?:{INT32}|f32|float)")
}
fn local_pat() -> String {
    format!(r"(?:{BYTE_PTR}\s*\*|{INT32}|{IDENT}\s*\*)")
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn t_of(s: &str) -> Text {
    s.chars().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn count(pattern: &str, text: &[char]) -> usize {
    re(pattern).find_all(text).len()
}
fn fullmatch(pattern: &str, text: &[char]) -> bool {
    re(&format!(r"(?:{pattern})\Z")).match_at(text, 0).is_some()
}

/// `int(re.sub(r'[uUlL]+$', '', text), 0)`; `None` where Python raises or the value is huge.
fn int0(text: &[char]) -> Option<i128> {
    let mut end = text.len();
    while end > 0 && "uUlL".contains(text[end - 1]) {
        end -= 1;
    }
    let t = &text[..end];
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return i128::from_str_radix(&st(&t[2..]), 16).ok();
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|c| *c != '0') {
        return None;
    }
    st(t).parse().ok()
}

struct Pair {
    start: usize,
    head: (usize, usize),
    tail: (usize, usize),
    gap: Text,
    p: Text,
    g: Text,
    k: Text,
    head_tail: Text,
    tail_text: Text,
}

fn pair_regex() -> crate::pyre::Regex {
    // groups: 1 head, 2 p, 3 g, 4 gap, 5 tail, 6 k1, 7 k2
    re(&format!(
        r"(({IDENT})\s*=\s*({IDENT})\s*;)((?:[^;{{}}]*;){{0,{MAX_GAP}}}?)(\s*\3\s*(?:\+=\s*({NUMBER})|=\s*(?:\([^()]*\)\s*)?\(?\s*(?:\3|\2)\s*\+\s*({NUMBER})\s*\)?)\s*;)"
    ))
}

fn pair_of(clean: &[char], m: &[Option<usize>]) -> Pair {
    let k = if m[12].is_some() { group(clean, m, 6) } else { group(clean, m, 7) };
    let mut ht = group(clean, m, 1).to_vec();
    ht.extend_from_slice(group(clean, m, 5));
    Pair {
        start: m[0].unwrap(),
        head: span(m, 1),
        tail: span(m, 5),
        gap: group(clean, m, 4).to_vec(),
        p: group(clean, m, 2).to_vec(),
        g: group(clean, m, 3).to_vec(),
        k: k.to_vec(),
        head_tail: ht,
        tail_text: group(clean, m, 5).to_vec(),
    }
}

/// `_word_type(text)`.
fn word_type(text: &[char]) -> Option<&'static str> {
    let stripped = super::csource::strip(text);
    let t = st(&super::csource::sub(&re(r"\s+"), stripped, &[' ']));
    if t == "f32" || t == "float" {
        return Some("f32");
    }
    if t.starts_with("unsigned") || t == "u32" {
        return Some("u32");
    }
    if fullmatch(INT32, &t_of(&t)) { Some("s32") } else { None }
}

/// `_accesses(clean, lo, hi, local)`: `(start, end, byte offset, type)`, none inside another.
fn accesses(clean: &[char], lo: usize, hi: usize, local: &[char]) -> Option<Vec<(usize, usize, i128, Text)>> {
    let p = esc(local);
    let w = word();
    let field = re(&format!(r"M2C_FIELD\(\s*{p}\s*,\s*({w})\s*\*\s*,\s*({NUMBER})\s*\)"));
    let cast = re(&format!(r"\*\(\s*({w})\s*\*\)\s*\(\s*(?:\(\s*(?:u8|s8|char)\s*\*\)\s*)?{p}(?:\s*\+\s*({NUMBER}))?\s*\)"));
    let address = format!(r"\(\(\(\s*(?:char|u8|s8)\s*\*\)\s*{p}\s*\)\s*\+\s*({NUMBER})\s*\)");
    let printed = re(&format!(r"\*\(\(\s*({w})\s*\*\)\s*{address}\)"));
    let member = re(&format!(r"\(\(\s*Field_({w})\s*\*\)\s*{address}\)\s*->\s*v\b"));
    let index = re(&format!(r"\(\(\s*({w})\s*\*\)\s*{p}\s*\)\s*\[\s*({NUMBER})\s*\]"));
    let mut found: Vec<(usize, usize, i128, Text)> = vec![];
    for (pattern, scale) in [(&field, 1i128), (&cast, 1), (&index, 4), (&printed, 1), (&member, 1)] {
        for hit in finditer(pattern, clean, lo, hi) {
            let base = if hit[4].is_some() { int0(group(clean, &hit, 2))? } else { 0 };
            let offset = base * scale;
            found.push((hit[0].unwrap(), hit[1].unwrap(), offset, group(clean, &hit, 1).to_vec()));
        }
    }
    found.sort();
    let mut out = vec![];
    for (i, site) in found.iter().enumerate() {
        if i == 0 || site.0 >= found[i - 1].1 {
            out.push(site.clone());
        }
    }
    Some(out)
}

fn is_store(clean: &[char], end: usize) -> bool {
    re(r"\s*\)?\s*=(?!=)").match_at(slice(clean, end, end + 8), 0).is_some()
}

type Plan = (i128, Vec<String>, Vec<Edit>);

/// `_plan(source, part, g, kind, hit, pairs)`: `Ok(None)` when the function does not fit the shape, `Err` where Python raises.
fn plan(part: &View, g: &[char], pairs: &[Pair]) -> Result<Option<Plan>, ()> {
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let mut steps: BTreeSet<i128> = BTreeSet::new();
    for pair in pairs {
        steps.insert(int0(&pair.k).ok_or(())?);
    }
    if steps.len() != 1 {
        return Ok(None);
    }
    let step = *steps.iter().next().unwrap();
    if step % 4 != 0 || !(MIN_BYTES <= step && step <= MAX_BYTES) {
        return Ok(None);
    }
    let ge = esc(g);
    if !pairs.iter().all(|pair| count(&format!(r"\b{ge}\b"), &pair.gap) == 0 && plain_calls(&pair.gap)) {
        return Ok(None);
    }
    let covered: usize = pairs.iter().map(|pair| count(&format!(r"\b{ge}\b"), &pair.head_tail)).sum();
    if count(&format!(r"\b{ge}\b"), slice(clean, lo, hi)) != covered {
        return Ok(None);
    }
    let mut words: BTreeMap<i128, BTreeSet<&'static str>> = BTreeMap::new();
    let mut loads: BTreeSet<i128> = BTreeSet::new();
    let mut edits: Vec<Edit> = vec![];
    let locals: BTreeSet<&Text> = pairs.iter().map(|p| &p.p).collect();
    for local in locals {
        if local == g {
            return Ok(None);
        }
        let mine: Vec<&Pair> = pairs.iter().filter(|p| &p.p == local).collect();
        let le = esc(local);
        let region = slice(clean, lo, hi);
        let declared = re(&format!(r"(?:^|(?<=[;{{}}]))\s*({})\s*\b{le}\s*;", local_pat())).find_all(region);
        if declared.len() != 1 {
            return Ok(None);
        }
        let sites = accesses(clean, lo, hi, local).ok_or(())?;
        let total = count(&format!(r"(?<![\w.]){le}\b(?!\s*->)"), region);
        let inside: usize = sites.iter().map(|s| count(&format!(r"(?<![\w.]){le}\b"), slice(clean, s.0, s.1))).sum();
        let pairs_used: usize = mine.iter().map(|p| count(&format!(r"(?<![\w.]){le}\b"), &p.head_tail)).sum();
        let mut rest: Text = clean.to_vec();
        for s in &sites {
            for c in rest.iter_mut().take(s.1).skip(s.0) {
                *c = ' ';
            }
        }
        let arguments = count(&format!(r"(?:(?<!M2C_FIELD)\(|,)\s*{le}\s*(?=[,)])"), slice(&rest, lo, hi));
        let used = 1 + pairs_used + inside + arguments;
        if sites.is_empty() || total != used || mine.iter().any(|p| p.start < part.opening) {
            return Ok(None);
        }
        for (a, b, offset, kind_) in &sites {
            let Some(wt) = word_type(kind_) else { return Ok(None) };
            if offset % 4 != 0 || *offset >= step {
                return Ok(None);
            }
            let index = offset / 4;
            if !is_store(clean, *b) {
                loads.insert(index);
            }
            words.entry(index).or_default().insert(wt);
            edits.push((*a, *b, t_of(&format!("{}->w{index}", st(local)))));
        }
        let decl = &declared[0];
        edits.push((lo + decl[2].unwrap(), lo + decl[3].unwrap(), t_of("@RECORD@ *")));
    }
    let mut typed = vec![];
    for index in 0..(step / 4) {
        let mut seen: BTreeSet<&'static str> = words.get(&index).cloned().unwrap_or_else(|| ["u32"].into_iter().collect());
        if seen.len() > 1 {
            if loads.contains(&index) || !seen.iter().all(|w| *w == "s32" || *w == "u32") {
                return Ok(None);
            }
            seen = ["u32"].into_iter().collect();
        }
        typed.push(format!("{} w{index};", seen.iter().next().unwrap()));
    }
    Ok(Some((step, typed, edits)))
}

/// `_plain_gap(gap, g, local)`: second half (every call is `M2C_FIELD`).
fn plain_calls(gap: &[char]) -> bool {
    re(&format!(r"({IDENT})\s*\(")).find_all(gap).iter().all(|m| gap[m[2].unwrap()..m[3].unwrap()] == t_of("M2C_FIELD")[..])
}

/// `variants(source, name, header='')`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut outside = blank(slice(source, 0, part.opening));
    outside.push(' ');
    outside.extend(blank(slice_from(source, part.end)));
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end - 1);
    let pair_re = pair_regex();
    let seen: BTreeSet<Text> = pair_re.find_all(body).iter().map(|m| group(body, m, 3).to_vec()).collect();
    let global_re = re_m(&format!(
        r"^([ \t]*)extern[ \t]+({BYTE_PTR}[ \t]*\*|{INT32}|{IDENT}[ \t]*\*)[ \t]*({IDENT})[ \t]*;"
    ));
    struct Found {
        g: Text,
        hit: (usize, usize, Text),
        pairs: Vec<Pair>,
        plan: Plan,
    }
    let mut found: Vec<Found> = vec![];
    let blanked = blank(source);
    for hit in global_re.find_all(&blanked) {
        let g = group(&blanked, &hit, 3).to_vec();
        if found.len() >= MAX_GLOBALS {
            break;
        }
        let ge = esc(&g);
        if hit[0].unwrap() >= part.opening || !seen.contains(&g) || g == name || re(&format!(r"\b{ge}\b")).search(header, 0).is_some() {
            continue;
        }
        let declarations = count(&format!(r"\b{ge}\b"), &outside);
        if declarations != count(&format!(r"\bextern\b[^;{{}}]*\b{ge}\b[ \t]*;"), &outside) {
            continue;
        }
        let tail_re = re(r"(?:^|[;{}])\s*$");
        let pairs: Vec<Pair> = finditer(&pair_re, clean, part.opening + 1, part.end - 1)
            .iter()
            .filter(|m| group(clean, m, 3) == g && tail_re.search(slice(clean, 0, m[0].unwrap()), 0).is_some())
            .map(|m| pair_of(clean, m))
            .collect();
        if pairs.is_empty() {
            continue;
        }
        match plan(&part, &g, &pairs) {
            Err(()) => return None,
            Ok(Some(plan)) => {
                found.push(Found { g, hit: (hit[0].unwrap(), hit[1].unwrap(), group(&blanked, &hit, 1).to_vec()), pairs, plan })
            }
            Ok(None) => {}
        }
    }
    if found.is_empty() {
        return Some(vec![]);
    }
    let render = |entry: &Found, postfix: bool| -> Vec<Edit> {
        let (step, typed, edits) = &entry.plan;
        let mut taken: BTreeSet<Text> = re(IDENT).find_all(source).iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        taken.extend(re(IDENT).find_all(header).iter().map(|m| header[m[0].unwrap()..m[1].unwrap()].to_vec()));
        let mut record = format!("CursorRec{step}");
        while taken.contains(&t_of(&record)) {
            record.push('_');
        }
        let indent = st(&entry.hit.2);
        let g = st(&entry.g);
        let declaration = format!("{indent}typedef struct {{ {} }} {record};\n{indent}extern {record} *{g};", typed.join(" "));
        let mut out: Vec<Edit> = vec![(entry.hit.0, entry.hit.1, t_of(&declaration))];
        for (a, b, text) in edits {
            out.push((*a, *b, t_of(&st(text).replace("@RECORD@", &record))));
        }
        for pair in &entry.pairs {
            let local = st(&pair.p);
            if postfix {
                out.push((pair.head.0, pair.head.1, t_of(&format!("{local} = {g}++;"))));
                out.push((pair.tail.0, pair.tail.1, vec![]));
            } else {
                let lead = pair.tail_text.iter().take_while(|c| crate::scan::py_isspace(**c)).count();
                let mut r = pair.tail_text[..lead].to_vec();
                r.extend(t_of(&format!("{g} += 1;")));
                out.push((pair.tail.0, pair.tail.1, r));
            }
        }
        out
    };
    let mut children: Vec<(String, Text)> = vec![];
    for entry in &found {
        children.push((FAMILY.to_string(), edit(source, &render(entry, true))));
        children.push((VIEW_FAMILY.to_string(), edit(source, &render(entry, false))));
    }
    if found.len() > 1 {
        let all: Vec<Edit> = found.iter().flat_map(|e| render(e, true)).collect();
        children.push((FAMILY.to_string(), edit(source, &all)));
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for c in children {
        if !uniq.contains(&c) {
            uniq.push(c);
        }
    }
    uniq.truncate(MAX_CHILDREN);
    Some(uniq)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_record_postfix.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
