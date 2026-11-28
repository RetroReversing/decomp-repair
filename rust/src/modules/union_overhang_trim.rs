//! union_overhang_trim.py: a frame union's overhanging view trimmed, and m2c's spilled `spXX` locals declared in slot order.
//! Complete for every argument; where the Python raises or a number exceeds 128 bits the answer is `ni`.
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape};
use std::collections::HashMap;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILIES: [&str; 3] = ["union_overhang_spill_order", "union_overhang_trim", "spill_name_order"];
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";

fn txt(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { txt(&escape(t)) }

fn array_re() -> crate::pyre::Regex {
    re(&format!(r"^\s*((?:unsigned\s+|signed\s+)?{IDENT})\s+({IDENT})\s*\[\s*(\d+)\s*\]\s*$"))
}

fn depth(part: &View, at: usize) -> i64 {
    let t = slice(&part.clean, part.opening, at);
    t.iter().filter(|&&c| c == '{').count() as i64 - t.iter().filter(|&&c| c == '}').count() as i64
}

/// `spill_order(source, name)`.
fn spill_order(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let scalar = re_m(r"^[ \t]*(?:register[ \t]+)?(?:(?:unsigned|signed|const|struct|union)[ \t]+)*[A-Za-z_]\w*(?:[ \t]*\*)*[ \t]*\b(sp([0-9A-Fa-f]+))[ \t]*;[ \t]*\n");
    let hits: Vec<Vec<Option<usize>>> = finditer(&scalar, &part.clean, part.opening + 1, part.end).into_iter()
        .filter(|h| depth(&part, h[0].unwrap()) == 1).collect();
    // `int(hex, 16)` as a comparable key: the digits without leading zeros, by length then value
    let key = |h: &Vec<Option<usize>>| -> (usize, String) {
        let d = txt(group(&part.clean, h, 2)).to_lowercase();
        let d = d.trim_start_matches('0').to_string();
        (d.len(), d)
    };
    let mut order: Vec<usize> = (0..hits.len()).collect();
    order.sort_by_key(|&i| key(&hits[i]));
    if hits.len() < 2 || order.iter().enumerate().all(|(a, &b)| a == b) { return None; }
    let edits: Vec<(usize, usize, Text)> = hits.iter().zip(order.iter())
        .map(|(slot, &o)| (slot[0].unwrap(), slot[1].unwrap(), source[hits[o][0].unwrap()..hits[o][1].unwrap()].to_vec())).collect();
    Some(edit(source, &edits))
}

/// `_members(body)`: top-level `;`-terminated members as `(text, start, end)`.
fn members(body: &[char]) -> Vec<(Text, usize, usize)> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (i, &ch) in body.iter().enumerate() {
        if ch == '{' { depth += 1; } else if ch == '}' { depth -= 1; } else if ch == ';' && depth == 0 {
            out.push((body[start..i].to_vec(), start, i + 1));
            start = i + 1;
        }
    }
    out
}

fn small(t: &[char]) -> R<i128> {
    // `int(digits)`: a number beyond 128 bits is handed back
    txt(t).parse::<i128>().map_err(|_| ())
}

