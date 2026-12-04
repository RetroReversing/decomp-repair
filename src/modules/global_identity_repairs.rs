//! global_identity_repairs.py: candidate-local typed pointer cells for equivalent absolute and byte-base accesses.
use super::csource::find;
use super::fmt::*;
use super::integer_repair_support::{edit, view};
use super::mips_addresses::addresses;
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;

const TYPE: &str = r"(?:struct\s+)?[A-Za-z_]\w*";

/// `CELL` with numbered groups: 1 type, 2 base, 3 offset, 4 address.
fn cell_pattern() -> String {
    format!(
        r"\(\s*\*\s*\(\s*({TYPE})\s*\*\s*\*\s*\)\s*(?:\(\s*(D_[0-9A-Fa-f]{{8}})\s*\+\s*(0[xX][0-9A-Fa-f]+|[0-9]+)\s*\)|(0[xX][0-9A-Fa-f]{{8}}))\s*\)"
    )
}

struct Cell {
    ty: Text,
    base: Option<Text>,
    offset: Option<Text>,
    address: Option<Text>,
}

fn cell(t: &[char], m: &[Option<usize>]) -> Cell {
    let g = |k: usize| if m.get(2 * k).copied().flatten().is_some() { Some(group(t, m, k).to_vec()) } else { None };
    Cell { ty: group(t, m, 1).to_vec(), base: g(2), offset: g(3), address: g(4) }
}

fn pyhex(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    let h = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(&s);
    i128::from_str_radix(h, 16).ok()
}

/// `variants(source, name, arch, asm='', header='')`. `None`: an address field the port does not read exactly, or an
/// offset literal Python's `int(.., 0)` rejects or that overflows 128 bits.
pub fn variants(source: &[char], name: &[char], arch: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let part = view(source, name);
    let part = match part {
        Some(p) if arch == cs("mips").as_slice() => p,
        _ => return Some(vec![]),
    };
    let mut declarations = header.to_vec();
    declarations.push('\n');
    declarations.extend_from_slice(&source[..part.opening]);
    let arrays: BTreeSet<Text> = re(r"\bextern\s+(?:u8|s8|char|unsigned char|signed char)\s+(D_[0-9A-Fa-f]{8})\s*\[\s*\]\s*;")
        .find_all(&declarations)
        .iter()
        .map(|m| group(&declarations, m, 1).to_vec())
        .collect();
    let targets = addresses(asm)?;
    let cell_re = re(&cell_pattern());
    let cell_src = cs(&cell_pattern());
    let mut aliases: Vec<(Text, Cell)> = vec![];
    for m in re_m(r"^\s*#\s*define\s+(\w+)[ \t]+([^\n]+)$").find_all(&declarations) {
        let body = super::wave3_m_util::strip(group(&declarations, &m, 2));
        if let Some(c) = fullmatch(&[&cell_src], 0, body) {
            aliases.push((group(&declarations, &m, 1).to_vec(), cell(body, &c)));
        }
    }
    let mut groups: Vec<((Text, i128), Vec<(usize, usize)>)> = vec![];
    // `collect`: Err(()) = Python raises / overflow
    let mut collect = |c: &Cell, spans: Vec<(usize, usize)>| -> Result<(), ()> {
        if c.ty == cs("volatile") || c.ty == cs("const") {
            return Ok(());
        }
        if let Some(b) = &c.base {
            if !arrays.contains(b) {
                return Ok(());
            }
        }
        let address = match &c.address {
            Some(a) => pyhex(a).ok_or(())?,
            None => {
                let base = pyhex(&c.base.as_ref().unwrap()[2..]).ok_or(())?;
                let off = int0(c.offset.as_ref().unwrap())?.ok_or(())?;
                base.checked_add(i128::try_from(off).map_err(|_| ())?).ok_or(())?
            }
        };
        if !(address >= i64::MIN as i128 && address <= i64::MAX as i128 && targets.contains(&(address as i64))) {
            return Ok(());
        }
        match groups.iter_mut().find(|(k, _)| k.0 == c.ty && k.1 == address) {
            Some(e) => e.1.extend(spans),
            None => groups.push(((c.ty.clone(), address), spans)),
        }
        Ok(())
    };
    for m in finditer(&cell_re, &part.clean, part.opening + 1, part.end - 1) {
        let c = cell(&part.clean, &m);
        if collect(&c, vec![(m[0].unwrap(), m[1].unwrap())]).is_err() {
            return None;
        }
    }
    let body = part.body();
    for (alias, c) in &aliases {
        let esc: String = escape(alias).iter().collect();
        let hits = re(&format!(r"\b{esc}\b")).find_all(body);
        if re(&format!(r"\b(?:{TYPE})\s+\**\s*{esc}\s*[;=,]")).search(body, 0).is_some() {
            continue;
        }
        let spans = hits.iter().map(|h| (part.opening + 1 + h[0].unwrap(), part.opening + 1 + h[1].unwrap())).collect();
        if collect(c, spans).is_err() {
            return None;
        }
    }
    let mut result = vec![];
    for ((ctype, address), spans) in &groups {
        if spans.len() < 2 {
            continue;
        }
        let symbol = cs(&format!("D_{:08X}", address));
        let esym: String = escape(&symbol).iter().collect();
        let existing = re(&format!(r"\b{esym}\b")).search(&declarations, 0).is_some();
        let mut declaration = cs("extern ");
        declaration.extend_from_slice(ctype);
        declaration.extend(cs(" *"));
        declaration.extend_from_slice(&symbol);
        declaration.push(';');
        if existing && !contains_sub(&declarations, &declaration) {
            continue;
        }
        let uniq: BTreeSet<(usize, usize)> = spans.iter().copied().collect();
        let mut edits: Vec<Edit> = uniq.into_iter().map(|(a, b)| (a, b, symbol.clone())).collect();
        if !existing {
            let start = find(source, name)?.0;
            let mut d = declaration.clone();
            d.push('\n');
            edits.push((start, start, d));
        }
        let candidate = edit(source, &edits);
        if candidate != source {
            result.push(("typed_global_identity".to_string(), candidate));
        }
    }
    result.truncate(4);
    Some(result)
}

fn contains_sub(t: &[char], needle: &[char]) -> bool {
    super::pattern_repairs::find_text(t, needle, 0).is_some()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "global_identity_repairs.variants" => {
            let asm = if a.len() > 3 { text(a[3]) } else { vec![] };
            let header = if a.len() > 4 { text(a[4]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &asm, &header) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
