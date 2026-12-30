//! byte_flag_chain.py: a byte of flag bits updated step by step (guarded `|=` into a compound update, a cast-read local
//! narrowed to `u16`, a dead scratch web split). Complete; `ni` where the Python raises (`int(text, 0)` of a decimal with
//! a leading zero).
use super::integer_repair_support::{decl_regex, edit, view, View, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, Edit};
use super::wave3_m_util::{fullmatch, int0, strip};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;

const FAMILY_OR: &str = "guarded_or_compound";
const FAMILY_NARROW: &str = "cast_read_narrow";
const FAMILY_WEB: &str = "dead_scratch_web_split";
const FAMILY_ALL: &str = "byte_flag_chain";
const CASTS: &str = r"\(\s*(?:unsigned\s+long\s+long|unsigned\s+long|unsigned\s+int|unsigned|long\s+long|long|int|u64|s64|u32|s32)\s*\)";
const CHUNK: &str = r"\s*(?:(?:if\s*\([^;{}]*\)|else)\s*)*[^;{}]*;";
const KEYWORDS: [&str; 10] = ["if", "else", "return", "goto", "while", "for", "do", "switch", "case", "sizeof"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn sub_all(pattern: &str, t: &[char], repl: &[char]) -> Text {
    super::csource::sub(&re(pattern), t, repl)
}

fn norm(text: &[char]) -> Text {
    let uncast = sub_all(CASTS, text, &[]);
    sub_all(r"\s+", &uncast, &[])
}

/// `_idents(text)`.
fn idents(text: &[char]) -> BTreeSet<Text> {
    re(&format!(r"(?<![\w.>]){IDENT}"))
        .find_all(text)
        .iter()
        .map(|m| group(text, m, 0).to_vec())
        .filter(|w| !KEYWORDS.contains(&st(w).as_str()))
        .collect()
}

/// `_mentions(clean, name, start, end)`: spans relative to `start`.
fn mentions(clean: &[char], name: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(slice(clean, start, end)).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

/// `pattern.match(clean, at, end)`.
fn match_range(pattern: &crate::pyre::Regex, clean: &[char], at: usize, end: usize) -> Option<Caps> {
    if at > end.min(clean.len()) {
        return None;
    }
    pattern.match_at(&clean[..end.min(clean.len())], at)
}

/// `_plain_assignment(clean, name, at, end)`.
fn plain_assignment(clean: &[char], name: &[char], at: usize, end: usize) -> Option<usize> {
    let m = match_range(&re(&format!(r"{}\s*=(?!=)\s*([^;{{}}]*);", esc(name))), clean, at, end)?;
    if re(&format!(r"(?<![\w.>]){}\b", esc(name))).search(group(clean, &m, 1), 0).is_some() {
        return None;
    }
    match rstrip(&clean[..at]).last() {
        Some(';') | Some('{') | Some('}') => m[1],
        _ => None,
    }
}

fn or_compound(source: &[char], part: &View) -> Vec<Edit> {
    let clean = &part.clean;
    let body_end = part.end;
    let mut edits: Vec<Edit> = vec![];
    let head = re(&format!(
        r"(?<![\w.>])({IDENT})\s*=(?!=)\s*([^;{{}}=]+?);\s*if\s*\(([^;{{}}]+?)\)\s*(?:{{\s*)?\1\s*\|=\s*({NUMBER})\s*;\s*(?:}}\s*)?"
    ));
    let mut position = part.opening;
    let nonlv = re(r"[\[.>*]");
    let ident_full = format!(r"(?:{IDENT})\Z");
    loop {
        let found = if position > body_end.min(clean.len()) { None } else { head.search_from(&clean[..body_end.min(clean.len())], position, false) };
        let Some(found) = found else { break };
        let (fs, fe) = (found[0].unwrap(), found[1].unwrap());
        position = fe;
        let v = group(clean, &found, 1).to_vec();
        let lv = strip(group(clean, &found, 2)).to_vec();
        if nonlv.search(&lv, 0).is_none() || sub_all(CASTS, &lv, &[]).contains(&'(') || idents(&lv).contains(&v) {
            continue;
        }
        let mut banned = idents(&lv);
        banned.insert(v.clone());
        let (mut at, mut chunks) = (fe, 0);
        let store = re(&format!(r"\s*([^;{{}}=]+?)\s*=\s*{}\s*;", esc(&v)));
        let chunk_re = re(CHUNK);
        let bad = re(r"[\[*]|->|\.\s*\w|\bgoto\b|\breturn\b|\w:");
        let call = re(&format!(r"(?<![\w.>])(?!if\b)({IDENT})\s*\("));
        let mut done: Option<Caps> = None;
        let mut broke = false;
        while chunks < 6 {
            done = match_range(&store, clean, at, body_end);
            if let Some(d) = &done {
                if norm(group(clean, d, 1)) == norm(&lv) {
                    broke = true;
                    break;
                }
            }
            let chunk = match_range(&chunk_re, clean, at, body_end);
            let ok = match &chunk {
                None => false,
                Some(c) => {
                    let text = slice(clean, c[0].unwrap(), c[1].unwrap());
                    !(!idents(text).is_disjoint(&banned) || bad.search(text, 0).is_some() || call.search(text, 0).is_some())
                }
            };
            if !ok {
                done = None;
                broke = true;
                break;
            }
            at = chunk.unwrap()[1].unwrap();
            chunks += 1;
        }
        if !broke {
            done = None;
        }
        let Some(done) = done else { continue };
        let (ds, de) = (done[0].unwrap(), done[1].unwrap());
        let after = mentions(clean, &v, de, body_end);
        let before: Vec<(usize, usize)> = mentions(clean, &v, part.opening, fs)
            .into_iter()
            .filter(|m| re(&format!(r"\b(?:{INTEGER})\s+$")).search(&clean[..part.opening + m.0], 0).is_none())
            .collect();
        let mut all_plain = true;
        for (first, base, limit) in [(after.first(), de, body_end), (before.first(), part.opening, fs)] {
            if let Some(f) = first {
                if plain_assignment(clean, &v, base + f.0, limit).is_none() {
                    all_plain = false;
                    break;
                }
            }
        }
        if !all_plain {
            continue;
        }
        let mut condition = strip(group(clean, &found, 3)).to_vec();
        if re(&ident_full).match_at(&condition, 0).is_none() {
            condition = [cs("("), condition, cs(")")].concat();
        }
        let raw = &source[fe.min(source.len())..ds.min(source.len())];
        let (mut a, mut b) = (0, raw.len());
        while a < b && raw[a] == '\n' {
            a += 1;
        }
        while b > a && raw[b - 1] == '\n' {
            b -= 1;
        }
        let middle0 = &raw[a..b];
        let line_start = source[..fs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let tail = &source[line_start..];
        let indent: Text = tail.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let middle: Text = if !strip(middle0).is_empty() { [indent, lstrip(middle0).to_vec()].concat() } else { vec![] };
        let mut text = cs(&format!("{} |= {} ? {} : 0;", st(&lv), st(&condition), st(group(clean, &found, 4))));
        if !middle.is_empty() {
            text.push('\n');
            text.extend(middle);
        }
        edits.push((fs, de, text));
        position = de;
    }
    edits
}

fn member_types(text: &[char]) -> BTreeMap<Text, BTreeSet<String>> {
    let mut types: BTreeMap<Text, BTreeSet<String>> = BTreeMap::new();
    let pattern = re(&format!(
        r"\b(unsigned\s+(?:char|short)|signed\s+(?:char|short)|[su](?:8|16|32)|char|short|int)\s+({IDENT})\s*(?:\[[^\]]*\])?\s*;"
    ));
    for m in pattern.find_all(text) {
        let kind = st(&sub_all(r"\s+", group(text, &m, 1), &[' ']));
        types.entry(group(text, &m, 2).to_vec()).or_default().insert(kind);
    }
    types
}

fn narrow(source: &[char], part: &View, header: &[char]) -> R<Vec<Edit>> {
    let context = [header.to_vec(), vec!['\n'], source.to_vec()].concat();
    if re(r"\bu16\b").search(&context, 0).is_none() {
        return Ok(vec![]);
    }
    let members = member_types(&context);
    let small = ["u8", "u16", "unsigned char", "unsigned short"];
    let words = ["int", "s32", "u32", "signed int", "unsigned int", "s16", "long"];
    let clean = &part.clean;
    let mut edits: Vec<Edit> = vec![];
    for decl in finditer(&decl_regex(), clean, part.opening, part.end) {
        let name = group(clean, &decl, 2).to_vec();
        if !words.contains(&st(&sub_all(r"\s+", group(clean, &decl, 1), &[' '])).as_str()) {
            continue;
        }
        let body = slice(clean, part.opening, part.end);
        let n = esc(&name);
        if re(&format!(r"\(\s*u16\s*\)\s*{n}\b")).search(body, 0).is_none() || re(&format!(r"(?&)\s*{n}\b")).search(body, 0).is_some() {
            continue;
        }
        let sets = re(&format!(r"(?<![\w.>]){n}\s*([-+*/|&^]|<<|>>)?=(?!=)\s*([^;{{}}]*);")).find_all(body);
        if sets.is_empty()
            || re(&format!(r"(?<![\w.>])(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)")).search(body, 0).is_some()
        {
            continue;
        }
        let mut fits = true;
        for item in &sets {
            let value = strip(group(body, item, 2)).to_vec();
            let number = fullmatch(&[&cs(NUMBER)], 0, &value).is_some();
            let field = re(&format!(r"(?:\.|->)\s*({IDENT})\s*$")).search(&value, 0);
            let has_op = item[2].is_some();
            let mut ok = false;
            if fits && !has_op {
                ok = if number {
                    let digits: Text = {
                        let mut v = value.clone();
                        while v.last().is_some_and(|c| "uUlL".contains(*c)) {
                            v.pop();
                        }
                        v
                    };
                    int0(&digits)?.is_some_and(|x| x <= 0xFFFF)
                } else {
                    false
                };
                ok = ok
                    || re(r"\(\s*(?:u8|u16)\s*\)[^;]*\Z").match_at(&value, 0).is_some()
                    || field.as_ref().is_some_and(|f| {
                        members.get(group(&value, f, 1)).is_some_and(|set| !set.is_empty() && set.iter().all(|t| small.contains(&t.as_str())))
                    });
            }
            fits = fits && !has_op && ok;
        }
        if fits {
            edits.push((decl[2].unwrap(), decl[3].unwrap(), cs("u16")));
        }
    }
    Ok(edits)
}

fn split_webs(source: &[char], part: &View) -> Vec<Vec<Edit>> {
    let clean = &part.clean;
    let mut declared: Vec<(Text, Caps)> = vec![];
    for m in finditer(&decl_regex(), clean, part.opening, part.end) {
        let n = group(clean, &m, 2).to_vec();
        match declared.iter_mut().find(|(k, _)| *k == n) {
            Some(entry) => entry.1 = m,
            None => declared.push((n, m)),
        }
    }
    let mut found: Vec<(Text, Caps, (usize, usize), Vec<(usize, usize)>)> = vec![];
    let region = slice(clean, part.opening, part.end);
    let chunk_re = re(r"\s*[^;{}]*;");
    for (name, decl) in &declared {
        let name_start = decl[4].unwrap();
        let ms: Vec<(usize, usize)> = mentions(clean, name, part.opening, part.end).into_iter().filter(|m| part.opening + m.0 != name_start).collect();
        if ms.len() < 4 || plain_assignment(clean, name, part.opening + ms[0].0, part.end).is_none() {
            continue;
        }
        let mention_re = re(&format!(r"(?<![\w.>]){}\b", esc(name)));
        for item in re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*([^;{{}}]*);", esc(name))).find_all(region) {
            let first = part.opening + item[0].unwrap();
            if mention_re.search(group(region, &item, 1), 0).is_some() {
                continue;
            }
            match rstrip(&clean[..first]).last() {
                Some(';') | Some('{') | Some('}') => {}
                _ => continue,
            }
            let mut stop = part.opening + item[1].unwrap();
            let mut uses: Vec<(usize, usize)> = vec![];
            loop {
                let Some(chunk) = match_range(&chunk_re, clean, stop, part.end) else { break };
                let text = slice(clean, chunk[0].unwrap(), chunk[1].unwrap());
                // a label is entered from elsewhere, with the value under the old name
                if re(r"(?:^|(?<=[;{}]))\s*(?:case\b[^:;]*|default\s*|[A-Za-z_]\w*\s*):(?!:)").search(text, 0).is_some() {
                    break;
                }
                if mention_re.search(text, 0).is_none() || re(r"\s*(?:if|else|while|for|do)\b").match_at(text, 0).is_some() {
                    break;
                }
                uses.push((stop, chunk[1].unwrap()));
                stop = chunk[1].unwrap();
            }
            if uses.is_empty() || !mentions(clean, name, stop, part.end).is_empty() {
                continue;
            }
            found.push((name.clone(), decl.clone(), (first, part.opening + item[1].unwrap()), uses));
        }
    }
    let mut results = vec![];
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for (name, decl, assignment, uses) in &found {
        let mut fresh = format!("{}_web", st(name));
        let mut number = 1;
        while re(&format!(r"\b{fresh}\b")).search(source, 0).is_some() || taken.contains(&fresh) {
            fresh = format!("{}_web{number}", st(name));
            number += 1;
        }
        taken.insert(fresh.clone());
        let kind = st(group(clean, decl, 1));
        let mut edits: Vec<Edit> = vec![(decl[1].unwrap(), decl[1].unwrap(), cs(&format!("\n  {kind} {fresh};")))];
        let mut spans = vec![*assignment];
        spans.extend(uses.iter().copied());
        for (lo, hi) in spans {
            for m in mentions(clean, name, lo, hi) {
                edits.push((lo + m.0, lo + m.1, cs(&fresh)));
            }
        }
        results.push(edits);
    }
    results
}

/// `variants(source, name, header='')`; `Err` where the Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let mut result: Vec<(String, Text)> = vec![];
    let mut every: Vec<Edit> = vec![];
    let or_edits = or_compound(source, &part);
    let narrow_edits = narrow(source, &part, header)?;
    for (family, edits) in [(FAMILY_OR, or_edits), (FAMILY_NARROW, narrow_edits)] {
        if !edits.is_empty() {
            let text = edit(source, &edits);
            if text[..] != *source {
                result.push((family.to_string(), text));
                every.extend(edits);
            }
        }
    }
    let webs = split_webs(source, &part);
    for edits in webs.iter().take(6) {
        let text = edit(source, edits);
        if text[..] != *source {
            result.push((FAMILY_WEB.to_string(), text));
        }
    }
    if !webs.is_empty() {
        for edits in webs.iter().take(6) {
            every.extend(edits.iter().cloned());
        }
    }
    if result.len() > 1 {
        let ordered: BTreeSet<Edit> = every.into_iter().collect();
        let ordered: Vec<Edit> = ordered.into_iter().collect();
        let text = edit(source, &ordered);
        if text[..] != *source {
            result.push((FAMILY_ALL.to_string(), text));
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_flag_chain.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &header).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