/// `trims(source, name)`.
fn trims(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut out = vec![];
    let array = array_re();
    let scalar_re = re(&format!(r"^\s*((?:unsigned\s+|signed\s+)?{IDENT})\s+({IDENT})\s*$"));
    let record_re = {
        let p = cs(&format!(r"\s*struct\s*{{(.*)}}\s*({IDENT})\s*$"));
        crate::modules::rx(&[&p], crate::pyre::DOTALL)
    };
    for hit in re(r"\bunion\s*\{").find_all(slice(clean, 0, part.end)) {
        if hit[0].unwrap() < part.opening { continue; }
        let opening = hit[1].unwrap() - 1;
        let Some(closing) = close(clean, opening, '{', '}') else { continue };
        let Some(tail) = re(&format!(r"\s*({IDENT})\s*;")).match_at(&clean[closing..], 0) else { continue };
        let var = group(&clean[closing..], &tail, 1).to_vec();
        let mut arrays: HashMap<Text, (Text, i128)> = HashMap::new();
        let mut views: Vec<(Text, Text, usize, usize)> = vec![];
        for (text, start, end) in members(slice(clean, opening + 1, closing - 1)) {
            if let Some(plain) = array.match_at(&text, 0) {
                if !arrays.contains_key(group(&text, &plain, 1)) {
                    arrays.insert(group(&text, &plain, 1).to_vec(), (group(&text, &plain, 2).to_vec(), small(group(&text, &plain, 3))?));
                }
                continue;
            }
            if let Some(record) = record_re.match_at(&text, 0) {
                views.push((group(&text, &record, 2).to_vec(), group(&text, &record, 1).to_vec(), opening + 1 + start, opening + 1 + end));
            }
        }
        for (view_name, body, start, end) in views {
            let mut fields: HashMap<Text, (i128, i128)> = HashMap::new();
            let (mut offset, mut element): (i128, Option<Text>) = (0, None);
            let mut broke = false;
            for (text, _, _) in members(&body) {
                let (kind, field_name, count) = if let Some(f) = array.match_at(&text, 0) {
                    (Some(group(&text, &f, 1).to_vec()), group(&text, &f, 2).to_vec(), small(group(&text, &f, 3))?)
                } else if let Some(sc) = scalar_re.match_at(&text, 0) {
                    (Some(group(&text, &sc, 1).to_vec()), group(&text, &sc, 2).to_vec(), 0)
                } else { (None, vec![], 0) };
                let Some(kind) = kind else { broke = true; break };
                if element.as_ref().is_some_and(|e| *e != kind) { broke = true; break; }
                element = Some(kind);
                fields.insert(field_name, (offset, count));
                offset += count.max(1);
            }
            if broke { continue; }
            let Some(element) = element else { continue };
            let Some((plain_name, plain_count)) = arrays.get(&element) else { continue };
            if offset <= *plain_count { continue; }
            let mut edits: Vec<(usize, usize, Text)> = vec![(start, end, vec![])];
            let pattern = re(&format!(r"\b{}\s*\.\s*{}\s*\.\s*({IDENT})(\s*\[\s*([^\]\[]+?)\s*\])?", esc(&var), esc(&view_name)));
            let mut usable = true;
            for u in finditer(&pattern, clean, closing, part.end) {
                let Some(&(base, count)) = fields.get(group(clean, &u, 1)) else { usable = false; break };
                let (vs, pn) = (txt(&var), txt(plain_name));
                let new = if u[4].is_some() {
                    let index = group(clean, &u, 3);
                    if fullmatch(&[&cs(r"0x[0-9a-fA-F]+|\d+")], 0, index).is_some() {
                        let v = int0(index).map_err(|_| ())?.ok_or(())? as i128;
                        format!("{vs}.{pn}[{}]", base + v)
                    } else {
                        format!("{vs}.{pn}[{base} + ({})]", txt(index))
                    }
                } else if count != 0 {
                    format!("(&{vs}.{pn}[{base}])")
                } else {
                    format!("{vs}.{pn}[{base}]")
                };
                edits.push((u[0].unwrap(), u[1].unwrap(), cs(&new)));
            }
            if usable && edits.len() > 1 { out.push(edit(source, &edits)); }
        }
    }
    Ok(out)
}

/// `variants(source, name)`; `None` when the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let trimmed = trims(source, name).ok()?;
    let mut out: Vec<(&str, Text)> = vec![];
    for child in &trimmed {
        if let Some(o) = spill_order(child, name) { if !o.is_empty() { out.push((FAMILIES[0], o)); } }
    }
    for child in &trimmed { out.push((FAMILIES[1], child.clone())); }
    if let Some(o) = spill_order(source, name) { if !o.is_empty() { out.push((FAMILIES[2], o)); } }
    let mut seen: Vec<Text> = vec![];
    let mut result = vec![];
    for (f, t) in out {
        if !seen.contains(&t) { seen.push(t.clone()); result.push((cs(f), t)); }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "union_overhang_trim.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        "union_overhang_trim.spill_order" => {
            Some(opt(spill_order(&text(a[0]), &text(a[1])), |t| s(&t)))
        }
        _ => None,
    }
}
