//! held_mask_constant.py: m2c's mask of a known constant (`4 & 0xFFFF`) written as the narrow local the game held it in.
//! `None` (keep the Python): a constant or mask `integer` cannot read (it raises or exceeds 128 bits).
use super::cs;
use super::csource::strip;
use super::integer_repair_support::{edit, integer, locals_for, refs, view, Decl, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, re, rstrip, slice, slice_from, Edit};
use super::rx;
use crate::pyre::IGNORECASE;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "held_mask_constant";
const LIMIT: usize = 6;

fn t(x: &[char]) -> String { x.iter().collect() }
fn has(p: &str, x: &[char]) -> bool { re(p).search(x, 0).is_some() }
fn rfind_nl(x: &[char], end: usize) -> usize { x[..end.min(x.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1) }

fn has_mask(asm: &[char], mask: i128) -> bool {
    if asm.is_empty() { return true }
    let p = format!(r"\bandi\b[^\n]*[,\s](?:0x0*{mask:x}|{mask})\b");
    rx(&[&cs(&p)], IGNORECASE).search(asm, 0).is_some()
}

type Sites = Vec<((i128, i128), Vec<(usize, usize)>)>;

/// `_sites(part)`: `{(constant, mask): [(start, end)]}` sorted by key. `None`: `integer` raised.
fn sites(part: &View) -> Option<Sites> {
    let masked = re(&format!(
        r"(?:(?<=[(,])|(?<![=!<>+\-*/%&|^]=)(?<==))(\s*)((?<![\w.])({NUMBER})\s*&\s*(0[xX](?:[fF]{{4}}|[fF]{{2}}))[uUlL]*)(?=\s*[),;])"
    ));
    let mut found: Sites = vec![];
    for hit in finditer(&masked, &part.clean, part.opening + 1, part.end) {
        let key = (integer(&part.clean[hit[6].unwrap()..hit[7].unwrap()])?, integer(&part.clean[hit[8].unwrap()..hit[9].unwrap()])?);
        if 0 < key.0 && key.0 <= key.1 {
            let span = (hit[4].unwrap(), hit[5].unwrap());
            match found.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => v.push(span),
                None => found.push((key, vec![span])),
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    Some(found)
}

/// `_temporaries(part, spans, local)`: edits replacing each temporary only ever assigned one of `spans` with `local`.
fn temporaries(part: &View, spans: &[(usize, usize)], local: &str) -> (Vec<Edit>, BTreeSet<(usize, usize)>) {
    let (mut edits, mut covered) = (vec![], BTreeSet::new());
    let decls: Vec<Decl> = locals_for(part);
    let clean = &part.clean;
    for &(start, end) in spans {
        let region = slice(clean, part.opening, start);
        let Some(before) = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*$")).search(region, 0) else { continue };
        let Some(after) = re(r"\s*;").match_at(clean, end) else { continue };
        let name = &region[before[2].unwrap()..before[3].unwrap()];
        let Some(decl) = decls.iter().rev().find(|d| d.name(part) == name) else { continue };
        let at0 = part.opening + before[0].unwrap();
        let mut at = at0;
        match rstrip(&clean[..at0]).last() { Some(c) if ";{}:".contains(*c) => {} _ => continue }
        let uses: Vec<(usize, usize)> = refs(part, decl).into_iter().filter(|u| u.0 != at0).collect();
        let written = re(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\s*(?:\+\+|--)");
        if uses.iter().any(|&(us, ue)| {
            let b = rstrip(&clean[..us]);
            us < at0 || written.match_at(clean, ue).is_some() || b.ends_with(&['+', '+']) || b.ends_with(&['-', '-'])
        }) { continue }
        let line = rfind_nl(clean, at);
        if strip(slice(clean, line, at)).is_empty() { at = line - 1 }
        edits.push((at, after[1].unwrap(), vec![]));
        let gone = rfind_nl(clean, decl.start);
        edits.push((if strip(slice(clean, gone, decl.start)).is_empty() { gone - 1 } else { decl.start }, decl.end, vec![]));
        for (us, ue) in uses { edits.push((us, ue, cs(local))) }
        covered.insert((start, end));
    }
    (edits, covered)
}

fn child(source: &[char], part: &View, groups: &[&((i128, i128), Vec<(usize, usize)>)], header: &[char], inline: bool) -> Text {
    let (mut declarations, mut edits): (Text, Vec<Edit>) = (vec![], vec![]);
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    for ((value, mask), spans) in groups.iter().copied() {
        let mut local = format!("held_{value}");
        while has(&format!(r"\b{local}\b"), &both) { local.push('_') }
        let (short, spelled) = if *mask == 0xFF { ("u8", "unsigned char") } else { ("u16", "unsigned short") };
        let kind = if has(&format!(r"\b{short}\b"), &both) { short } else { spelled };
        declarations.extend(cs(&format!("\n    {kind} {local} = {value};")));
        let (temps, covered) = if inline { temporaries(part, spans, &local) } else { (vec![], BTreeSet::new()) };
        edits.extend(temps);
        for &(s, e) in spans { if !covered.contains(&(s, e)) { edits.push((s, e, cs(&local))) } }
    }
    edits.push((part.opening + 1, part.opening + 1, declarations));
    edit(source, &edits)
}

/// `variants(source, name, header='', asm='')`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if has(r"\b(?:asm|__asm__)\b", part.body()) { return Some(vec![]) }
    let all = sites(&part)?;
    let groups: Vec<&((i128, i128), Vec<(usize, usize)>)> = all.iter().filter(|(k, _)| has_mask(asm, k.1)).collect();
    if groups.is_empty() { return Some(vec![]) }
    let mut chosen: Vec<Vec<&((i128, i128), Vec<(usize, usize)>)>> = vec![];
    if groups.len() > 1 { chosen.push(groups.clone()) }
    for g in &groups { chosen.push(vec![*g]) }
    let mut out: Vec<Text> = vec![];
    for inline in [true, false] {
        for g in &chosen {
            let c = child(source, &part, g, header, inline);
            if !out.contains(&c) { out.push(c) }
        }
    }
    out.truncate(LIMIT);
    Some(out.into_iter().map(|c| (cs(FAMILY), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "held_mask_constant.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])) {
            Some(v) => list(&v, |(f, x)| tuple(&[s(f), s(x)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
