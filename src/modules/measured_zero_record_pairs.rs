//! measured_zero_record_pairs.py: paired 64-bit zero assignments in a measured KMC initializer.
//! `resolve` is the Python keyword-only callback (name -> address or None); here a closure. `None` for `resolve` answers `[]`.
//! Domain: a numeric literal that Python's `int(..., 0)` rejects (a decimal with a leading zero) or one past 2^100 makes
//! `variants` answer `None` (keep the Python) when it is reached.
use super::csource::grp;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, Edit};
use super::wave3_m_util::int0;
use super::wave5_l_util::{esc, rows, Text};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "measured_zero_record_pairs";
type Row = (Text, Text, Text);

fn normal(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut word = false;
    for &c in t {
        if py_isspace(c) {
            word = false;
            continue;
        }
        if !word && !out.is_empty() {
            out.push(' ');
        }
        out.push(c);
        word = true;
    }
    out
}

fn joined(rows: &[Row], side: usize) -> Text {
    let parts: Vec<Text> = rows
        .iter()
        .filter_map(|r| {
            let t = if side == 0 { &r.1 } else { &r.2 };
            (!t.is_empty()).then(|| normal(t))
        })
        .collect();
    let mut out = vec![];
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(p);
    }
    out
}

fn contains(t: &[char], needle: &[char]) -> bool {
    super::wave3_m_util::find_sub(t, needle, 0).is_some()
}

/// `int(text, 0)`; `Err` outside the domain (Python raises, or the value passes 2^100).
fn int_lit(t: &[char]) -> Result<i128, ()> {
    match int0(t) {
        Ok(Some(v)) if v <= 1u128 << 100 => Ok(v as i128),
        _ => Err(()),
    }
}

fn hex_lit(t: &[char]) -> Result<i128, ()> {
    let s: String = t.iter().collect();
    match i128::from_str_radix(&s, 16) {
        Ok(v) if v <= 1i128 << 100 => Ok(v),
        _ => Err(()),
    }
}

