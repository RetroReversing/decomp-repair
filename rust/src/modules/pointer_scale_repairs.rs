//! pointer_scale_repairs.py: byte steps m2c wrote on typed pointers, which C scales a second time.
//! `None` (`ni`): a number Python's `int(x, 0)` rejects (decimal with leading zeros) or beyond 128 bits.
use super::csource::{blank, find};
use super::default_alias_label_reset::int0;
use super::pattern_repairs::{close, finditer, re, re_m, slice, span};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};
use crate::pyre::DOTALL;
use crate::unicode::isalnum;

type Text = Vec<char>;

const FAMILY: &str = "pointer_byte_step";
const IDENT: &str = r"[A-Za-z_]\w*";

fn size_of(t: &str) -> Option<i128> {
    Some(match t {
        "s32" | "u32" | "f32" | "M2C_UNK" | "M2C_UNK32" | "int" | "void *" => 4,
        "s16" | "u16" | "M2C_UNK16" => 2,
        "f64" | "s64" | "u64" => 8,
        _ => return None,
    })
}

fn s(t: &[char]) -> String { t.iter().collect() }

/// `immediates(asm)`: the byte immediates of `addiu`-style lines. `None`: Python raises.
pub fn immediates(asm: &[char]) -> Option<Vec<i128>> {
    let r = re_m(r"\b(?:addiu|daddiu|addi)\s+\$\w+\s*,\s*\$\w+\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))\s*$");
    let mut out: Vec<i128> = vec![];
    for m in finditer(&r, asm, 0, asm.len()) {
        let v = int0(grp(asm, &m, 1).unwrap())?;
        if !out.contains(&v) { out.push(v); }
    }
    Some(out)
}

fn set_pointer(pointers: &mut Vec<(Text, i128)>, ty: &[char], stars: usize, name: &[char], overwrite: bool) {
    let mut pointee = s(ty);
    for _ in 1..stars { pointee.push_str(" *"); }
    let size = match size_of(&pointee) {
        Some(sz) => sz,
        None if overwrite && pointee.ends_with('*') => 4,
        None => return,
    };
    if let Some(e) = pointers.iter_mut().find(|e| e.0 == name) {
        if overwrite { e.1 = size; }
    } else {
        pointers.push((name.to_vec(), size));
    }
}

/// `_operand(text)`.
fn operand(text: &[char]) -> bool {
    let named = re(IDENT).match_at(text, 0);
    let at = named.as_ref().map_or(0, |n| n[1].unwrap());
    if named.is_some() && at == text.len() { return true; }
    text.get(at) == Some(&'(') && close(text, at, '(', ')') == Some(text.len())
}

