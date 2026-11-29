//! table_read_statement_slide.py: a statement that reads an element of a table, moved past the independent stores around it.
//! `variants(source, name, header)` answers `Err(())` where the Python raises or `statement_slide`'s helpers hand back
//! (an unmatched `}`, a decimal offset with a leading zero, struct layouts the Rust `Layouts` cannot read).
use super::csource::{blank, sub_with};
use super::field_offsets::Layouts;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, group, lstrip, re, rstrip, slice, slice_from};
use super::statement_slide::{clash, effects, record_cells, runs_min, Key};
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "table_read_statement_slide";
const LIMIT: usize = 40;
const REACH: usize = 4;
const PLACEHOLDER: &str = "__table_read";

fn array_re() -> crate::pyre::Regex {
    re(&format!(r"\bextern\s+((?:(?:const|volatile|unsigned|signed|struct)\s+)*{IDENT})\s+({IDENT})\s*\[[^\]]*\]\s*;"))
}
fn scalar_re() -> crate::pyre::Regex {
    re(&format!(r"\bextern\s+((?:(?:const|volatile|unsigned|signed|struct)\s+)*{IDENT})\s+({IDENT})\s*;"))
}
fn addressed_re() -> crate::pyre::Regex {
    re(&format!(r"\(\s*&\s*({IDENT})\s*\)\s*(?=\[)"))
}

/// `_tables`: the extern tables the function's `body` only reads by subscript.
pub fn tables(source: &[char], header: &[char], body: &[char]) -> BTreeSet<Text> {
    let mut found = BTreeSet::new();
    let mut context = blank(header);
    context.push('\n');
    context.extend(blank(source));
    let addressed_pat = addressed_re();
    let plain = sub_with(&addressed_pat, body, |t, m| group(t, m, 1).to_vec());
    for (pattern, addressed) in [(array_re(), false), (scalar_re(), true)] {
        for declared in pattern.find_all(&context) {
            let kind = group(&context, &declared, 1);
            let name = group(&context, &declared, 2).to_vec();
            let word = re(&format!(r"(?<![\w.>]){}\b", name.iter().collect::<String>()));
            if kind.windows(8).any(|w| w == cs("volatile").as_slice()) {
                continue;
            }
            if addressed {
                let count = word.find_all(body).len();
                let hits = addressed_pat.find_all(body).iter().filter(|h| group(body, h, 1) == name.as_slice()).count();
                if count != hits {
                    continue;
                }
            }
            let mentions = word.find_all(&plain);
            if !mentions.is_empty() && mentions.iter().all(|m| only_read(&plain, m[0].unwrap(), m[1].unwrap())) {
                found.insert(name);
            }
        }
    }
    found
}

fn only_read(body: &[char], start: usize, end: usize) -> bool {
    let before = rstrip(&body[..start]);
    let ends = |p: &str| before.ends_with(&cs(p));
    if (ends("&") || ends("++") || ends("--")) && !ends("&&") {
        return false;
    }
    let mut at = end;
    while at < body.len() && py_isspace(body[at]) {
        at += 1;
    }
    if body.get(at) != Some(&'[') {
        return false;
    }
    while body.get(at) == Some(&'[') {
        let Some(e) = close(body, at, '[', ']') else { return false };
        if e == 0 {
            return false;
        }
        at = e;
        while at < body.len() && py_isspace(body[at]) {
            at += 1;
        }
    }
    re(r"(?:\.|->|\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))").match_at(slice_from(body, at), 0).is_none()
}

pub type Statement = Option<(BTreeSet<Key>, BTreeSet<Key>, bool)>;

