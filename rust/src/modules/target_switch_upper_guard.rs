//! target_switch_upper_guard.py: an upper-bound guard around a no-default integer switch, from the target's `sltiu`/`beqz`.
//! Complete; `asm` may be `none`. `Err(Ni)` where Python's `int(text, 0)` raises (a decimal with a leading zero) or the number
//! does not fit 128 bits.
use super::case_temporary_repairs::{depth_at, groups, switches};
use super::csource::{blank, find, splitlines, strip};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, int0, rstrip};
use super::{cs, escape};

type Text = Vec<char>;
pub struct Ni;

const FAMILY: &str = "target_switch_upper_guard";
const LIMIT: usize = 32;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `int(text, 0)` for `0x[\da-fA-F]+` or `\d+`.
fn number(t: &[char]) -> Result<u128, Ni> {
    if t.iter().any(|c| !c.is_ascii()) {
        return Err(Ni);
    }
    match int0(t) {
        Ok(Some(v)) => Ok(v),
        _ => Err(Ni),
    }
}

fn bounds(asm: &[char]) -> Result<Vec<u128>, Ni> {
    let comment = re(r"/\*.*?\*/");
    let lines: Vec<Text> = splitlines(asm).into_iter().map(|l| strip(&super::wave3_m_util::sub(&comment, &[], l, 0)).to_vec()).collect();
    let set = re(r"\bsltiu?\s+(\$\w+)\s*,\s*\$\w+\s*,\s*(0x[\da-fA-F]+|\d+)\b");
    let mut found: Vec<u128> = vec![];
    for w in lines.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let Some(m) = set.search(a, 0) else { continue };
        let reg = group(a, &m, 1);
        let branch = re(&format!(r"\bb(?:eq|ne)z\s+{}\s*,", esc(reg)));
        if branch.search(b, 0).is_some() {
            let value = number(group(a, &m, 2))?;
            if 0 < value && value <= 32767 && !found.contains(&value) {
                found.push(value);
            }
        }
    }
    Ok(found)
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Result<Vec<(Text, Text)>, Ni> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Ok(vec![]),
    };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(slice(&clean, opening, end), 0).is_some() {
        return Ok(vec![]);
    }
    let bounds = bounds(asm)?;
    let types: [&str; 10] = ["s8", "u8", "s16", "u16", "s32", "u32", "int", "unsigned", "unsigned int", "signed int"];
    let mut declarations: Vec<(Text, Vec<Text>)> = vec![];
    let mut counts: Vec<(Text, usize)> = vec![];
    let declaration = re_m(r"^(?P<indent>[ \t]*)(?P<type>(?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>[A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    for d in finditer(&declaration, &clean, opening + 1, end) {
        let n = group(&clean, &d, 3).to_vec();
        match counts.iter_mut().find(|c| c.0 == n) {
            Some(c) => c.1 += 1,
            None => counts.push((n.clone(), 1)),
        }
        let ty = strip(group(&clean, &d, 2)).to_vec();
        if depth_at(&clean, opening + 1, d[0].unwrap()) == 0 && types.iter().any(|t| ty == cs(t)) {
            match declarations.iter_mut().find(|c| c.0 == n) {
                Some(c) => c.1.push(ty),
                None => declarations.push((n, vec![ty])),
            }
        }
    }
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let sws = switches(&clean, opening, end);
    let mut result = vec![];
    let region = slice(&clean, opening, end).to_vec();
    let switch = re(&format!(r"\bswitch\s*\(\s*({})\s*\)\s*\{{", r"[A-Za-z_]\w*"));
    for m in switch.find_all(&region) {
        let selector = group(&region, &m, 1).to_vec();
        let decl = declarations.iter().find(|d| d.0 == selector).map(|d| d.1.len()).unwrap_or(0);
        let count = counts.iter().find(|c| c.0 == selector).map(|c| c.1);
        if decl != 1 || count != Some(1) {
            continue;
        }
        let typ = declarations.iter().find(|d| d.0 == selector).unwrap().1[0].clone();
        if re_m(&format!(r"^\s*#\s*(?:define|undef)\s+(?:{}|{})\b", esc(&selector), esc(&typ))).search(&macros, 0).is_some() {
            continue;
        }
        if re(&format!(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b{}\s*;", esc(&typ))).search(&macros, 0).is_some() {
            continue;
        }
        let start = opening + m[0].unwrap();
        let body0 = opening + m[1].unwrap() - 1;
        let Some(body) = sws.iter().find(|s| s.0 == body0).copied() else { continue };
        let before = rstrip(slice(&clean, opening, start));
        let after = super::wave3_m_util::lstrip(slice(&clean, body.1 + 1, end));
        if before.is_empty() || !"{;}:".contains(*before.last().unwrap()) {
            continue;
        }
        if re(r"else\b").match_at(after, 0).is_some() {
            continue;
        }
        let nested: Vec<(usize, usize)> = sws.iter().filter(|s| body.0 < s.0 && s.1 < body.1).copied().collect();
        let Some(grps) = groups(&clean, body, &nested) else { continue };
        if grps.is_empty() {
            continue;
        }
        let mut values: Vec<u128> = vec![];
        let mut broke = false;
        for g in &grps {
            let Some(c) = fullmatch(&[&cs(r"case\s+(0x[\da-fA-F]+|\d+)")], 0, &g.label) else {
                broke = true;
                break;
            };
            values.push(number(group(&g.label, &c, 1))?);
        }
        if broke {
            continue;
        }
        let top = *values.iter().max().unwrap();
        for &bound in &bounds {
            if top >= bound {
                continue;
            }
            let mut child = slice(source, 0, start).to_vec();
            child.extend(cs(&format!("if ({} < 0x{:X}) ", selector.iter().collect::<String>(), bound)));
            child.extend_from_slice(slice_from(source, start));
            result.push((cs(FAMILY), child));
            if result.len() >= LIMIT {
                return Ok(result);
            }
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "target_switch_upper_guard.variants" => {
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            let header = a.get(3).map_or(vec![], |h| text(h));
            match variants(&text(a[0]), &text(a[1]), &asm, &header) {
                Ok(r) => Some(list(&r, |(f, t)| tuple(&[s(f), s(t)]))),
                Err(Ni) => Some("ni".to_string()),
            }
        }
        _ => None,
    }
}
