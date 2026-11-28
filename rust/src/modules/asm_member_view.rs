//! asm_member_view.py: a word m2c named by its own address, read through the global just before it.
//! `variants` answers `None` (keep the Python) when an access offset is a decimal with a leading zero (Python's
//! `int(x, 0)` raises there) or does not fit 128 bits.
use super::csource::{blank, find, splitlines, sub};
use super::{cs, rx};
use crate::pyre::MULTILINE;

const FAMILY: &str = "asm_member_view";

fn grp(t: &[char], c: &[Option<usize>], n: usize) -> Vec<char> {
    match (c[2 * n], c[2 * n + 1]) { (Some(a), Some(b)) => t[a..b].to_vec(), _ => vec![] }
}
fn st(v: &[char]) -> String { v.iter().collect() }

fn kind_size(k: &str) -> Option<u128> {
    Some(match k {
        "u8" | "s8" | "unsigned char" | "signed char" => 1,
        "u16" | "s16" | "unsigned short" | "short" => 2,
        "u32" | "s32" | "f32" | "unsigned int" | "int" => 4,
        _ => return None,
    })
}
fn spell(k: &str) -> &str {
    match k { "unsigned char" => "u8", "signed char" => "s8", "unsigned short" => "u16", "short" => "s16", "unsigned int" => "u32", "int" => "s32", o => o }
}
fn ops(op: &str) -> &'static [&'static str] {
    match op {
        "lbu" | "sb" => &["u8", "s8"], "lb" => &["s8", "u8"], "lhu" | "sh" => &["u16", "s16"], "lh" => &["s16", "u16"],
        "lw" | "sw" => &["s32", "u32"], _ => &["f32"],
    }
}

/// `int(text, 0)`; `Err` where Python raises or the value is too big.
fn int0(t: &str) -> Result<u128, ()> {
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) { return u128::from_str_radix(h, 16).map_err(|_| ()); }
    if t.len() > 1 && t.starts_with('0') { return if t.chars().all(|c| c == '0') { Ok(0) } else { Err(()) }; }
    t.parse::<u128>().map_err(|_| ())
}

fn members(asm: &[char]) -> Result<Vec<(Vec<char>, u128, Vec<char>)>, ()> {
    let base = rx(&[&cs(r"\baddiu\s+\$(?P<reg>\w+),\s*\$\w+,\s*%lo\((?P<symbol>[A-Za-z_]\w*)\)")], 0);
    let access = rx(&[&cs(r"\b(?P<op>lbu|lb|sb|lhu|lh|sh|lw|sw|lwc1|swc1)\s+\$\w+,\s*(?P<at>0x[0-9A-Fa-f]+|\d+)\(\$(?P<reg>\w+)\)")], 0);
    let writes = rx(&[&cs(r"(?:^|\*/)\s*(?!s[bhwd]\b|sw[lrc]|sdc|b|j)[a-z][a-z0-9.]*\s+\$(?P<reg>\w+)\s*,")], 0);
    let mut held: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut found: Vec<(Vec<char>, u128, Vec<char>)> = vec![];
    for line in splitlines(asm) {
        if let Some(m) = base.search(line, 0) {
            let reg = grp(line, &m, 1);
            held.retain(|(r, _)| *r != reg);
            held.push((reg, grp(line, &m, 2)));
            continue;
        }
        if let Some(m) = access.search(line, 0) {
            let reg = grp(line, &m, 3);
            if let Some((_, sym)) = held.iter().find(|(r, _)| *r == reg) {
                let at = int0(&st(&grp(line, &m, 2)))?;
                if at != 0 {
                    let item = (sym.clone(), at, grp(line, &m, 1));
                    if !found.contains(&item) { found.push(item); }
                }
            }
        }
        if let Some(m) = writes.search(line, 0) {
            let reg = grp(line, &m, 1);
            held.retain(|(r, _)| *r != reg);
        }
    }
    Ok(found)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let span = match find(source, name) { Some(s) if !asm.is_empty() => s, _ => return Some(vec![]) };
    let members = members(asm).ok()?;
    if members.is_empty() { return Some(vec![]); }
    let clean = blank(source);
    let ext = rx(&[&cs(r"^[ \t]*extern[ \t]+(?P<type>(?:unsigned |signed )?\w+)[ \t]+(?P<name>D_[0-9A-Fa-f]{8})[ \t]*;[ \t]*\n")], MULTILINE);
    let mut out: Vec<(String, Vec<char>)> = vec![];
    let mut seen: Vec<Vec<char>> = vec![];
    for e in ext.find_all(&clean) {
        let symbol = grp(&clean, &e, 2);
        let kind: Vec<String> = grp(&clean, &e, 1).split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).map(st).collect();
        let kind = kind.join(" ");
        let size = match kind_size(&kind) { Some(k) => k, None => continue };
        if rx(&[&cs(r"\b"), &symbol, &cs(r"\b")], 0).search(asm, 0).is_some() { continue; }
        let spelled = spell(&kind);
        for (base, offset, op) in &members {
            if !ops(&st(op)).contains(&spelled) || offset % size != 0 || *base == symbol { continue; }
            if rx(&[&cs(r"^[ \t]*extern\b[^;()]*\b"), base, &cs(r"\b[^;()]*;")], MULTILINE).search(&clean, 0).is_none() { continue; }
            let view = format!("__repair_view{offset:X}_{spelled}");
            let member = cs(&format!("((({view} *)&{})->field)", st(base)));
            let orig = &source[span.0..span.1];
            let body = sub(&rx(&[&cs(r"\b"), &symbol, &cs(r"\b")], 0), orig, &member);
            if body == orig { continue; }
            let at = source[..span.0].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
            let typedef = cs(&format!("typedef struct {{ unsigned char head[0x{offset:X}]; {kind} field; }} {view};\n"));
            let mut text = source[..at].to_vec();
            text.extend(typedef);
            text.extend_from_slice(&source[at..span.0]);
            text.extend(body);
            text.extend_from_slice(&source[span.1..]);
            if !seen.contains(&text) {
                seen.push(text.clone());
                out.push((FAMILY.to_string(), text));
            }
        }
    }
    out.truncate(6);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "asm_member_view.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