/// `edits(source, name, asm)`: `(start, end, replacement)` sites.
pub fn edits(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(usize, usize, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() { return Some(vec![]); }
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let end = match close(&clean, opening, '{', '}') { Some(e) if e != 0 => e, _ => return Some(vec![]) };
    let body = &clean[opening..end];
    let found = immediates(asm)?;
    let step_asm = re_m(r"\b(?:addiu|daddiu|addi)\s+(\$\w+)\s*,\s*\1\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))\s*$");
    let mut stepped: Vec<i128> = vec![];
    for m in finditer(&step_asm, asm, 0, asm.len()) {
        let v = int0(grp(asm, &m, 2).unwrap())?;
        if !stepped.contains(&v) { stepped.push(v); }
    }
    let mut pointers: Vec<(Text, i128)> = vec![];
    let decl = re_m(&format!(r"^[ \t]*(?:const\s+)?({IDENT})\s*(\*+)\s*({IDENT})\s*;"));
    for m in finditer(&decl, body, 0, body.len()) {
        let st = span(&m, 2);
        set_pointer(&mut pointers, grp(body, &m, 1).unwrap(), st.1 - st.0, grp(body, &m, 3).unwrap(), true);
    }
    let region = slice(&clean, sp.0, sp.1);
    let sig_re = re(&format!(r"\b{}\s*\(([^)]*)\)\s*\{{", s(&escape(name))));
    let sig: Text = match sig_re.search(region, 0) { Some(m) => grp(region, &m, 1).unwrap().to_vec(), None => vec![] };
    let param = re(&format!(r"(?:^|,)\s*(?:const\s+)?({IDENT})\s*(\*+)\s*({IDENT})\s*(?=,|$)"));
    for m in finditer(&param, &sig, 0, sig.len()) {
        let st = span(&m, 2);
        set_pointer(&mut pointers, grp(&sig, &m, 1).unwrap(), st.1 - st.0, grp(&sig, &m, 3).unwrap(), false);
    }
    let mut outside: Text = clean[..sp.0.min(clean.len())].to_vec();
    outside.extend_from_slice(&clean[sp.1.min(clean.len())..]);
    let ext = re_m(&format!(r"^[ \t]*extern\s+(?:const\s+)?({IDENT})\s*(\*+)\s*({IDENT})\s*;"));
    for m in finditer(&ext, &outside, 0, outside.len()) {
        let st = span(&m, 2);
        set_pointer(&mut pointers, grp(&outside, &m, 1).unwrap(), st.1 - st.0, grp(&outside, &m, 3).unwrap(), false);
    }
    let mut result: Vec<(usize, usize, Text)> = vec![];
    for (local, size) in &pointers {
        let ls = s(local);
        let step = re(&format!(r"\b{ls}\s*([-+])=\s*(0x[0-9a-fA-F]+|\d+)\s*;"));
        for m in finditer(&step, body, 0, body.len()) {
            let n = int0(grp(body, &m, 2).unwrap())?;
            if n % size != 0 || n == 0 || !found.contains(&n) || stepped.contains(&(n * size)) || (found.contains(&(n * size)) && !stepped.contains(&n)) { continue; }
            let (a, b) = span(&m, 2);
            result.push((opening + a, opening + b, cs(&(n / size).to_string())));
        }
        let usage = re(&format!(r"(?<![\w.>)])\b{ls}\s*\+\s*(0x[0-9a-fA-F]+|\d+)\b"));
        for m in finditer(&usage, body, 0, body.len()) {
            let n = int0(grp(body, &m, 1).unwrap())?;
            if !found.contains(&n) || found.contains(&(n * size)) { continue; }
            let at = opening + span(&m, 0).0;
            result.push((at, at, cs("(s8 *) ")));
        }
    }
    let star = re(r"\*\s*\(");
    let term_re = format!(r"\s*\((.+?)\s*\*\s*(0x[0-9a-fA-F]+|\d+)\s*\)\s*\+\s*&\s*({IDENT})\s*");
    for u in finditer(&star, body, 0, body.len()) {
        let (us, ue) = span(&u, 0);
        let before = super::pattern_repairs::rstrip(&body[..us]).last().copied();
        if let Some(c) = before { if isalnum(c) || c == '_' || c == ')' || c == ']' { continue; } }
        let opened = ue - 1;
        let closed = match close(body, opened, '(', ')') { Some(c) if c != 0 => c, _ => continue };
        let start = opened + 1;
        let inner = slice(body, start, closed - 1);
        let Some(term) = fullmatch(&[&cs(&term_re)], DOTALL, inner) else { continue };
        if !operand(grp(inner, &term, 1).unwrap()) { continue; }
        let d = grp(inner, &term, 3).unwrap();
        let declared = re_m(&format!(r"^[ \t]*extern\s+({IDENT})\s+{}\s*;", s(d))).search(&outside, 0);
        let size = declared.and_then(|m| size_of(&s(grp(&outside, &m, 1).unwrap())));
        let k = int0(grp(inner, &term, 2).unwrap())?;
        let Some(size) = size else { continue };
        if k % size != 0 { continue; }
        let (ia, ib) = span(&term, 1);
        let original = slice(source, opening + start + ia, opening + start + ib);
        let mut index: Text = original.to_vec();
        if k != size { index.extend(cs(&format!(" * {}", k / size))); }
        let mut rep = cs("(&");
        rep.extend_from_slice(d);
        rep.extend(cs(")["));
        rep.extend_from_slice(&index);
        rep.push(']');
        result.push((opening + us, opening + closed, rep));
    }
    Some(result)
}

/// `variants(source, name, asm)`: one child per site, at most six.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let e = edits(source, name, asm)?;
    Some(e.into_iter().take(6).map(|(a, b, t)| {
        let mut o: Text = slice(source, 0, a).to_vec();
        o.extend_from_slice(&t);
        o.extend_from_slice(super::pattern_repairs::slice_from(source, b));
        (cs(FAMILY), o)
    }).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_scale_repairs.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)])))),
        _ => None,
    }
}
