//! cursor_field_postincrement.py: a stream cursor kept in a field, read through a saved old value, written back as `*field++`.
use super::arm_block_support::{brace_pairs, statements as block_statements};
use super::csource::{blank, strip, sub};
use super::integer_repair_support::{address_taken, edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, re, Edit};
use super::scaffold_strip;
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::sync::OnceLock;

type Text = Vec<char>;
type Hit = Vec<Option<usize>>;
const FAMILY: &str = "cursor_field_postincrement";
const COMBINED: &str = "cursor_field_postincrement_strip";
const LIMIT: usize = 6;
const BYTE_POINTEE: [&str; 5] = ["u8", "s8", "char", "unsigned char", "signed char"];

/// A Python exception (`int(text, 0)` refusing a literal, a missing view): the whole call is `ni`.
type R<T> = Result<T, ()>;

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn cat(parts: &[&[char]]) -> Text {
    let mut out = vec![];
    for p in parts {
        out.extend_from_slice(p);
    }
    out
}

fn re_assign() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(r"(?:([^=;]+?)\s*(?<![-+*/%&|^<>!=])=(?!=)\s*([^;]+))\Z")], DOTALL))
}

fn re_field() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\(?\s*\*\s*\(\s*[\w\s]+\*+\s*\)\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*({IDENT})\s*\+\s*({NUMBER})\s*\)\s*\)?\Z"
        ))
    })
}

fn re_macro() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"M2C_FIELD\s*\(\s*({IDENT})\s*,[^,()]*,\s*({NUMBER})\s*\)\Z")))
}

fn re_member() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"({IDENT})\s*->\s*({IDENT})\Z")))
}

fn squash(text: &[char]) -> Text {
    text.iter().filter(|&&c| !py_isspace(c)).cloned().collect()
}

fn contains_sub(hay: &[char], needle: &[char]) -> bool {
    needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle)
}

/// `_unwrapped`: the expression without parentheses around the whole of it.
fn unwrapped(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && close(&text, 0, '(', ')') == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

#[derive(Clone, PartialEq, Debug)]
enum Spot {
    Member(Text),
    Offset(u128),
}

fn g(t: &[char], m: &Hit, k: usize) -> Text {
    t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec()
}

/// `int(text.rstrip('uUlL'), 0)` for a `NUMBER`; `Err` where Python raises.
fn number(text: &[char]) -> R<u128> {
    let mut end = text.len();
    while end > 0 && matches!(text[end - 1], 'u' | 'U' | 'l' | 'L') {
        end -= 1;
    }
    let t = &text[..end];
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        let mut v: u128 = 0;
        for c in &t[2..] {
            v = v.checked_mul(16).and_then(|x| x.checked_add(c.to_digit(16)? as u128)).ok_or(())?;
        }
        return Ok(v);
    }
    if t.len() > 1 && t[0] == '0' {
        return if t.iter().all(|&c| c == '0') { Ok(0) } else { Err(()) };
    }
    txt(t).parse::<u128>().map_err(|_| ())
}

/// `_place`: (base, offset or member) of a field of a record named through one pointer.
fn place(text: &[char]) -> R<Option<(Text, Spot)>> {
    let un = unwrapped(text);
    if let Some(m) = re_member().match_at(&un, 0) {
        return Ok(Some((g(&un, &m, 1), Spot::Member(g(&un, &m, 2)))));
    }
    if let Some(m) = re_field().match_at(strip(text), 0) {
        let t = strip(text);
        return Ok(Some((g(t, &m, 1), Spot::Offset(number(&g(t, &m, 2))?))));
    }
    if let Some(m) = re_macro().match_at(&un, 0) {
        return Ok(Some((g(&un, &m, 1), Spot::Offset(number(&g(&un, &m, 2))?))));
    }
    Ok(None)
}

struct Stmt {
    block: usize,
    start: usize,
    stop: usize,
}

/// `_statements`: every simple statement in source order.
fn statements(clean: &[char], opening: usize, end: usize) -> R<Vec<Stmt>> {
    let mut found: Vec<Stmt> = vec![];
    let pairs = brace_pairs(clean, opening as isize, end as isize).ok_or(())?.unwrap_or_default();
    for (block, closing) in pairs {
        for (start, stop) in block_statements(clean, block as isize + 1, closing as isize).ok_or(())? {
            if clean[stop - 1] == ';' && !clean[start..stop].contains(&'{') {
                found.push(Stmt { block, start, stop });
            }
        }
    }
    found.sort_by_key(|s| s.start);
    Ok(found)
}

