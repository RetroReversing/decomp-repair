//! record_slot_stores.py: writes to a record array's slot stored through a pointer to the slot, the values still read by index.
use super::c_scan::close;
use super::csource::{blank, find};
use super::wave3_i_util::*;
use super::cs;
use crate::pyre::Regex;

const LIMIT: usize = 8;
const ID: &str = r"[A-Za-z_]\w*";

type Caps = Vec<Option<usize>>;
type Tables = Vec<(Text, Text)>;

fn table_type<'a>(tables: &'a Tables, k: &[char]) -> Option<&'a Text> {
    tables.iter().find(|(n, _)| n == k).map(|(_, t)| t)
}

fn write_rx() -> Regex {
    re(&format!(r"({ID})\s*\[([^\[\];{{}}]+)\]\s*\.\s*({ID})\s*(?:(\+\+|--)|([+\-&|^])?=(?!=)\s*([^;{{}}]+?))\s*;"), 0)
}

/// Group `n` text of a capture set (`None` when it did not take part).
fn gt<'a>(t: &'a [char], c: &Caps, n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) { (Some(a), Some(b)) => Some(&t[a..b]), _ => None }
}

fn runs(clean: &[char], lo: usize, hi: usize, tables: &Tables) -> Vec<Vec<Caps>> {
    let (mut runs, mut current): (Vec<Vec<Caps>>, Vec<Caps>) = (vec![], vec![]);
    let w = write_rx();
    for m in finditer(&w, clean, lo, hi) {
        let before = rstrip(sl(clean, 0, m[0].unwrap()));
        let table = gt(clean, &m, 1).unwrap();
        if table_type(tables, table).is_none() || before.is_empty() || !"{};".contains(*before.last().unwrap()) { continue; }
        let same = !current.is_empty() && {
            let last = current.last().unwrap();
            strip(sl(clean, last[1].unwrap(), m[0].unwrap())).is_empty()
                && (gt(clean, &m, 1), strip(gt(clean, &m, 2).unwrap())) == (gt(clean, last, 1), strip(gt(clean, last, 2).unwrap()))
        };
        if same { current.push(m); continue; }
        if current.len() > 1 { runs.push(std::mem::take(&mut current)); }
        current = vec![m];
    }
    if current.len() > 1 { runs.push(current); }
    runs
}

fn is_constant(m: &Caps, source: &[char]) -> bool {
    m[8].is_none() && m[10].is_none() && {
        let v = sl(source, m[12].unwrap(), m[13].unwrap());
        re(r"(?:\s*-?(0[xX][0-9A-Fa-f]+|\d+)\s*)\Z", 0).match_at(v, 0).is_some()
    }
}

fn through_pointer(source: &[char], clean: &[char], run: &[Caps], kind: &[char], slot: &str) -> Text {
    let first = &run[0];
    let table = gt(clean, first, 1).unwrap();
    let index = strip(sl(source, first[4].unwrap(), first[5].unwrap()));
    let mut out = cat(&[&cs("{ "), kind, &cs(&format!(" *{slot} = &")), table, &cs("["), index, &cs("];")]);
    for m in run {
        let member = gt(clean, m, 3).unwrap();
        let read = cat(&[table, &cs("["), index, &cs("]."), member]);
        let value = if let Some(step) = gt(clean, m, 4) {
            cat(&[&read, &cs(" "), &step[..1], &cs(" 1")])
        } else {
            let v = sl(source, m[12].unwrap(), m[13].unwrap());
            match gt(clean, m, 5) {
                Some(op) => cat(&[&read, &cs(" "), op, &cs(" ("), v, &cs(")")]),
                None => v.to_vec(),
            }
        };
        out.extend(cs(" "));
        out.extend(cat(&[&cs(slot), &cs("->"), member, &cs(" = "), &value, &cs(";")]));
    }
    out.extend(cs(" }"));
    out
}

