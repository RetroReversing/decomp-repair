//! m2c_field_record_view.py: `M2C_FIELD(p, T *, K)` accesses written as members of a record type for `p`.
//! `variants` answers `None` (keep the Python) when an offset is a decimal with leading zeros (Python's `int(x, 0)`
//! raises) or does not fit 128 bits.
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

const FAMILY: &str = "m2c_field_record_view";
const POINTER: i128 = 4;
const MAX_BASES: usize = 8;

fn field_rx() -> Regex {
    rx(&[&cs(r"\bM2C_FIELD\(\s*([A-Za-z_]\w*)\s*,\s*([A-Za-z_]\w*)\s*(\*+)\s*,\s*(-?(?:0x[0-9A-Fa-f]+|\d+))\s*\)")], 0)
}

fn size_of(t: &str) -> Option<i128> {
    Some(match t {
        "s8" | "u8" | "M2C_UNK8" => 1,
        "s16" | "u16" | "M2C_UNK16" => 2,
        "s32" | "u32" | "f32" | "M2C_UNK" | "M2C_UNK32" => 4,
        "s64" | "u64" | "f64" => 8,
        _ => return None,
    })
}

/// `int(text, 0)` for the shapes FIELD matches; `None` when Python would raise (or the value is huge).
fn int0(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    let (neg, body) = match s.strip_prefix('-') { Some(r) => (true, r), None => (false, s.as_str()) };
    let v = if let Some(h) = body.strip_prefix("0x") {
        i128::from_str_radix(h, 16).ok()?
    } else {
        if body.len() > 1 && body.starts_with('0') && body.chars().any(|c| c != '0') { return None; }
        body.parse::<i128>().ok()?
    };
    Some(if neg { -v } else { v })
}

fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn definition(source: &[char], name: &[char]) -> Option<usize> {
    let r = rx(&[&cs(r"^[^\n#;]*\b"), &escape(name), &cs(r"\s*\([^;{}]*\)\s*\{")], MULTILINE);
    r.search(source, 0).map(|c| c[0].unwrap())
}

type Layout = Vec<(String, Vec<(i128, (String, i128))>)>;

fn layouts(body: &[char]) -> Option<Layout> {
    let mut seen: Vec<(String, Vec<(i128, (String, i128))>)> = vec![];
    let mut refused: Vec<String> = vec![];
    for c in field_rx().find_all(body) {
        let base: String = g(body, &c, 1).iter().collect();
        let typ: String = g(body, &c, 2).iter().collect();
        let stars = g(body, &c, 3).len();
        let offset = int0(g(body, &c, 4))?;
        let (member, size) = if stars > 1 { ("void *".to_string(), Some(POINTER)) } else { (typ.clone(), size_of(&typ)) };
        let idx = match seen.iter().position(|(b, _)| *b == base) {
            Some(i) => i,
            None => { seen.push((base.clone(), vec![])); seen.len() - 1 }
        };
        let bad = match size {
            None => true,
            Some(sz) => {
                if offset < 0 || offset % sz != 0 { true } else {
                    let fields = &mut seen[idx].1;
                    match fields.iter().find(|(o, _)| *o == offset) {
                        Some((_, v)) => *v != (member.clone(), sz),
                        None => { fields.push((offset, (member.clone(), sz))); false }
                    }
                }
            }
        };
        if bad && !refused.contains(&base) { refused.push(base); }
    }
    let mut out = vec![];
    for (base, mut fields) in seen {
        fields.sort_by_key(|f| f.0);
        let ok = fields.windows(2).all(|w| w[0].0 + (w[0].1).1 <= w[1].0);
        if !refused.contains(&base) && ok { out.push((base, fields)); }
    }
    Some(out)
}

fn record(tag: &str, fields: &[(i128, (String, i128))]) -> String {
    let mut lines = vec![];
    let mut at = 0i128;
    for (offset, (member, size)) in fields {
        if *offset > at { lines.push(format!("    char pad{:X}[0x{:X}];", at, offset - at)); }
        let space = if member.ends_with('*') { "" } else { " " };
        lines.push(format!("    {member}{space}m{:X};", offset));
        at = offset + size;
    }
    format!("typedef struct {{\n{}\n}} {tag};\n", lines.join("\n"))
}

fn members(body: &[char], base: &str, tag: &str) -> Option<Vec<char>> {
    let mut out = vec![];
    let mut last = 0;
    for c in field_rx().find_all(body) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        out.extend_from_slice(&body[last..s]);
        if g(body, &c, 1).iter().collect::<String>() == base {
            let off = int0(g(body, &c, 4))?;
            out.extend(format!("((({tag} *) {base})->m{:X})", off).chars());
        } else {
            out.extend_from_slice(&body[s..e]);
        }
        last = e;
    }
    out.extend_from_slice(&body[last..]);
    Some(out)
}

fn child(source: &[char], name: &str, start: usize, bases: &[&(String, Vec<(i128, (String, i128))>)]) -> Option<Option<Vec<char>>> {
    let mut body: Vec<char> = source[start..].to_vec();
    let mut records = String::new();
    for (base, fields) in bases {
        let tag = format!("Rec_{name}_{base}");
        let r = rx(&[&cs(r"\b"), &escape(&cs(&tag)), &cs(r"\b")], 0);
        if r.search(source, 0).is_some() { return Some(None); }
        records.push_str(&record(&tag, fields));
        body = members(&body, base, &tag)?;
    }
    let mut out: Vec<char> = source[..start].to_vec();
    out.extend(records.chars());
    out.push('\n');
    out.extend(body);
    Some(Some(out))
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let start = match definition(source, name) { Some(s) => s, None => return Some(vec![]) };
    if !source.windows(10).any(|w| w.iter().collect::<String>() == "M2C_FIELD(") { return Some(vec![]); }
    let lay = layouts(&source[start..])?;
    if lay.is_empty() { return Some(vec![]); }
    let nm: String = name.iter().collect();
    let mut choices: Vec<Vec<&(String, Vec<(i128, (String, i128))>)>> = vec![lay.iter().collect()];
    if lay.len() > 1 {
        for l in lay.iter().take(MAX_BASES) { choices.push(vec![l]); }
    }
    let mut out = vec![];
    for bases in &choices {
        if let Some(c) = child(source, &nm, start, bases)? {
            if c != source { out.push((FAMILY.to_string(), c)); }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_field_record_view.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