/// `variants(source, name, header, rows, *, resolve=None)`; `None`: see the domain note at the top.
pub fn variants(
    source: &[char],
    name: &[char],
    _header: &[char],
    rows: &[Row],
    resolve: Option<&dyn Fn(&[char]) -> Option<i128>>,
) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(resolve) = resolve else { return none };
    let target = joined(rows, 0);
    let candidate = joined(rows, 1);
    let pair_re = re(&format!(
        r"lui \$at, %hi\(({IDENT})\)\nsw \$a0, %lo\(\1\)\(\$at\)\nlui \$at, %hi\(({IDENT})\)\nsw \$a1, %lo\(\2\)\(\$at\)"
    ));
    let Some(pair) = pair_re.search(&target, 0) else { return none };
    let zeros = cs("move $a0, $zero\nmove $a1, $zero");
    if !contains(&target, &zeros) || contains(&candidate, &zeros) {
        return none;
    }
    let (first, second) = (resolve(grp(&target, &pair, 1).unwrap()), resolve(grp(&target, &pair, 2).unwrap()));
    let Some(first) = first else { return none };
    if first % 8 != 0 || second != Some(first + 4) {
        return none;
    }
    let object_pair = re(r"sw \$a0, (0x[0-9a-fA-F]+|[0-9]+)\(\$v0\)\nsw \$a1, (0x[0-9a-fA-F]+|[0-9]+)\(\$v0\)");
    let mut offsets: Vec<i128> = vec![];
    for m in object_pair.find_all(&target) {
        let next = int_lit(grp(&target, &m, 2).unwrap()).ok()?;
        let off = int_lit(grp(&target, &m, 1).unwrap()).ok()?;
        if next == off + 4 && off % 8 == 0 {
            offsets.push(off);
        }
    }
    let mut distinct = offsets.clone();
    distinct.sort();
    distinct.dedup();
    if offsets.len() != 2 || distinct.len() != 2 {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let body = part.body();
    let global_stores = re(&format!(
        r"M2C_FIELD\(\s*&\s*({IDENT})\s*,\s*s32\s*\*\s*,\s*(0x[0-9a-fA-F]+|[0-9]+)\s*\)\s*=\s*0\s*;\s*M2C_FIELD\(\s*&\s*\1\s*,\s*s32\s*\*\s*,\s*(0x[0-9a-fA-F]+|[0-9]+)\s*\)\s*=\s*0\s*;"
    ));
    let mut globals: Vec<Vec<Option<usize>>> = vec![];
    for m in global_stores.find_all(body) {
        let Some(b) = resolve(grp(body, &m, 1).unwrap()) else { continue };
        let off = int_lit(grp(body, &m, 2).unwrap()).ok()?;
        if b + off != first {
            continue;
        }
        let nx = int_lit(grp(body, &m, 3).unwrap()).ok()?;
        if nx == off + 4 {
            globals.push(m);
        }
    }
    if globals.len() != 1 {
        return none;
    }
    let g = &globals[0];
    let store = re(&format!(
        r"\(\(\s*(__repair_record_{IDENT})\s*\*\s*\)\s*({IDENT})\s*\)\s*->\s*field_([0-9A-Fa-f]+)\s*=\s*0\s*;\s*\(\(\s*\1\s*\*\s*\)\s*\2\s*\)\s*->\s*field_([0-9A-Fa-f]+)\s*=\s*0\s*;"
    ));
    let mut matches: Vec<Vec<Option<usize>>> = vec![];
    for m in store.find_all(body) {
        let off = hex_lit(grp(body, &m, 3).unwrap()).ok()?;
        if !offsets.contains(&off) {
            continue;
        }
        let nx = hex_lit(grp(body, &m, 4).unwrap()).ok()?;
        if nx == off + 4 {
            matches.push(m);
        }
    }
    let ptrs: Vec<&[char]> = matches.iter().map(|m| grp(body, m, 2).unwrap()).collect();
    let types: Vec<&[char]> = matches.iter().map(|m| grp(body, m, 1).unwrap()).collect();
    if matches.len() != 2 || ptrs[0] != ptrs[1] || types[0] != types[1] {
        return none;
    }
    let (record, ptr) = (types[0], ptrs[0]);
    let mut load = cs("lui $v0, %hi(");
    load.extend_from_slice(ptr);
    load.extend(cs(")\nlw $v0, %lo("));
    load.extend_from_slice(ptr);
    load.extend(cs(")($v0)"));
    if !contains(&target, &load) || !contains(&candidate, &load) {
        return none;
    }
    let head = &part.clean[..part.opening];
    if re(&format!(r"\bextern\s+void\s*\*\s*{}\s*;", esc(ptr))).search(head, 0).is_none() {
        return none;
    }
    let Some(definition) = re(&format!(r"\btypedef\s+struct\s*\{{([^{{}}]+)\}}\s*{}\s*;", esc(record))).search(head, 0) else { return none };
    let fields_text = grp(head, &definition, 1).unwrap();
    let fields: Vec<Text> = re(r"\s*(?:void\s*\*|int\s+)\s*(field_[0-9A-Fa-f]+)\s*;")
        .find_all(fields_text)
        .iter()
        .map(|m| grp(fields_text, m, 1).unwrap().to_vec())
        .collect();
    if fields.is_empty() || fields_text.iter().filter(|&&c| c == ';').count() != fields.len() {
        return none;
    }
    for (i, field) in fields.iter().enumerate() {
        if hex_lit(&field[6..]).ok()? != 4 * i as i128 {
            return none;
        }
    }
    for m in &matches {
        if hex_lit(grp(body, m, 4).unwrap()).ok()? / 4 >= fields.len() as i128 {
            return none;
        }
    }
    let shift = part.opening + 1;
    let mut spans = vec![g];
    spans.extend(matches.iter());
    for m in &spans {
        let piece = &source[shift + m[0].unwrap()..shift + m[1].unwrap()];
        if contains(piece, &cs("/*")) || contains(piece, &cs("//")) {
            return none;
        }
    }
    let mut edits: Vec<Edit> = vec![];
    let mut r = cs("M2C_FIELD(&");
    r.extend_from_slice(grp(body, g, 1).unwrap());
    r.extend(cs(", u64 *, "));
    r.extend_from_slice(grp(body, g, 2).unwrap());
    r.extend(cs(") = 0;"));
    edits.push((shift + g[0].unwrap(), shift + g[1].unwrap(), r));
    for m in &matches {
        let mut r = cs("M2C_FIELD(");
        r.extend_from_slice(ptr);
        r.extend(cs(", u64 *, 0x"));
        r.extend_from_slice(grp(body, m, 3).unwrap());
        r.extend(cs(") = 0;"));
        edits.push((shift + m[0].unwrap(), shift + m[1].unwrap(), r));
    }
    Some(vec![(FAMILY.to_string(), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_zero_record_pairs.variants" => {
            let table: Option<Vec<(Text, i128)>> = (a[4] != "none").then(|| {
                items(a[4]).iter().map(|e| { let p = items(e); (text(p[0]), p[1].parse::<i128>().unwrap()) }).collect()
            });
            let f = |n: &[char]| table.as_ref().unwrap().iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows(a[3]), if table.is_some() { Some(&f) } else { None });
            let Some(r) = r else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
