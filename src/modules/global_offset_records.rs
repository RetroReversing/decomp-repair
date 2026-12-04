//! global_offset_records.py: m2c's byte offsets off one global written as the record array the game declared there.
//! `variants` answers `None` (keep the Python) where Python raises (`int('010', 0)` on a number with leading zeros) or a
//! number is beyond 2**100 (the twin's arithmetic is 128-bit).
use super::csource::sub;
use super::wave3_i_util::*;
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE, DOTALL};

const NUMBER: &str = r"(?:0x[0-9A-Fa-f]+|\d+)";
const BYTES: &str = r"(?:\(\s*(?:char|s8|u8)\s*\*\s*\)\s*)";
const TAG: &str = "OffsetRow";
const SIZES: [(&str, i128); 12] = [("s8", 1), ("u8", 1), ("s16", 2), ("u16", 2), ("s32", 4), ("u32", 4), ("f32", 4), ("s64", 8), ("u64", 8), ("f64", 8), ("M2C_UNK", 4), ("M2C_UNK8", 1)];
const SIZES2: [(&str, i128); 2] = [("M2C_UNK16", 2), ("M2C_UNK32", 4)];
const POINTER: i128 = 4;

fn size_of(t: &[char]) -> Option<i128> {
    SIZES.iter().chain(SIZES2.iter()).find(|(n, _)| cs(n).as_slice() == t).map(|(_, s)| *s)
}

/// `int(text, 0)` of a `-?NUMBER`; `None` when Python raises or the value is beyond 2**100.
fn num(t: &[char]) -> Option<i128> {
    let (neg, body) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    let v = int0(body)?;
    if v > 1u128 << 100 { return None; }
    Some(if neg { -(v as i128) } else { v as i128 })
}

fn definition(source: &[char], name: &[char]) -> Option<usize> {
    let r = rx(&[&cs(r"^[^\n#;]*\b"), &escape(name), &cs(r"\s*\([^;{}]*\)\s*\{")], MULTILINE);
    r.search(source, 0).map(|c| c[0].unwrap())
}

/// `_closing(text, start)`: the index where the depth counted from `start` returns to 0 (tested at every character).
fn closing(text: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    for at in start..text.len() {
        depth += match text[at] { '(' => 1, ')' => -1, _ => 0 };
        if depth == 0 { return Some(at); }
    }
    None
}

struct Indexed { start: usize, end: usize, base: i128, index: Text, stride: i128 }

/// `_indexed`: `Some(None)` is Python's `None`; `None` is left to Python.
fn indexed(body: &[char], symbol: &[char]) -> Option<Option<Vec<Indexed>>> {
    let head = rx(&[&cs(r"\*\(\s*"), &cs(BYTES), &cs(r"&\s*"), symbol, &cs(&format!(r"\s*\+\s*({NUMBER})\s*\+\s*\("))], 0);
    let product_rx = re(&format!(r"(?:(.+?)\s*\*\s*({NUMBER}))\Z"), DOTALL);
    let mut found = vec![];
    for m in head.find_all(body) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let outer = closing(body, ms + 1);
        let inner = closing(body, me - 1);
        let (Some(outer), Some(inner)) = (outer, inner) else { return Some(None) };
        if !strip(sl(body, inner + 1, outer)).is_empty() { return Some(None); }
        let text = strip(sl(body, me, inner));
        let Some(p) = product_rx.match_at(text, 0) else { return Some(None) };
        let mut index = strip(g(text, &p, 1)).to_vec();
        if index.first() == Some(&'(') && closing(&index, 0) == Some(index.len() - 1) {
            index = strip(&index[1..index.len() - 1]).to_vec();
        }
        found.push(Indexed { start: ms, end: outer + 1, base: num(g(body, &m, 1))?, index, stride: num(g(text, &p, 2))? });
    }
    Some(Some(found))
}

type Members = Vec<(i128, (Text, i128))>;
struct Plan { base: i128, stride: i128, members: Members, edits: Vec<(usize, usize, Text)>, aliases: Vec<Text> }

/// Python's `format(v, 'X')`: a minus sign, not two's complement.
fn hexs(v: i128) -> String { if v < 0 { format!("-{:X}", -v) } else { format!("{:X}", v) } }