fn assignment(text: &[char]) -> Option<(Text, Text)> {
    let mut end = text.len();
    while end > 0 && text[end - 1] == ';' {
        end -= 1;
    }
    let t = strip(&text[..end]);
    let m = re_assign().match_at(t, 0)?;
    // fullmatch: the match must start at 0 (match_at) and end at the end (`\Z`)
    Some((strip(&g(t, &m, 1)).to_vec(), strip(&g(t, &m, 2)).to_vec()))
}

fn casts_dropped(text: &[char]) -> Text {
    static R: OnceLock<Regex> = OnceLock::new();
    let r = R.get_or_init(|| re(r"\(\s*(?:[us](?:8|16|32|64)|f32|f64|int|char|short|long|float|double|void)\s*\**\s*\)"));
    sub(r, text, &[' '])
}

/// `_harmless`: a statement the cursor's step may move past.
fn harmless(text: &[char], old: &[char], field: &[char], cursor: &Option<(Text, Spot)>, locals: &[Text]) -> R<bool> {
    let Some((lhs, rhs)) = assignment(text) else { return Ok(false) };
    let old_re = re(&format!(r"\b{}\b", txt(&escape(old))));
    if old_re.search(text, 0).is_some() || contains_sub(&squash(text), &squash(field)) {
        return Ok(false);
    }
    let call = re(&format!(r"(?<!M2C_FIELD)\b(?!sizeof\b){IDENT}\s*\((?!\s*\*)"));
    let flat: Text = text.to_vec();
    if call.search(&casts_dropped(&rhs), 0).is_some() || contains_sub(&flat, &['+', '+']) || contains_sub(&flat, &['-', '-']) {
        return Ok(false);
    }
    if locals.contains(&lhs) {
        return Ok(!matches!(cursor, Some((b, _)) if *b == lhs));
    }
    let spot = place(&lhs)?;
    Ok(match (cursor, spot) {
        (Some((cb, cs_)), Some((pb, ps))) => {
            pb == *cb && std::mem::discriminant(&ps) == std::mem::discriminant(cs_) && ps != *cs_
        }
        _ => false,
    })
}

fn pointer_locals(clean: &[char], opening: usize, end: usize) -> Vec<(Text, Text)> {
    let r = re(&format!(
        r"(?<=[;{{}}])\s*((?:unsigned\s+|signed\s+)?{IDENT})\s*\*\s*({IDENT})\s*;"
    ));
    let region = &clean[opening..end];
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&r, region, 0, region.len()) {
        let ty = g(region, &m, 1);
        let ty = txt_squash_space(&ty);
        let name = g(region, &m, 2);
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = ty,
            None => out.push((name, ty)),
        }
    }
    out
}

