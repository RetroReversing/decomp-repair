//! inferred_layout_repairs.py: candidate-local records from repeated, consistent explicit field accesses. Complete for every
//! argument (`arch` of `none` reads as no architecture, so nothing is offered).
use super::csource::find;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close_paren, re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, strip};
use super::{cs, escape};
use std::collections::BTreeMap;

type Text = Vec<char>;

const MAX_OFFSET: u128 = 1024;
const MAX_FIELDS: usize = 12;
const MAX_RECORDS: usize = 2;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|0[0-7]*|[1-9][0-9]*)";
const TYPE: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+char|void\s*\*|char|short|int|float|[su](?:8|16|32)|f32)";

/// One access: `(start, end, base, type, offset)`.
pub type Access = (usize, usize, Text, String, u128);

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `number(text)` for text matching `NUMBER`; saturates beyond 128 bits (such an offset is over `MAX_OFFSET` either way).
fn number(t: &[char]) -> u128 {
    let s = st(t);
    let parsed = if s.len() >= 2 && (s.starts_with("0x") || s.starts_with("0X")) {
        u128::from_str_radix(&s[2..], 16)
    } else if s.starts_with('0') {
        u128::from_str_radix(&s, 8)
    } else {
        s.parse::<u128>()
    };
    parsed.unwrap_or(u128::MAX)
}

fn canonical(t: &str) -> String {
    match t {
        "s8" => "signed char",
        "u8" => "unsigned char",
        "s16" => "short",
        "u16" => "unsigned short",
        "s32" => "int",
        "u32" => "unsigned int",
        "f32" => "float",
        other => other,
    }
    .to_string()
}

fn scalar(t: &str) -> Option<u128> {
    Some(match t {
        "char" | "signed char" | "unsigned char" | "s8" | "u8" => 1,
        "short" | "unsigned short" | "s16" | "u16" => 2,
        "int" | "unsigned int" | "s32" | "u32" | "float" | "f32" => 4,
        _ => return None,
    })
}

fn joined_words(t: &[char]) -> String {
    t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(st).collect::<Vec<_>>().join(" ")
}