/// `_statement_effects`: (writes, reads, whether it reads a table), `None` when `statement_slide` could not read it.
pub fn statement_effects(text: &[char], tables: &BTreeSet<Text>) -> R<Statement> {
    let mut indexes: Vec<Text> = vec![];
    let mut text = sub_with(&addressed_re(), text, |t, m| {
        if tables.contains(group(t, m, 1)) { group(t, m, 1).to_vec() } else { slice(t, m[0].unwrap(), m[1].unwrap()).to_vec() }
    });
    if !tables.is_empty() {
        let names: Vec<String> = tables.iter().map(|n| n.iter().collect()).collect();
        let finder = re(&format!(r"(?<![\w.>])(?:{})\s*\[", names.join("|")));
        loop {
            let Some(hit) = finder.search(&text, 0) else { break };
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            let opening = he - 1;
            let end = match close(&text, opening, '[', ']') {
                Some(e) if e != 0 => e,
                _ => return Ok(None),
            };
            if lstrip(slice_from(&text, end)).first() == Some(&'[') {
                return Ok(None);
            }
            indexes.push(slice(&text, opening + 1, end - 1).to_vec());
            let mut next = text[..hs].to_vec();
            next.extend(cs(PLACEHOLDER));
            next.extend_from_slice(&text[end..]);
            text = next;
        }
    }
    let Some((writes, reads)) = effects(&text)? else { return Ok(None) };
    let mut reads = reads;
    reads.remove(&Key::V(cs(PLACEHOLDER)));
    let had = !indexes.is_empty();
    for index in indexes {
        let mut probe = cs(PLACEHOLDER);
        probe.extend(cs(" = "));
        probe.extend(index);
        probe.push(';');
        let Some(inner) = effects(&probe)? else { return Ok(None) };
        reads = reads.union(&inner.1).cloned().collect();
    }
    Ok(Some((writes, reads, had)))
}

fn commute(first: &Statement, second: &Statement) -> bool {
    match (first, second) {
        (Some(a), Some(b)) => {
            let reach: BTreeSet<Key> = b.0.union(&b.1).cloned().collect();
            !(clash(&a.0, &reach) || clash(&b.0, &a.1))
        }
        _ => false,
    }
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let found_tables = tables(source, header, slice(&part.clean, part.opening, part.end));
    if found_tables.is_empty() {
        return Ok(vec![]);
    }
    let mut layouts = if part.clean.windows(2).any(|w| w == ['-', '>']) { Some(Layouts::new(source, header)) } else { None };
    let last = part.clean[part.opening..part.end.min(part.clean.len())].iter().rposition(|&c| c == '}').ok_or(())? + part.opening;
    let mut found: Vec<(usize, Text)> = vec![];
    for run in runs_min(&part.clean, part.opening + 1, last, 2)? {
        let texts: Vec<Text> = run.iter().map(|&(s, e)| slice(source, s, e).to_vec()).collect();
        let mut fx: Vec<Statement> = vec![];
        for t in &texts {
            let read = match layouts.as_mut() {
                Some(l) => record_cells(t, l)?,
                None => t.clone(),
            };
            fx.push(statement_effects(&read, &found_tables)?);
        }
        for index in 0..texts.len() {
            for step in 1..=REACH {
                for sign in [1i64, -1] {
                    let target = index as i64 + sign * step as i64;
                    if target < 0 || target >= texts.len() as i64 {
                        continue;
                    }
                    let target = target as usize;
                    let (lo, hi) = (index.min(target), index.max(target));
                    let passed: Vec<&Statement> = (lo..=hi).filter(|&k| k != index).map(|k| &fx[k]).collect();
                    if !passed.iter().all(|o| commute(&fx[index], o)) {
                        continue;
                    }
                    let reads_table = |s: &Statement| s.as_ref().map_or(false, |x| x.2);
                    if !(reads_table(&fx[index]) || passed.iter().any(|o| reads_table(o))) {
                        continue;
                    }
                    let mut order: Vec<usize> = (0..texts.len()).collect();
                    let moved = order.remove(index);
                    order.insert(target, moved);
                    let mut child: Text = source[..run[0].0].to_vec();
                    for (k, &was) in order.iter().enumerate() {
                        if k > 0 {
                            child.extend_from_slice(slice(source, run[k - 1].1, run[k].0));
                        }
                        child.extend_from_slice(slice(source, run[was].0, run[was].1));
                    }
                    child.extend_from_slice(slice_from(source, run[run.len() - 1].1));
                    found.push((step, child));
                }
            }
        }
    }
    found.sort_by_key(|f| f.0);
    let mut result: Vec<Text> = vec![];
    for (_, child) in found {
        if child != source && !result.contains(&child) {
            result.push(child);
        }
    }
    result.truncate(LIMIT);
    Ok(result.into_iter().map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_read_statement_slide.variants" => Some(match variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] }) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
