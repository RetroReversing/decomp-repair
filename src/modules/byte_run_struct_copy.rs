//! byte_run_struct_copy.py: m2c's byte-by-byte load of a small record, written back as one record copy.
//! `variants` answers `None` (keep the Python) where the Python's `int(text, 0)` would raise (a decimal with leading
//! zeros) or a hex offset exceeds 128 bits.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::{cs, escape, rx};
use crate::pyre::DOTALL;
use std::collections::BTreeMap;

const FAMILY: &str = "byte_run_struct_copy";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const BYTE: &str = r"(?:s8|u8|char|signed char|unsigned char)";
type Text = Vec<char>;
type R<T> = Result<T, ()>;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `int(text, 0)` for text matching `NUM`: `Err` where Python raises.
fn int0(t: &[char]) -> R<i128> {
    let s: String = t.iter().collect();
    if s.len() > 2 && (s.starts_with("0x") || s.starts_with("0X")) {
        return i128::from_str_radix(&s[2..], 16).map_err(|_| ());
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return Err(());
    }
    s.parse::<i128>().map_err(|_| ())
}

fn unwrap(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && close(&text, 0, '(', ')') == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

fn tidy(text: &[char]) -> Text {
    text.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

/// `_split_offset(address)`: `(base, offset)`.
fn split_offset(address: &[char]) -> R<(Text, i128)> {
    let mut address = unwrap(address);
    let mut offset = 0;
    let plus = rx(&[&cs(&format!(r"\A(?:(?P<base>.+?)\+\s*(?P<n>{NUM}))\Z"))], DOTALL);
    if let Some(m) = plus.search(&address, 0) {
        let (b, n) = (plus.names["base"], plus.names["n"]);
        let base = address[span(&m, b).0..span(&m, b).1].to_vec();
        if base.iter().filter(|&&c| c == '(').count() == base.iter().filter(|&&c| c == ')').count() {
            offset = int0(&address[span(&m, n).0..span(&m, n).1])?;
            address = base;
        }
    }
    address = unwrap(&address);
    if let Some(c) = re(&format!(r"\(\s*(?:{BYTE}|void)\s*\*\s*\)")).match_at(&address, 0) {
        address = address[c[1].unwrap()..].to_vec();
    }
    Ok((tidy(&unwrap(&address)), offset))
}

/// `_byte_read(value)`: `(base, offset, address text)` or `None`.
fn byte_read(value: &[char]) -> R<Option<(Text, i128, Text)>> {
    let value = unwrap(value);
    let field = re(&format!(r"\AM2C_FIELD\s*\(\s*(?P<base>[^,]+),\s*{BYTE}\s*\*\s*,\s*(?P<n>{NUM})\s*\)\Z"));
    if let Some(m) = field.search(&value, 0) {
        let (b, n) = (field.names["base"], field.names["n"]);
        let fb = &value[span(&m, b).0..span(&m, b).1];
        let fnum = &value[span(&m, n).0..span(&m, n).1];
        let base = split_offset(fb)?;
        let offset = base.1 + int0(fnum)?;
        let mut addr = cs("(char *) (");
        addr.extend_from_slice(strip(fb));
        addr.extend(cs(") + "));
        addr.extend_from_slice(fnum);
        return Ok(Some((base.0, offset, addr)));
    }
    let Some(deref) = re(&format!(r"\*\s*\(\s*{BYTE}\s*\*\s*\)\s*")).match_at(&value, 0) else { return Ok(None) };
    let rest = strip(&value[deref[1].unwrap()..]).to_vec();
    if rest.first() == Some(&'(')
        && close(&rest, 0, '(', ')') != Some(rest.len())
        && re(&format!(r"\(\s*{BYTE}\s*\*\s*\)")).match_at(&rest, 0).is_none()
    {
        return Ok(None);
    }
    if !(rest.first() == Some(&'(') || re(&format!(r"\A(?:(?&)?\s*{ID})\Z")).search(&rest, 0).is_some()) {
        return Ok(None);
    }
    let (base, offset) = split_offset(&rest)?;
    Ok(Some((base, offset, unwrap(&rest))))
}

struct Decl {
    start: usize,
    end: usize,
    indent: Text,
    ty: Text,
    off: Text,
}

struct Assign {
    start: usize,
    end: usize,
    value: (usize, usize),
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut sorted = edits.to_vec();
    sorted.sort();
    let mut text = source.to_vec();
    for (a, b, v) in sorted.into_iter().rev() {
        let mut out = slice(&text, 0, a).to_vec();
        out.extend(v);
        out.extend_from_slice(slice_from(&text, b));
        text = out;
    }
    text
}

fn remove_all(text: &[char], sub: &[char]) -> Text {
    if sub.is_empty() {
        return text.to_vec();
    }
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(sub) {
            i += sub.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

fn hex(t: &[char]) -> R<u128> {
    u128::from_str_radix(&t.iter().collect::<String>(), 16).map_err(|_| ())
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name).ok()
}

fn run(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = slice(&clean, sp.0, sp.1).iter().position(|&c| c == '{').map(|p| sp.0 + p) else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(vec![]) };
    let decl_rx = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<type>{BYTE})\s+sp(?P<off>[0-9A-Fa-f]+)\s*;[ \t]*\n"));
    let assign_rx = re_m(r"^[ \t]*sp(?P<off>[0-9A-Fa-f]+)\s*=(?!=)\s*(?P<value>[^;{}\n]+);[ \t]*\n");
    let mut decls: BTreeMap<u128, Decl> = BTreeMap::new();
    for m in finditer(&decl_rx, &clean, opening, end) {
        let g = |k: &str| slice(&clean, span(&m, decl_rx.names[k]).0, span(&m, decl_rx.names[k]).1).to_vec();
        let off = g("off");
        decls.insert(hex(&off)?, Decl { start: m[0].unwrap(), end: m[1].unwrap(), indent: g("indent"), ty: g("type"), off });
    }
    let mut assigns: BTreeMap<u128, Vec<Assign>> = BTreeMap::new();
    for m in finditer(&assign_rx, &clean, opening, end) {
        let off = slice(&clean, span(&m, assign_rx.names["off"]).0, span(&m, assign_rx.names["off"]).1);
        assigns.entry(hex(off)?).or_default().push(Assign {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            value: span(&m, assign_rx.names["value"]),
        });
    }
    let region = slice(&clean, opening, end);
    let alias_rx = re_m(&format!(r"^[ \t]*(?P<t>{ID})\s*=(?!=)\s*(?P<v>[^;{{}}\n]+);[ \t]*\n"));
    for (&first, d0) in &decls {
        let read = match assigns.get(&first) {
            Some(v) if v.len() == 1 => byte_read(slice(source, v[0].value.0, v[0].value.1))?,
            _ => None,
        };
        let Some((base, start, address)) = read else { continue };
        if re(&format!(r"(?&)\s*sp{}\b", esc(&d0.off))).search(region, 0).is_none() {
            continue;
        }
        let mut aliases: Vec<(Text, (usize, usize))> = vec![];
        for temp in finditer(&alias_rx, region, 0, region.len()) {
            let v = &region[span(&temp, alias_rx.names["v"]).0..span(&temp, alias_rx.names["v"]).1];
            if split_offset(v)? == (base.clone(), start) {
                let t = region[span(&temp, alias_rx.names["t"]).0..span(&temp, alias_rx.names["t"]).1].to_vec();
                let sp2 = (opening + temp[0].unwrap(), opening + temp[1].unwrap());
                match aliases.iter_mut().find(|(n, _)| *n == t) {
                    Some(e) => e.1 = sp2,
                    None => aliases.push((t, sp2)),
                }
            }
        }
        let mut runv: Vec<(u128, &Assign)> = vec![(first, &assigns[&first][0])];
        for k in 1..8u128 {
            let off = first + k;
            let (Some(dk), Some(ak)) = (decls.get(&off), assigns.get(&off)) else { break };
            if dk.ty != d0.ty || ak.len() != 1 {
                break;
            }
            let Some(found) = byte_read(slice(source, ak[0].value.0, ak[0].value.1))? else { break };
            let same = found.0 == base && found.1 == start + k as i128;
            let through = aliases.iter().any(|(n, _)| *n == found.0) && found.1 == k as i128;
            if !(same || through) || ak[0].start < runv.last().unwrap().1.end {
                break;
            }
            runv.push((off, &ak[0]));
        }
        if runv.len() < 2 {
            continue;
        }
        let between = slice(&clean, runv[0].1.end, runv.last().unwrap().1.start);
        let plain = re(&format!(r"\A(?:\s*(?:{ID}\s*=(?!=)[^;{{}}()]*)?)\Z"));
        let bad = between.split(|&c| c == ';').any(|p| plain.search(p, 0).is_none() && !strip(p).starts_with(&cs("sp")));
        if bad {
            continue;
        }
        return Ok(rewrite(source, &clean, opening, end, &decls, &runv, &address, &aliases));
    }
    Ok(vec![])
}

fn rewrite(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
    decls: &BTreeMap<u128, Decl>,
    runv: &[(u128, &Assign)],
    address: &[char],
    aliases: &[(Text, (usize, usize))],
) -> Vec<(String, Text)> {
    let first = runv[0].0;
    let whole = cs(&format!("sp{first:X}"));
    let decl = &decls[&first];
    let mut record = decl.indent.clone();
    record.extend(cs("struct { "));
    record.extend_from_slice(&decl.ty);
    record.extend(cs(&format!(" b[{}]; }} ", runv.len())));
    record.extend_from_slice(&whole);
    record.extend(cs(";\n"));
    let r0 = runv[0].1;
    let line = slice(source, r0.start, r0.end);
    let indent = &line[..line.len() - lstrip(line).len()];
    let mut copy = indent.to_vec();
    copy.extend_from_slice(&whole);
    copy.extend(cs(" = *(__typeof__("));
    copy.extend_from_slice(&whole);
    copy.extend(cs(") *) ("));
    copy.extend_from_slice(address);
    copy.extend(cs(");\n"));
    let mut edits: Vec<(usize, usize, Text)> = vec![(decl.start, decl.end, record), (r0.start, r0.end, copy)];
    for (off, _) in &runv[1..] {
        edits.push((decls[off].start, decls[off].end, vec![]));
    }
    for (_, m) in &runv[1..] {
        edits.push((m.start, m.end, vec![]));
    }
    let mut skip: Vec<(usize, usize)> = edits.iter().map(|e| (e.0, e.1)).collect();
    let region = slice(clean, opening, end);
    for (alias, (a, b)) in aliases {
        let mut rest = slice(clean, opening, *a).to_vec();
        rest.extend_from_slice(slice(clean, *b, end));
        for (_, m) in runv {
            rest = remove_all(&rest, slice(clean, m.start, m.end));
        }
        let ea = esc(alias);
        let uses = finditer(&re(&format!(r"\b{ea}\b")), &rest, 0, rest.len()).len();
        let declared = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*?\**[ \t]*\b{ea}[ \t]*;[ \t]*\n")).search(region, 0);
        if let Some(d) = declared {
            if uses == 1 {
                edits.push((*a, *b, vec![]));
                edits.push((opening + d[0].unwrap(), opening + d[1].unwrap(), vec![]));
                skip.push((*a, *b));
                skip.push((opening + d[0].unwrap(), opening + d[1].unwrap()));
            }
        }
    }
    for (k, (off, _)) in runv.iter().enumerate() {
        let word = re(&format!(r"(?P<amp>(?&)\s*)?\bsp{}\b", esc(&decls[off].off)));
        let amp = word.names["amp"];
        for u in finditer(&word, region, 0, region.len()) {
            let (a, b) = (opening + u[0].unwrap(), opening + u[1].unwrap());
            if skip.iter().any(|&(x, y)| x <= a && a < y) {
                continue;
            }
            if u[2 * amp].is_some() && k == 0 {
                let mut t = whole.clone();
                t.extend(cs(".b"));
                edits.push((a, b, t));
            } else {
                let mut t = if u[2 * amp].is_some() { region[span(&u, amp).0..span(&u, amp).1].to_vec() } else { vec![] };
                t.extend_from_slice(&whole);
                t.extend(cs(&format!(".b[{k}]")));
                edits.push((a, b, t));
            }
        }
    }
    vec![(FAMILY.to_string(), apply(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_run_struct_copy.variants" => match variants(&text(a[0]), &text(a[1])) {
            None => Some("ni".into()),
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        },
        _ => None,
    }
}
