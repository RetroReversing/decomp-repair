//! field_order_repairs.py: bounded field store order proposals with declared record and conversion guards
//! (`variants(source, name, header='')`). `ni` only for an array extent literal of more than 4300 digits (Python's `int` raises).
use super::csource::{blank, find};
use super::integer_repair_support::{edit, integer, locals_for, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, Edit};
use super::pointer_pair_repairs::qualified_types;
use super::wave21a_util::*;
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

const FAMILIES: [&str; 2] = ["independent_field_store_order", "equal_type_field_chain_order"];

/// A record's fields in declaration order (`dict`): name -> (collapsed type, is an array).
type Fields = Vec<(Text, (Text, bool))>;

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn field_of<'a>(fields: &'a Fields, name: &[char]) -> Option<&'a (Text, bool)> {
    fields.iter().find(|f| f.0 == name).map(|f| &f.1)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return Ok(vec![]);
    }
    let context = joined(&blank(header), &part.clean);
    if re(r"::|\b(?:class|template|namespace)\b").search(&context, 0).is_some() {
        return Ok(vec![]);
    }
    let qualified = qualified_types(&context);
    let fn_start = find(source, name).ok_or(Bail)?.0;
    if idents(&part.clean[fn_start..part.end]).iter().any(|w| qualified.contains(w)) {
        return Ok(vec![]);
    }
    let mut records: Vec<(Text, Fields)> = vec![];
    let plain = r"(?:unsigned\s+|signed\s+)?(?:char|short|int|long)|[su](?:8|16|32|64)|f32|f64|float|double|u?int(?:8|16|32|64)_t";
    let extent = r"(?:0[xX][0-9a-fA-F]+|\d+)";
    let suffix = format!(r"({IDENT})\s*(?:\[\s*({extent})\s*\])?\s*");
    let plain_field = cs(&format!(r"\s*({plain})\s+{suffix}"));
    let pointer_field = cs(&format!(r"\s*((?:struct\s+)?{IDENT}\s*\*+)\s*{suffix}"));
    for hit in finditer(&re(&format!(r"\btypedef\s+struct(?:\s+{IDENT})?\s*\{{([^{{}}]*)\}}\s*({IDENT})\s*;")), &context, 0, context.len()) {
        let (body, typ) = (group(&context, &hit, 1), group(&context, &hit, 2).to_vec());
        if re(r"\b(?:volatile|union)\b|:|#").search(body, 0).is_some() || idents(body).iter().any(|w| qualified.contains(w)) {
            continue;
        }
        let mut fields: Fields = vec![];
        let mut valid = true;
        for declaration in body.split(|&c| c == ';').filter(|d| d.iter().any(|&c| !crate::scan::py_isspace(c))) {
            let field = fullmatch(&[&plain_field], 0, declaration).or_else(|| fullmatch(&[&pointer_field], 0, declaration));
            let Some(field) = field else {
                valid = false;
                break;
            };
            if field[6].is_some() {
                let extent_text = group(declaration, &field, 3);
                match integer(extent_text) {
                    Some(0) => {
                        valid = false;
                        break;
                    }
                    Some(_) => {}
                    None if extent_text.len() > 4300 => return Err(Bail),
                    None => {}
                }
            }
            let ty = collapse(group(declaration, &field, 1));
            let entry = (ty, field[6].is_some());
            let fname = group(declaration, &field, 2).to_vec();
            match fields.iter_mut().find(|f| f.0 == fname) {
                Some(f) => f.1 = entry,
                None => fields.push((fname, entry)),
            }
        }
        if valid {
            match records.iter_mut().find(|r| r.0 == typ) {
                Some(r) => r.1 = fields,
                None => records.push((typ, fields)),
            }
        }
    }
    let mut objects: Vec<(Text, Option<(bool, Fields)>)> = vec![];
    let mut signature: Text = part.clean[fn_start..part.opening].to_vec();
    let sig_len = signature.len();
    signature.push(';');
    signature.extend_from_slice(part.body());
    for (typ, fields) in &records {
        let found = finditer(&re(&format!(r"\b{}\s*(\*?)\s*({IDENT})\s*(?=[,);])", esc(typ))), &signature, 0, signature.len());
        for hit in found {
            let pointer = hit[2] != hit[3];
            let var = group(&signature, &hit, 2).to_vec();
            match objects.iter_mut().find(|o| o.0 == var) {
                Some(o) => o.1 = None,
                None => objects.push((var, Some((pointer, fields.clone())))),
            }
        }
    }
    let object = |v: &[char]| -> Option<&(bool, Fields)> { objects.iter().find(|o| o.0 == v).and_then(|o| o.1.as_ref()) };
    let body = part.body();
    let address_of = |v: &[char]| re(&format!(r"(?&)\s*\(*\s*{}\b", esc(v))).search(body, 0).is_some();
    let mut scalars: BTreeSet<Text> = locals_for(&part).iter().map(|d| d.name(&part).to_vec()).collect();
    let head = &signature[..sig_len];
    let args_from = head.iter().position(|&c| c == '(').map_or(0, |p| p + 1);
    let args_text = &head[args_from..];
    let formal = re(&format!(r"(?:^|,)\s*(?:int|s32|u32|short|s16|u16|u8|s8|char|void|{IDENT})\s*\**\s*({IDENT})\s*(?=,|\))"));
    for hit in finditer(&formal, args_text, 0, args_text.len()) {
        let v = group(args_text, &hit, 1);
        if !address_of(v) {
            scalars.insert(v.to_vec());
        }
    }
    let scalars: BTreeSet<Text> = scalars.into_iter().filter(|n| !address_of(n)).collect();
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let lhs = format!(r"({IDENT})(->|\.)({IDENT})(\[\s*({IDENT}|\d+)\s*\])?");
    let store = format!(r"{lhs}\s*=(?!=)\s*({IDENT}|-?{NUMBER})\s*;");
    let mut out: Vec<(&'static str, Text)> = vec![];
    let chain = re(&format!(r"({IDENT})(->|\.)({IDENT})\s*=\s*\1\2({IDENT})\s*=\s*([^;{{}}]+);"));
    let base = part.opening + 1;
    for hit in finditer(&chain, body, 0, body.len()) {
        let (variable, access, left, right, rhs) = (group(body, &hit, 1), group(body, &hit, 2), group(body, &hit, 3), group(body, &hit, 4), group(body, &hit, 5));
        let Some((pointer, fields)) = object(variable) else { continue };
        if access != cs(if *pointer { "->" } else { "." }).as_slice() || left == right {
            continue;
        }
        let (Some(lf), Some(rf)) = (field_of(fields, left), field_of(fields, right)) else { continue };
        if lf != rf {
            continue;
        }
        if lf.1 || lf.0.contains(&'*') {
            continue;
        }
        if let Some(&l) = rstrip(&body[..hit[0].unwrap()]).last() {
            if !";{}".contains(l) {
                continue;
            }
        }
        if address_of(variable) {
            continue;
        }
        if idents(&body[hit[0].unwrap()..hit[1].unwrap()]).iter().any(|w| macros.contains(w)) {
            continue;
        }
        if re(r"(?<![<>=!])=(?!=)|(?:<<|>>)=|\+\+|--|[?,;\[\]]").search(rhs, 0).is_some() {
            continue;
        }
        if re(&format!(r"\b{IDENT}\s*\(|\)\s*\(")).search(rhs, 0).is_some() {
            continue;
        }
        let edits: Vec<Edit> = vec![(base + hit[6].unwrap(), base + hit[7].unwrap(), right.to_vec()), (base + hit[8].unwrap(), base + hit[9].unwrap(), left.to_vec())];
        out.push((FAMILIES[1], edit(source, &edits)));
        if out.len() == 2 {
            break;
        }
    }
    let pair = re(&format!(r"(?:^|(?<=[;{{}}]))\s*({store})\s*({store})"));
    let store_re = cs(&store);
    let number_re = cs(&format!(r"-?{NUMBER}"));
    for hit in finditer(&pair, body, 0, body.len()) {
        let texts = [group(body, &hit, 1), group(body, &hit, 8)];
        let parsed: Vec<_> = texts.iter().map(|t| fullmatch(&[&store_re], 0, t)).collect();
        if parsed.iter().any(|p| p.is_none()) {
            continue;
        }
        let g = |k: usize, n: usize| -> Option<&[char]> {
            let m = parsed[k].as_ref().unwrap();
            if m[2 * n].is_some() { Some(group(texts[k], m, n)) } else { None }
        };
        let (a1, b1) = (g(0, 1).unwrap(), g(1, 1).unwrap());
        let Some((pointer, fields)) = object(a1) else { continue };
        if a1 != b1 || g(0, 2) != g(1, 2) || g(0, 3) == g(1, 3) || g(0, 4) != g(1, 4) {
            continue;
        }
        if g(0, 2).unwrap() != cs(if *pointer { "->" } else { "." }).as_slice() {
            continue;
        }
        if field_of(fields, g(0, 3).unwrap()).is_none() || field_of(fields, g(1, 3).unwrap()).is_none() {
            continue;
        }
        if address_of(a1) {
            continue;
        }
        let bad_rhs = (0..2).any(|k| {
            let r = g(k, 6).unwrap();
            fullmatch(&[&number_re], 0, r).is_none() && !scalars.contains(r)
        });
        if bad_rhs {
            continue;
        }
        let bad_index = (0..2).any(|k| match g(k, 5) {
            Some(i) => !i.is_empty() && !i.iter().all(|c| c.is_ascii_digit()) && !scalars.contains(i),
            None => false,
        });
        if bad_index {
            continue;
        }
        if idents(&body[hit[0].unwrap()..hit[1].unwrap()]).iter().any(|w| macros.contains(w)) {
            continue;
        }
        let start = base + hit[2].unwrap();
        let end = base + hit[17].unwrap();
        let first_end = base + hit[3].unwrap();
        let second_start = base + hit[16].unwrap();
        let mut replacement: Text = source[second_start..end].to_vec();
        replacement.extend_from_slice(&source[first_end..second_start]);
        replacement.extend_from_slice(&source[start..first_end]);
        out.push((FAMILIES[0], edit(source, &[(start, end, replacement)])));
        if out.len() == 4 {
            break;
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "field_order_repairs.variants" => {
            let h = text(a.get(2).copied().unwrap_or("-"));
            Some(variants(&text(a[0]), &text(a[1]), &h).map_or("ni".to_string(), |r| encode(&r)))
        }
        _ => None,
    }
}
