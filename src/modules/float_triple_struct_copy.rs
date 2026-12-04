//! float_triple_struct_copy.py: three consecutive f32 member copies written as one F32x3 struct assignment.
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;

const FAMILY: &str = "float_triple_struct_copy";
const LIMIT: usize = 12;
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const TYPEDEF: &str = "typedef struct { f32 x, y, z; } F32x3;\n";

/// (kind, base), offset, address text.
type Cell = ((&'static str, Vec<char>), u128, Vec<char>);

/// `_cell(text)`; `Err`: the Python raises (`int('010', 0)`) so the caller keeps the Python.
fn cell(text: &[char]) -> Result<Option<Cell>, ()> {
    let t = strip(text);
    let raw = format!(
        r"\(?\s*\*\s*\(\s*f32\s*\*\s*\)\s*\(\s*\(\s*(?:char|u8|s8)\s*\*\s*\)\s*\(?\s*({ID})\s*\)?\s*(?:\+\s*({NUM})\s*)?\)\s*\)?");
    let field = format!(r"M2C_FIELD\(\s*({ID})\s*,\s*f32\s*\*\s*,\s*({NUM})\s*\)");
    for pat in [raw, field] {
        if let Some(f) = fullmatch(&[&cs(&pat)], 0, t) {
            let base = grp(t, &f, 1).unwrap().to_vec();
            let off = match grp(t, &f, 2) { Some(o) => int0(o).map_err(|_| ())?.ok_or(())?, None => 0 };
            let b: String = base.iter().collect();
            return Ok(Some((("raw", base), off, cs(&format!("((char *)({b}) + 0x{off:X})")))));
        }
    }
    if let Some(f) = fullmatch(&[&cs(&format!(r"({ID})\.sp([0-9A-Fa-f]+)"))], 0, t) {
        let off = u128::from_str_radix(&grp(t, &f, 2).unwrap().iter().collect::<String>(), 16).map_err(|_| ())?;
        return Ok(Some((("sp", grp(t, &f, 1).unwrap().to_vec()), off, join(&[&cs("&"), t]))));
    }
    if let Some(f) = fullmatch(&[&cs(&format!(r"({ID}(?:\.{ID})?)\s*\[\s*(\d)\s*\]"))], 0, t) {
        let idx = grp(t, &f, 2).unwrap()[0].to_digit(10).ok_or(())? as u128;
        return Ok(Some((("el", grp(t, &f, 1).unwrap().to_vec()), 4 * idx, join(&[&cs("&"), t]))));
    }
    Ok(None)
}

type Parts = (Vec<char>, Cell, Cell);

fn assignment(line: &[char]) -> Result<Option<Parts>, ()> {
    let pat = r"([ \t]*)([^=;{}]+?)\s*=\s*(?:\(\s*f32\s*\)\s*)?([^=;{}]+?)\s*;[ \t]*$";
    let Some(f) = fullmatch(&[&cs(pat)], 0, line) else { return Ok(None) };
    let lhs = cell(grp(line, &f, 2).unwrap())?;
    let rhs = cell(grp(line, &f, 3).unwrap())?;
    match (lhs, rhs) {
        (Some(l), Some(r)) => Ok(Some((grp(line, &f, 1).unwrap().to_vec(), l, r))),
        _ => Ok(None),
    }
}

fn consecutive(p: &[Parts]) -> bool {
    for side in 0..2 {
        let get = |x: &Parts| if side == 0 { x.1.clone() } else { x.2.clone() };
        let first = get(&p[0]);
        for k in 1..3u128 {
            let c = get(&p[k as usize]);
            if c.0 != first.0 || c.1 != first.1 + 4 * k { return false; }
        }
    }
    true
}

type Copy = (usize, Vec<char>, bool);

fn copies(lines: &[&[char]]) -> Result<Vec<Copy>, ()> {
    let (mut found, mut i) = (vec![], 0);
    while i + 2 < lines.len() {
        let parts = [assignment(lines[i])?, assignment(lines[i + 1])?, assignment(lines[i + 2])?];
        if let [Some(a), Some(b), Some(c)] = parts.clone() {
            if consecutive(&[a.clone(), b, c]) {
                let (indent, lhs, rhs) = a;
                if lhs.0 != rhs.0 || lhs.1 != rhs.1 {
                    let member = lhs.0 .0 == "raw" || rhs.0 .0 == "raw";
                    found.push((i, join(&[&indent, &cs("*(F32x3 *)"), &lhs.2, &cs(" = *(F32x3 *)"), &rhs.2, &cs(";")]), member));
                    i += 3;
                    continue;
                }
            }
        }
        i += 1;
    }
    Ok(found)
}

fn apply(lines: &[&[char]], chosen: &[Copy]) -> Vec<Vec<char>> {
    let mut out: Vec<Vec<char>> = lines.iter().map(|l| l.to_vec()).collect();
    let mut order: Vec<&Copy> = chosen.iter().collect();
    order.sort_by(|a, b| b.0.cmp(&a.0));
    for (i, text, _) in order { out.splice(*i..*i + 3, [text.clone()]); }
    out
}

fn with_record(source: &[char], name: &[char], original: &[char]) -> Vec<char> {
    if rx(&[&cs(r"\bF32x3\b")], 0).search(original, 0).is_some() { return source.to_vec(); }
    let at = if name.is_empty() { 0 } else {
        rx(&[&cs(r"^[^\n;{}]*\b"), &escape(name), &cs(r"\s*\(")], MULTILINE).search(source, 0).map_or(0, |f| f[0].unwrap())
    };
    join(&[&source[..at], &cs(TYPEDEF), &source[at..]])
}

/// `variants(source, name)`. `None`: an offset the Python's `int(text, 0)` rejects (it raises).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let lines: Vec<&[char]> = source.split(|&c| c == '\n').collect();
    let cp = copies(&lines).ok()?;
    if cp.is_empty() { return Some(vec![]); }
    let members: Vec<Copy> = cp.iter().filter(|c| c.2).cloned().collect();
    let frame: Vec<Copy> = cp.iter().filter(|c| !c.2).cloned().collect();
    let mut sets = vec![cp.clone(), members, frame];
    sets.extend(cp.iter().map(|c| vec![c.clone()]));
    let (mut result, mut seen): (Vec<(Vec<char>, Vec<char>)>, Vec<Vec<char>>) = (vec![], vec![]);
    for chosen in sets {
        let joined = apply(&lines, &chosen).join(&'\n');
        let text = with_record(&joined, name, source);
        if !chosen.is_empty() && !seen.contains(&text) {
            seen.push(text.clone());
            result.push((cs(FAMILY), text));
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_triple_struct_copy.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