fn pointer_children(source: &[char], clean: &[char], lo: usize, hi: usize, tables: &Tables) -> Vec<(&'static str, Text)> {
    let runs = runs(clean, lo, hi, tables);
    if runs.is_empty() || find_sub(clean, &cs("__repair_slot")).is_some() { return vec![]; }
    let updates: Vec<&Vec<Caps>> = runs.iter().filter(|r| !r.iter().all(|m| is_constant(m, source))).collect();
    let mut picks: Vec<Vec<&Vec<Caps>>> = vec![];
    if updates.len() > 1 { picks.push(updates.clone()); }
    if runs.len() > updates.len().max(1) { picks.push(runs.iter().collect()); }
    for r in &runs { picks.push(vec![r]); }
    let mut out = vec![];
    for pick in picks.into_iter().take(LIMIT) {
        let mut edited = source.to_vec();
        for run in pick.iter().rev() {
            let kind = table_type(tables, gt(clean, &run[0], 1).unwrap()).unwrap();
            let text = through_pointer(source, clean, run, kind, "__repair_slot");
            edited = cat(&[sl(&edited, 0, run[0][0].unwrap()), &text, from(&edited, run.last().unwrap()[1].unwrap())]);
        }
        out.push(("record_slot_store_pointer", edited));
    }
    out
}

fn held_edits(source: &[char], clean: &[char], lo: usize, hi: usize, tables: &Tables) -> Vec<(usize, usize, Text)> {
    let mut edits = vec![];
    let w = write_rx();
    let else_rx = re(r"\s*else\b", 0);
    let body_rx = re(r"\s*\{\s*", 0);
    for m in finditer(&re(r"\bif\s*\(", 0), clean, lo, hi) {
        let (mut depth, mut i) = (0i64, m[1].unwrap() - 1);
        while i < hi {
            depth += (clean[i] == '(') as i64 - (clean[i] == ')') as i64;
            i += 1;
            if depth == 0 { break; }
        }
        let Some(body) = body_rx.match_at(sl(clean, i, hi), 0) else { continue };
        let opening = find_ch(clean, '{', i, usize::MAX) as usize;
        let tail = close(clean, opening as isize, &cs("{"), &cs("}")).unwrap();
        let write = w.match_at(clean, i + body[1].unwrap());
        let Some(write) = write else { continue };
        if tail < 0 || table_type(tables, gt(clean, &write, 1).unwrap()).is_none() || else_rx.match_at(sl(clean, tail as usize + 1, hi), 0).is_some() { continue; }
        let tail = tail as usize;
        let step = gt(clean, &write, 4);
        let op = gt(clean, &write, 5);
        if !(step.is_some() || op == Some(&['+'][..]) || op == Some(&['-'][..])) { continue; }
        let read = sl(source, write[0].unwrap(), write[7].unwrap());
        let condition = sl(source, m[0].unwrap(), i);
        if count(condition, read) != 1 { continue; }
        let (sign, amount): (Text, Text) = match step {
            Some(s) => (s[..1].to_vec(), cs("1")),
            None => (op.unwrap().to_vec(), sl(source, write[12].unwrap(), write[13].unwrap()).to_vec()),
        };
        let replaced = replace_all(condition, read, &cs("__repair_held"));
        let text = cat(&[&cs("{ s32 __repair_held = "), read, &cs("; "), &replaced, sl(source, i, write[0].unwrap()), read, &cs(" = __repair_held "), &sign, &cs(" "), &amount, &cs(";"), sl(source, write[1].unwrap(), tail + 1), &cs(" }")]);
        edits.push((m[0].unwrap(), tail + 1, text));
    }
    edits
}

fn count(t: &[char], sub: &[char]) -> usize {
    let (mut n, mut i) = (0, 0);
    while i + sub.len() <= t.len() {
        if &t[i..i + sub.len()] == sub { n += 1; i += sub.len(); } else { i += 1; }
    }
    n
}

fn replace_all(t: &[char], pat: &[char], with: &[char]) -> Text {
    let (mut out, mut i) = (vec![], 0);
    while i < t.len() {
        if t[i..].starts_with(pat) { out.extend_from_slice(with); i += pat.len(); } else { out.push(t[i]); i += 1; }
    }
    out
}