fn plan(source: &[char], name: &[char], symbol: &[char]) -> Option<Option<Plan>> {
    let start = definition(source, name).unwrap();
    let body = from(source, start);
    let alias_rx = rx(&[&cs(r"^[ \t]*([A-Za-z_]\w*)\s*=\s*"), &cs(BYTES), &cs(r"&\s*"), symbol, &cs(&format!(r"\s*\+\s*({NUMBER})\s*;[ \t]*\n"))], MULTILINE);
    let mut aliases: Vec<(Text, (i128, (usize, usize)))> = vec![];
    for m in alias_rx.find_all(body) {
        let k = g(body, &m, 1).to_vec();
        let v = (num(g(body, &m, 2))?, (m[0].unwrap(), m[1].unwrap()));
        match aliases.iter().position(|(n, _)| *n == k) { Some(i) => aliases[i].1 = v, None => aliases.push((k, v)) }
    }
    let alt: Text = if aliases.is_empty() { cs("(?!)") } else {
        let mut o = vec![];
        for (i, (a, _)) in aliases.iter().enumerate() { if i > 0 { o.push('|'); } o.extend(escape(a)); }
        o
    };
    let field = rx(&[&cs(r"\bM2C_FIELD\(\s*(&\s*"), symbol, &cs(r"\b|(?:"), &alt, &cs(&format!(r")\b)\s*,\s*([A-Za-z_]\w*)\s*(\*+)\s*,\s*(-?{NUMBER})\s*\)"))], 0);
    let mut scalar: Vec<(usize, usize, i128, Text, i128)> = vec![];
    for m in field.find_all(body) {
        let (member, size) = if g(body, &m, 3).len() > 1 { (cs("void *"), Some(POINTER)) } else { (g(body, &m, 2).to_vec(), size_of(g(body, &m, 2))) };
        let Some(size) = size else { return Some(None) };
        let root = aliases.iter().find(|(n, _)| n == g(body, &m, 1)).map_or(0, |(_, (o, _))| *o);
        scalar.push((m[0].unwrap(), m[1].unwrap(), num(g(body, &m, 4))? + root, member, size));
    }
    let Some(idx) = indexed(body, symbol)? else { return Some(None) };
    let mut pairs: Vec<(i128, i128)> = vec![];
    for i in &idx { if !pairs.contains(&(i.base, i.stride)) { pairs.push((i.base, i.stride)); } }
    if scalar.len() < 3 || pairs.len() > 1 { return Some(None); }
    let (base, stride) = if let Some(f) = idx.first() { (f.base, f.stride) } else { (scalar.iter().map(|s| s.2).min().unwrap(), 0) };
    let mut members: Members = vec![];
    for (_, _, offset, member, size) in &scalar {
        if *offset < base { return Some(None); }
        let inside = if stride != 0 { (offset - base) % stride } else { offset - base };
        if inside % size != 0 || (stride != 0 && inside + size > stride) { return Some(None); }
        match members.iter().find(|(k, _)| *k == inside) {
            Some((_, v)) => if *v != (member.clone(), *size) { return Some(None); },
            None => members.push((inside, (member.clone(), *size))),
        }
    }
    members.sort_by_key(|m| m.0);
    if members.windows(2).any(|w| w[0].0 + (w[0].1).1 > w[1].0) { return Some(None); }
    if !idx.is_empty() && !members.iter().any(|m| m.0 == 0) { return Some(None); }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for (a, b, offset, _, _) in &scalar {
        let (row, col) = if stride != 0 { ((offset - base) / stride, (offset - base) % stride) } else { (0, offset - base) };
        edits.push((*a, *b, cs(&format!("{{rows}}[{row}].m{}", hexs(col)))));
    }
    for i in &idx { edits.push((i.start, i.end, cat(&[&cs("{rows}["), &i.index, &cs("].m0")]))); }
    for (_, (_, (a, b))) in &aliases { edits.push((*a, *b, vec![])); }
    Some(Some(Plan { base, stride, members, edits, aliases: aliases.into_iter().map(|a| a.0).collect() }))
}

fn record(members: &Members, stride: i128) -> Text {
    let (mut lines, mut at) = (vec![], 0i128);
    for (offset, (member, size)) in members {
        if *offset > at { lines.push(format!("    char pad{}[0x{}];", hexs(at), hexs(offset - at))); }
        let space = if member.last() == Some(&'*') { "" } else { " " };
        lines.push(format!("    {}{}m{};", member.iter().collect::<String>(), space, hexs(*offset)));
        at = offset + size;
    }
    if stride != 0 && stride > at { lines.push(format!("    char pad{}[0x{}];", hexs(at), hexs(stride - at))); }
    cs(&format!("typedef struct {{\n{}\n}} {TAG};\n", lines.join("\n")))
}

fn word(name: &[char]) -> Regex { rx(&[&cs(r"\b"), &escape(name), &cs(r"\b")], 0) }