/// `re.sub(r'\s+', ' ', text)`.
fn txt_squash_space(t: &[char]) -> Text {
    let mut out = vec![];
    let mut in_space = false;
    for &c in t {
        if py_isspace(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

fn scalar_locals(clean: &[char], opening: usize, end: usize) -> Vec<Text> {
    let r = re(&format!(r"(?<=[;{{}}])\s*(?:(?:unsigned|signed)\s+)?{IDENT}[\s*]+({IDENT})\s*;"));
    let region = &clean[opening..end];
    finditer(&r, region, 0, region.len()).iter().map(|m| g(region, m, 1)).collect()
}

/// `_typed_field`: the cursor spelled so that `++` steps one element of the old value's type.
fn typed_field(field: &[char], pointee: &[char]) -> Option<Text> {
    let r = re(&format!(r"(M2C_FIELD\s*\(\s*{IDENT}\s*,\s*|\(?\s*\*\s*\(\s*)([\w\s]+?)\s*(\*+)"));
    let m = r.match_at(field, 0)?;
    let (ty, stars) = (g(field, &m, 2), g(field, &m, 3));
    let p = txt(pointee);
    if stars != ['*', '*'] || (ty != pointee && !BYTE_POINTEE.contains(&p.as_str())) {
        return None;
    }
    Some(cat(&[&field[..m[4].unwrap()], pointee, &[' '], &field[m[7].unwrap() - 2..]]))
}

struct Site {
    drop: Vec<(usize, usize)>,
    use_: Edit1,
    old: Text,
    carrier: Option<Text>,
}
type Edit1 = Edit;

fn sites(source: &[char], part: &super::integer_repair_support::View) -> R<Vec<Site>> {
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let pointers = pointer_locals(clean, opening, end);
    let locals = scalar_locals(clean, opening, end);
    let stmts = statements(clean, opening, end)?;
    let texts: Vec<&[char]> = stmts.iter().map(|s| &source[s.start..s.stop]).collect();
    let parts: Vec<Option<(Text, Text)>> = stmts.iter().map(|s| assignment(&clean[s.start..s.stop])).collect();
    let stepped_re = re(&format!(r"(?:\(\s*[\w\s]+\*+\s*\)\s*)?\(?\s*({IDENT})\s*\+\s*1\s*\)?\Z"));
    let mut out = vec![];
    for step_at in 0..parts.len() {
        let Some((field, value)) = &parts[step_at] else { continue };
        let Some(sm) = stepped_re.match_at(value, 0) else { continue };
        let old = g(value, &sm, 1);
        let Some(pointee) = pointers.iter().find(|(n, _)| *n == old).map(|(_, t)| t.clone()) else { continue };
        let block = stmts[step_at].block;
        let run: Vec<usize> = (0..stmts.len()).filter(|&i| stmts[i].block == block).collect();
        let before: Vec<usize> = run.iter().cloned().filter(|&i| i < step_at).collect();
        let Some(mut load_at) = before.iter().rev().cloned().find(|&i| matches!(&parts[i], Some((l, _)) if *l == old)) else {
            continue;
        };
        let mut dropped = vec![load_at];
        let mut loaded = parts[load_at].as_ref().unwrap().1.clone();
        let mut carrier = None;
        if pointers.iter().any(|(n, _)| *n == loaded) {
            carrier = Some(loaded.clone());
            let pos = before.iter().position(|&i| i == load_at).unwrap();
            if pos == 0 {
                continue;
            }
            let prev = before[pos - 1];
            match &parts[prev] {
                Some((l, _)) if Some(l) == carrier.as_ref() => {}
                _ => continue,
            }
            load_at = prev;
            dropped = vec![load_at, dropped[0]];
            loaded = parts[load_at].as_ref().unwrap().1.clone();
        }
        if squash(&unwrapped(&loaded)) != squash(&unwrapped(field)) {
            continue;
        }
        let old_word = re(&format!(r"\b{}\b", txt(&old)));
        let reads: Vec<usize> = run
            .iter()
            .cloned()
            .filter(|&i| i > step_at && old_word.search(&clean[stmts[i].start..stmts[i].stop], 0).is_some())
            .collect();
        let Some(&read_at) = reads.first() else { continue };
        let read_text = &clean[stmts[read_at].start..stmts[read_at].stop];
        let uses = finditer(
            &re(&format!(r"\*\s*{}\b(?!\s*(?:\[|\(|\.|->|\+\+|--))", txt(&old))),
            read_text,
            0,
            read_text.len(),
        );
        if uses.len() != 1
            || finditer(&old_word, read_text, 0, read_text.len()).len() != 1
            || re(r"&&|\|\||\?").search(read_text, 0).is_some()
            || assignment(read_text).is_none()
            || contains_sub(&squash(read_text), &squash(field))
        {
            continue;
        }
        if re(r"[{}:]").search(&clean[stmts[load_at].start..stmts[read_at].stop], 0).is_some() {
            continue;
        }
        let cursor = place(field)?;
        let mut harmless_all = true;
        for i in load_at..read_at {
            if i == step_at || dropped.contains(&i) {
                continue;
            }
            if !harmless(&clean[stmts[i].start..stmts[i].stop], &old, field, &cursor, &locals)? {
                harmless_all = false;
                break;
            }
        }
        if !harmless_all {
            continue;
        }
        let st = texts[step_at];
        let eq = st.iter().rposition(|&c| c == '=').map(|p| p as isize).unwrap_or(-1);
        let cut = if eq < 0 { st.len() - 1 } else { eq as usize };
        let original = strip(&st[..cut]).to_vec();
        let spelled = match typed_field(&original, &pointee) {
            Some(t) if !t.is_empty() => Some(t),
            _ => {
                if value.starts_with(&old) && !original.is_empty() { Some(original.clone()) } else { None }
            }
        };
        let Some(spelled) = spelled else { continue };
        let mut spot = unwrapped(&spelled);
        let whole = rx(&[&cs(&format!(r"(?:(?:M2C_FIELD\s*\(.*\)|{IDENT}(?:(?:->|\.){IDENT})*))\Z"))], DOTALL);
        if whole.match_at(&spot, 0).is_none() {
            spot = cat(&[&['('], &spot, &[')']]);
        }
        let at = stmts[read_at].start + uses[0][0].unwrap();
        let spans: Vec<(usize, usize)> = dropped.iter().chain([step_at].iter()).map(|&i| (stmts[i].start, stmts[i].stop)).collect();
        out.push(Site {
            drop: spans,
            use_: (at, uses[0][1].unwrap() + stmts[read_at].start, cs(&format!("*{}++", txt(&spot)))),
            old,
            carrier,
        });
    }
    Ok(out)
}

fn drop_line(source: &[char], start: usize, stop: usize) -> Edit1 {
    let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let following = (stop..source.len()).find(|&i| source[i] == '\n');
    if let Some(f) = following {
        if strip(&source[line..start]).is_empty() && strip(&source[stop..f]).is_empty() {
            return (line, f + 1, vec![]);
        }
    }
    (start, stop, vec![])
}

/// `_rewrite`: the source with the chosen sites written out, `None` when an old value or carrier is used elsewhere too.
fn rewrite(source: &[char], name: &[char], chosen: &[&Site]) -> R<Option<Text>> {
    let mut edits: Vec<Edit1> = vec![];
    for site in chosen {
        for &(a, b) in &site.drop {
            edits.push(drop_line(source, a, b));
        }
        edits.push(site.use_.clone());
    }
    let mut keys: Vec<(usize, usize)> = edits.iter().map(|e| (e.0, e.1)).collect();
    keys.sort();
    keys.dedup();
    if keys.len() != edits.len() {
        return Ok(None);
    }
    let mut text = edit(source, &edits);
    let mut dead: Vec<Text> = vec![];
    for site in chosen {
        for n in [Some(&site.old), site.carrier.as_ref()].into_iter().flatten() {
            if !dead.contains(n) {
                dead.push(n.clone());
            }
        }
    }
    for local in dead {
        let part = view(&text, name).ok_or(())?;
        let region = &part.clean[part.opening..part.end];
        let word = re(&format!(r"\b{}\b", txt(&local)));
        if finditer(&word, region, 0, region.len()).len() != 1 || address_taken(part.body(), &local) {
            return Ok(None);
        }
        let declared = re(&format!(r"(?:(?:unsigned|signed)\s+)?{IDENT}\s*\*\s*{}\s*;", txt(&local)));
        let Some(found) = finditer(&declared, &part.clean, part.opening, part.end).into_iter().next() else {
            return Ok(None);
        };
        let e = drop_line(&text, found[0].unwrap(), found[1].unwrap());
        text = edit(&text, &[e]);
    }
    Ok(Some(text))
}

/// `_folded`: the source with every site written out, then one per old value when there are several.
fn folded(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:asm|__asm__|goto|volatile)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let found = sites(source, &part)?;
    if found.is_empty() {
        return Ok(vec![]);
    }
    let mut groups: Vec<(Text, Vec<&Site>)> = vec![];
    for site in &found {
        match groups.iter_mut().find(|(o, _)| *o == site.old) {
            Some(slot) => slot.1.push(site),
            None => groups.push((site.old.clone(), vec![site])),
        }
    }
    let mut choices: Vec<Vec<&Site>> = vec![found.iter().collect()];
    if groups.len() > 1 {
        choices.extend(groups.into_iter().map(|(_, v)| v));
    }
    let mut results: Vec<Text> = vec![];
    for chosen in choices.iter().take(LIMIT) {
        if let Some(text) = rewrite(source, name, chosen)? {
            if !text.is_empty() && !results.contains(&text) {
                results.push(text);
            }
        }
    }
    Ok(results)
}

fn strip_truthy(source: &[char], name: &[char], header: &[char]) -> Option<Option<Text>> {
    Some(scaffold_strip::strip(source, name, header)?.filter(|t| !t.is_empty()))
}

fn run(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let mut results: Vec<(String, Text)> = folded(source, name).ok()?.into_iter().map(|t| (FAMILY.to_string(), t)).collect();
    let stripped = strip_truthy(source, name, header)?;
    let mut bases: Vec<Text> = stripped.iter().cloned().collect();
    if let Some((_, t)) = results.first() {
        bases.push(t.clone());
    }
    for base in bases {
        let list: Vec<Text> = if stripped.as_ref() == Some(&base) {
            folded(&base, name).ok()?.into_iter().take(1).collect()
        } else {
            vec![base.clone()]
        };
        for text in list {
            let combined = strip_truthy(&text, name, header)?.unwrap_or_else(|| text.clone());
            if combined != source && results.iter().all(|(_, o)| combined != *o) {
                results.push((COMBINED.to_string(), combined));
            }
        }
    }
    Some(results)
}

/// `variants(source, name, header='')`; `None` is `ni` (Python raises).
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let _ = blank;
    run(source, name, header)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_field_postincrement.variants" => {
            let ffi = a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"));
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            let header = a.get(2).map(|x| text(x)).unwrap_or_default();
            let v = variants(&text(a[0]), &text(a[1]), &header)?;
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