fn held_children(source: &[char], clean: &[char], lo: usize, hi: usize, tables: &Tables) -> Vec<(&'static str, Text)> {
    if find_sub(clean, &cs("__repair_held")).is_some() { return vec![]; }
    let edits = held_edits(source, clean, lo, hi, tables);
    let mut picks: Vec<Vec<&(usize, usize, Text)>> = vec![];
    if edits.len() > 1 { picks.push(edits.iter().collect()); }
    for e in &edits { picks.push(vec![e]); }
    let mut out = vec![];
    for pick in picks.into_iter().take(LIMIT) {
        let mut edited = source.to_vec();
        for (start, end, text) in pick.into_iter().rev() {
            edited = cat(&[sl(&edited, 0, *start), text, from(&edited, *end)]);
        }
        out.push(("record_slot_held_test", edited));
    }
    out
}

fn based(text: &[char], tables: &Tables) -> Vec<(&'static str, Text)> {
    let clean = blank(text);
    if find_sub(&clean, &cs("__repair_base")).is_some() { return vec![]; }
    let slot = re(&format!(r"\b({ID})\s*\*\s*({ID})\s*=\s*&\s*({ID})\s*\[([^\[\];{{}}]+)\]\s*;"), 0);
    let found: Vec<Caps> = slot.find_all(&clean).into_iter().filter(|m| {
        table_type(tables, gt(&clean, m, 3).unwrap()).map(|t| t.as_slice()) == gt(&clean, m, 1)
            && matches!(rstrip(sl(&clean, 0, m[0].unwrap())).last(), Some('{') | Some(';') | Some('}'))
    }).collect();
    let mut picks: Vec<Vec<&Caps>> = vec![];
    if found.len() > 1 { picks.push(found.iter().collect()); }
    for m in &found { picks.push(vec![m]); }
    let mut out = vec![];
    for pick in picks.into_iter().take(LIMIT) {
        let mut edited = text.to_vec();
        for (number, m) in pick.iter().enumerate().rev() {
            let base = cs(&format!("__repair_base{}", if number == 0 { String::new() } else { number.to_string() }));
            let (kind, ptr, table) = (gt(&clean, m, 1).unwrap(), gt(&clean, m, 2).unwrap(), gt(&clean, m, 3).unwrap());
            let index = strip(sl(text, m[8].unwrap(), m[9].unwrap()));
            let repl = cat(&[kind, &cs(" *"), &base, &cs(" = "), table, &cs("; "), kind, &cs(" *"), ptr, &cs(" = &"), &base, &cs("["), index, &cs("];")]);
            edited = cat(&[sl(&edited, 0, m[0].unwrap()), &repl, from(&edited, m[1].unwrap())]);
        }
        out.push(("record_slot_base_pointer", edited));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = find_ch(&clean, '{', span.0, span.1);
    let arr = re(&format!(r"\bextern\s+({ID})\s+({ID})\s*\[\s*\w*\s*\]\s*;"), 0);
    let mut tables: Tables = vec![];
    for m in arr.find_all(&clean) {
        let (ty, n) = (g(&clean, &m, 1).to_vec(), g(&clean, &m, 2).to_vec());
        match tables.iter().position(|(k, _)| *k == n) { Some(i) => tables[i].1 = ty, None => tables.push((n, ty)) }
    }
    if opening < 0 || tables.is_empty() { return vec![]; }
    let opening = opening as usize;
    let pointers = pointer_children(source, &clean, opening, span.1, &tables);
    let mut based_all = based(source, &tables);
    for (_, slotted) in &pointers {
        based_all.extend(based(slotted, &tables).into_iter().take(1));
    }
    let held = held_children(source, &clean, opening, span.1, &tables);
    pointers.into_iter().chain(held).chain(based_all.into_iter().take(LIMIT)).map(|(f, t)| (cs(f), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_slot_stores.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