fn apply(source: &[char], name: &[char], symbol: &[char], plan: &Plan, rows: &[char]) -> Option<(Text, Text)> {
    let start = definition(source, name).unwrap();
    let (head, mut body) = (sl(source, 0, start).to_vec(), from(source, start).to_vec());
    let mut edits = plan.edits.clone();
    edits.sort();
    if edits.windows(2).any(|w| w[0].1 > w[1].0) { return None; }
    for (a, b, t) in edits.iter().rev() { body = cat(&[sl(&body, 0, *a), t, from(&body, *b)]); }
    for alias in &plan.aliases {
        let r = rx(&[&cs(r"^[ \t]*(?:void|char|s8|u8|s16|u16|s32|M2C_UNK\d*)\s*\*\s*"), &escape(alias), &cs(r"\s*;[ \t]*\n")], MULTILINE);
        body = sub(&r, &body, &[]);
        if word(alias).search(&body, 0).is_some() { return None; }
    }
    if word(symbol).search(&body, 0).is_some() { return None; }
    let ext = rx(&[&cs(r"^[ \t]*extern\s+[\w \t]+?[\s*]"), &escape(symbol), &cs(r"\s*(?:\[[^\]\n]*\])?\s*;[ \t]*\n")], MULTILINE);
    let head = sub(&ext, &head, &[]);
    if word(symbol).search(&head, 0).is_some() { return None; }
    // `{rows}` replaced everywhere in the body, as `str.replace`
    let pat = cs("{rows}");
    let mut out = vec![];
    let mut i = 0;
    while i < body.len() {
        if body[i..].starts_with(&pat) { out.extend_from_slice(rows); i += pat.len(); } else { out.push(body[i]); i += 1; }
    }
    Some((head, out))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(start) = definition(source, name) else { return Some(vec![]) };
    let both = cat(&[source, header]);
    if find_sub(source, &cs("M2C_FIELD(")).is_none() || word(&cs(TAG)).search(&both, 0).is_some() { return Some(vec![]); }
    let body = from(source, start);
    let sym_rx = re(&format!(r"{BYTES}&\s*([A-Za-z_]\w*)\s*\+"), 0);
    let mut symbols: Vec<Text> = vec![];
    for m in sym_rx.find_all(body) {
        let s = g(body, &m, 1).to_vec();
        if !symbols.contains(&s) { symbols.push(s); }
    }
    let address = re(r"(?:D_([0-9A-F]{8}))\Z", 0);
    let row_digit = re(r"\{rows\}\[\d+\]", 0);
    let mut out = vec![];
    for symbol in symbols.iter().take(4) {
        let Some(plan) = plan(source, name, symbol)? else { continue };
        let rec = record(&plan.members, plan.stride);
        let base = plan.base;
        if let Some(a) = address.match_at(symbol, 0) {
            if base != 0 {
                let hexv = u128::from_str_radix(&g(symbol, &a, 1).iter().collect::<String>(), 16).unwrap() as i128 + base;
                let rows = cs(&format!("D_{:08X}", hexv));
                if word(&rows).search(&both, 0).is_none() {
                    if let Some((h, b)) = apply(source, name, symbol, &plan, &rows) {
                        out.push((cs("global_offset_records"), cat(&[&h, &rec, &cs(&format!("extern {TAG} ")), &rows, &cs("[];\n\n"), &b])));
                    }
                }
            }
        }
        if word(symbol).search(header, 0).is_none() {
            let mut count: i128 = 0;
            for (_, _, t) in &plan.edits {
                if row_digit.match_at(t, 0).is_some() {
                    let close = find_ch(t, ']', 0, usize::MAX) as usize;
                    let digits: String = t[len_of_rows()..close].iter().collect();
                    count = count.max(digits.parse::<u128>().ok().filter(|v| *v < 1u128 << 100)? as i128 + 1);
                }
            }
            if count == 0 { count = 1; }
            if plan.stride != 0 { count = 0; }
            let pad = if base != 0 { format!("    char pad[0x{}];\n", hexs(base)) } else { String::new() };
            let whole = cs(&format!("typedef struct {{\n{pad}    {TAG} rows[{count}];\n}} {TAG}Table;\n"));
            let sname = cat(&[symbol, &cs(".rows")]);
            if let Some((h, b)) = apply(source, name, symbol, &plan, &sname) {
                out.push((cs("global_offset_records"), cat(&[&h, &rec, &whole, &cs(&format!("extern {TAG}Table ")), symbol, &cs(";\n\n"), &b])));
            }
        }
    }
    Some(out)
}

fn len_of_rows() -> usize { "{rows}[".len() }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_offset_records.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
