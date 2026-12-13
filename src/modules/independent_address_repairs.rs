//! independent_address_repairs.py: preserve target-backed independent address loads (`variants(source, name, arch, rows,
//! header='')`). `rows` are the 3-column instruction rows of `mips_materializations.addresses` (cells are strings; a
//! non-string cell is not supported by the dispatch). Handed back (`ni`): `addresses` cannot answer (a non-ASCII digit), or an
//! offset literal of more than 4300 digits (Python's `int` raises).
use super::csource::find;
use super::equal_value_flow::macros_safe;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips_materializations::addresses;
use super::pattern_repairs::{finditer, group, re};
use super::symbols::{auto_address, auto_name_rx, hex08};
use super::wave21a_util::*;
use super::cs;

const FAMILY: &str = "independent_address_materialization";
const LIMIT: usize = 2;

pub fn variants(source: &[char], name: &[char], arch: &[char], rows: &[Vec<Vec<char>>], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let part = view(source, name);
    let Some(part) = part.filter(|_| arch == cs("mips").as_slice()) else { return Ok(vec![]) };
    let body = part.body();
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(body, 0).is_some() {
        return Ok(vec![]);
    }
    let wanted = addresses(rows, 1).ok_or(Bail)?;
    let compiled = addresses(rows, 2).ok_or(Bail)?;
    let missing: Vec<i128> = wanted
        .iter()
        .filter(|&&(a, c)| c >= 2 && c > compiled.iter().find(|e| e.0 == a).map_or(0, |e| e.1))
        .map(|e| e.0)
        .collect();
    if missing.is_empty() {
        return Ok(vec![]);
    }
    let assigned: Vec<Text> = {
        let mut v: Vec<Text> = vec![];
        for m in re(&format!(r"\b({IDENT})\s*=(?!=)")).find_all(body) {
            let w = group(body, &m, 1).to_vec();
            if !v.contains(&w) {
                v.push(w);
            }
        }
        v
    };
    if !macros_safe(source, header, body, &assigned) {
        return Ok(vec![]);
    }
    let auto = auto_name_rx();
    let pattern = re(&format!(
        r"\b({IDENT})\s*=\s*\(\s*(?:u8|char|unsigned char)\s*\*\s*\)\s*\(?\s*&\s*(D_[0-9A-Fa-f]{{8}})\s*\)?\s*;"
    ));
    let both = joined(source, header);
    let mut result: Vec<(&'static str, Text)> = vec![];
    for definition in finditer(&pattern, body, 0, body.len()) {
        let (variable, symbol) = (group(body, &definition, 1), group(body, &definition, 2));
        let v = esc(variable);
        if re(&format!(r"\b(?:u8|char|unsigned char)\s*\*\s*{v}\s*;")).find_all(body).len() != 1 {
            continue;
        }
        let Some(base) = auto_address(&auto, &st(symbol)) else { continue };
        if re(&format!(r"\b{v}\s*=(?!=)")).find_all(body).len() != 1 {
            continue;
        }
        if re(&format!(r"(?&)\s*(?:\(\s*)*{v}\b|\b{v}\s*(?:\+\+|--|[+\-*/]=)")).search(body, 0).is_some() {
            continue;
        }
        if re(&format!(r"(?:\+\+|--)\s*{v}\b")).search(body, 0).is_some() {
            continue;
        }
        let def_end = definition[1].unwrap();
        for usage in finditer(&re(&format!(r"\b{v}\s*\+\s*({NUMBER})\b")), body, 0, body.len()) {
            let (us, ue) = (usage[0].unwrap(), usage[1].unwrap());
            if us < def_end {
                continue;
            }
            let between = &body[def_end..us];
            if re(r"[{}]|\b(?:if|else|goto|while|for|switch|case)\b").search(between, 0).is_some() {
                continue;
            }
            let digits = group(body, &usage, 1);
            let offset = match integer(digits) {
                Some(o) => o,
                None if digits.len() > 4300 => return Err(Bail),
                None => continue,
            };
            let destination = base + offset;
            if !(0 < offset && offset <= 65535) || !missing.contains(&destination) {
                continue;
            }
            for prefix in ["RO", "data"] {
                let alias = format!("{prefix}_{}", hex08(destination));
                if re(&format!(r"\b{alias}\b")).search(&both, 0).is_some() {
                    continue;
                }
                if auto_address(&auto, &alias) != Some(destination) {
                    continue;
                }
                let (start, end) = (part.opening + 1 + us, part.opening + 1 + ue);
                let at = find(source, name).ok_or(Bail)?.0;
                let candidate = edit(source, &[(start, end, cs(&format!("&{alias}"))), (at, at, cs(&format!("extern char {alias};\n")))]);
                result.push((FAMILY, candidate));
                break;
            }
            if result.len() == LIMIT {
                return Ok(result);
            }
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "independent_address_repairs.variants" => {
            let rows: Vec<Vec<Vec<char>>> = items(a[3]).iter().map(|r| items(r).iter().map(|c| text(c)).collect()).collect();
            let h = text(a.get(4).copied().unwrap_or("-"));
            let arch = if a[2] == "none" { vec!['\u{0}'] } else { text(a[2]) };
            Some(variants(&text(a[0]), &text(a[1]), &arch, &rows, &h).map_or("ni".to_string(), |r| encode(&r)))
        }
        _ => None,
    }
}