/// `strip_outer(text)`.
fn strip_outer(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close_paren(&t, 0) == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

/// `field_macros(body)`.
fn field_macros(body: &[char]) -> Vec<Access> {
    let mut found = vec![];
    for hit in re(&format!(r"\bM2C_FIELD\(\s*({IDENT})\s*,\s*({TYPE}(?:\s*\*)*)\s*\*\s*,\s*({NUMBER})\s*\)")).find_all(body) {
        let mut typ = joined_words(grp(body, &hit, 2).unwrap());
        typ = if typ.ends_with('*') { "void *".to_string() } else { canonical(&typ) };
        found.push((hit[0].unwrap(), hit[1].unwrap(), grp(body, &hit, 1).unwrap().to_vec(), typ, number(grp(body, &hit, 3).unwrap())));
    }
    found
}

/// `accesses(body, implicit_bases)`: complete cast-and-byte-offset dereferences, with m2c's extra parentheses and `M2C_FIELD`.
pub fn accesses(body: &[char], implicit_bases: &[Text]) -> Vec<Access> {
    let mut found = field_macros(body);
    let cast_re = re(&format!(r"\s*\(\s*({TYPE})\s*\*\s*\)\s*"));
    let prefix_re = re(r"\s*\(");
    let tail_re = re(r"\s*\)");
    let base_re = cs(&format!(
        r"\(\s*(?:char|[su]8|unsigned\s+char|signed\s+char)\s*\*\s*\)\s*(?:\(\s*\(\s*(?:[su]32|int|unsigned\s+int)\s*\)\s*({IDENT})\s*\)|\(\s*({IDENT})\s*\)|({IDENT}))"
    ));
    let number_re = cs(NUMBER);
    for star in re(r"\*").find_all(body) {
        let star_start = star[0].unwrap();
        let star_end = star[1].unwrap();
        for wrappers in 0..3 {
            let mut pos = star_end;
            let mut complete = true;
            for _ in 0..wrappers {
                match prefix_re.match_at(body, pos) {
                    Some(p) => pos = p[1].unwrap(),
                    None => {
                        complete = false;
                        break;
                    }
                }
            }
            if !complete {
                continue;
            }
            let Some(cast) = cast_re.match_at(body, pos) else { continue };
            let address_start = cast[1].unwrap();
            if body.get(address_start) != Some(&'(') {
                continue;
            }
            let Some(end) = close_paren(body, address_start) else { continue };
            let address = strip_outer(slice(body, address_start, end));
            // Split at a top-level plus, so byte-pointer casts cannot be mistaken for scaling.
            let mut depth = 0i64;
            let mut split = None;
            for (index, &c) in address.iter().enumerate() {
                depth += (c == '(') as i64 - (c == ')') as i64;
                if c == '+' && depth == 0 {
                    split = Some(index);
                    break;
                }
            }
            let Some(split) = split else { continue };
            let left = strip_outer(&address[..split]);
            let right = strip(&address[split + 1..]).to_vec();
            let base = fullmatch(&[&base_re], 0, &left).map(|b| {
                [1, 2, 3].iter().find_map(|&g| grp(&left, &b, g).filter(|t| !t.is_empty())).unwrap().to_vec()
            });
            if fullmatch(&[&number_re], 0, &right).is_none() {
                continue;
            }
            let base_name = match base {
                Some(b) => b,
                None if implicit_bases.contains(&left) => left.clone(),
                None => continue,
            };
            let mut finish = end;
            let mut ok = true;
            for _ in 0..wrappers {
                match tail_re.match_at(body, finish) {
                    Some(t) => finish = t[1].unwrap(),
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                let typ = joined_words(grp(body, &cast, 1).unwrap());
                found.push((star_start, finish, base_name, canonical(&typ), number(&right)));
                break;
            }
        }
    }
    found
}

/// `local_byte_bases(part)`: initialized local byte pointers whose every later reference is a scalar offset access.
fn local_byte_bases(part: &View) -> Vec<Text> {
    if re_m(r"^\s*#\s*(?:define|if|elif|else|endif|undef)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let mut bases: Vec<Text> = vec![];
    let byte = r"(?:char|[su]8|unsigned\s+char|signed\s+char)";
    let body = part.body();
    for declaration in re(&format!(r"(?:^|(?<=[;{{}}]))\s*{byte}\s*\*\s*({IDENT})\s*=\s*{IDENT}\s*;")).find_all(body) {
        let base = grp(body, &declaration, 1).unwrap().to_vec();
        let hits = accesses(body, &[base.clone()]);
        let (ds, de) = (declaration[0].unwrap(), declaration[1].unwrap());
        // Counting every token also excludes shadows, reassignment, address escape and pointer aliases.
        let all = re(&format!(r"\b{}\b", e(&base))).find_all(body).iter().all(|r| {
            let s = r[0].unwrap();
            (ds <= s && s < de) || hits.iter().any(|h| h.0 <= s && s < h.1)
        });
        if all && !bases.contains(&base) {
            bases.push(base);
        }
    }
    bases
}

/// `variants(source, name, arch)`.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !arch.is_some_and(|a| ["mips", "ppc", "x86", "arm", "thumb"].contains(&st(a).as_str())) {
        return vec![];
    }
    if re(r"\b(?:volatile|restrict|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let body = part.body();
    let mut groups: Vec<(Text, Vec<Access>)> = vec![];
    for hit in accesses(body, &local_byte_bases(&part)) {
        match groups.iter_mut().find(|(b, _)| *b == hit.2) {
            Some((_, v)) => v.push(hit),
            None => groups.push((hit.2.clone(), vec![hit])),
        }
    }
    let mut result = vec![];
    for (base, hits) in &groups {
        let mut fields: BTreeMap<u128, (String, u128)> = BTreeMap::new();
        let mut conflict = false;
        for (_, _, _, typ, offset) in hits {
            let size = if typ == "void *" { Some(4) } else { scalar(typ) };
            let Some(size) = size else {
                conflict = true;
                break;
            };
            if *offset > MAX_OFFSET || offset % size != 0 || fields.get(offset).is_some_and(|f| *f != (typ.clone(), size)) {
                conflict = true;
                break;
            }
            fields.insert(*offset, (typ.clone(), size));
        }
        // (two fields stored once each count)
        if conflict || !(2..=MAX_FIELDS).contains(&fields.len()) || hits.len() < 2 {
            continue;
        }
        let (mut layout, mut cursor) = (vec![], 0u128);
        for (offset, (typ, size)) in &fields {
            if *offset < cursor {
                conflict = true;
                break;
            }
            if *offset > cursor {
                layout.push(format!("unsigned char pad_{cursor:X}[{}];", offset - cursor));
            }
            layout.push(format!("{typ} field_{offset:X};"));
            cursor = offset + size;
        }
        if conflict {
            continue;
        }
        let mut fresh = format!("__repair_record_{}", st(base));
        while re(&format!(r"\b{fresh}\b")).search(&part.clean, 0).is_some() {
            fresh.push('_');
        }
        let offset = part.opening + 1;
        let mut edits: Vec<(usize, usize, Text)> = hits
            .iter()
            .map(|(a, b, _, _, field)| (offset + a, offset + b, cs(&format!("(({fresh}*){})->field_{field:X}", st(base)))))
            .collect();
        let at = find(source, name).unwrap().0;
        edits.push((at, at, cs(&format!("typedef struct {{ {} }} {fresh};\n", layout.join(" ")))));
        result.push(("inferred_record_layout".to_string(), edit(source, &edits)));
        if result.len() >= MAX_RECORDS {
            break;
        }
    }
    let _ = slice_from;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inferred_layout_repairs.variants" => {
            let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
            Some(list(&variants(&text(a[0]), &text(a[1]), arch.as_deref()), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
