//! local_record_read_first.py: initialize an unescaped local record's read-derived field before two zero fields.
use super::csource::sub;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, rstrip, slice, span};
use super::wave5_l_util::*;

const FAMILY: &str = "local_record_read_first";

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(slice(clean, part.opening, part.end), 0).is_some() {
        return vec![];
    }
    if re(r"(?m)^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s+\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)")
        .search(source, 0).is_none() {
        return vec![];
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s8|u8|s16|u16|s32|u32)\s*;|(?m:^\s*#\s*(?:define|undef)\s+(?:s8|u8|s16|u16|s32|u32)\b)")
        .search(&both, 0).is_some() {
        return vec![];
    }
    let mut result = vec![];
    let pattern = re(&format!(
        r"((?P<obj>{IDENT})\.({IDENT})\s*=\s*0\s*;)\s*((?P=obj)\.({IDENT})\s*=\s*0\s*;)\s*((?P=obj)\.({IDENT})\s*=\s*([^;{{}}]+);)"
    ));
    // Groups: 1 a, 2 obj, 3 f1, 4 b, 5 f2, 6 c, 7 f3, 8 rhs.
    let field_re = re(&format!(r"\s*(s16|u16|s32|u32|s8|u8)\s+({IDENT})\s*\Z"));
    let rhs_cast = re(r"\(\s*(?:s8|u8|s16|u16|s32|u32)\s*\)");
    let ident_call = re(&format!(r"\b(?!M2C_FIELD\b){IDENT}\s*\("));
    let eq = re(r"\+\+|--|(?<![=!<>])=(?!=)");
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (f1, f2, f3) = (group(clean, &hit, 3), group(clean, &hit, 5), group(clean, &hit, 7));
        let obj = group(clean, &hit, 2);
        if f1 == f2 || f1 == f3 || f2 == f3 {
            continue;
        }
        let hs = hit[0].unwrap();
        let decl = re(&format!(r"\bstruct\s*\{{([^{{}}]+)\}}\s*{}\s*;", esc(obj))).search(slice(clean, part.opening, hs), 0);
        let Some(decl) = decl else { continue };
        let dstart = decl[0].unwrap();
        if re(r"\bstatic\s*$").search(slice(clean, part.opening, part.opening + dstart), 0).is_some() {
            continue;
        }
        let region = slice(clean, part.opening, hs);
        let fields_text = &region[decl[2].unwrap()..decl[3].unwrap()];
        let mut fields: Vec<(Text, Text)> = vec![];
        let mut broke = false;
        for field in fields_text.split(|c| *c == ';') {
            if rstrip(lstrip(field)).is_empty() {
                continue;
            }
            match field_re.match_at(field, 0) {
                Some(m) => fields.push((group(field, &m, 2).to_vec(), group(field, &m, 1).to_vec())),
                None => {
                    broke = true;
                    break;
                }
            }
        }
        if broke {
            continue;
        }
        if ![f1, f2, f3].iter().all(|f| fields.iter().any(|(n, _)| n.as_slice() == *f)) {
            continue;
        }
        let rhs = group(clean, &hit, 8);
        let stripped = sub(&rhs_cast, rhs, &[]);
        if re(r"\bM2C_FIELD\s*\(").search(rhs, 0).is_none()
            || re(&format!(r"\b{}\b", esc(obj))).search(rhs, 0).is_some()
            || eq.search(rhs, 0).is_some()
            || ident_call.search(&stripped, 0).is_some()
        {
            continue;
        }
        if re(&format!(r"(?&)\s*{}\b", esc(obj))).search(region, 0).is_some() {
            continue;
        }
        let (a0, _) = span(&hit, 1);
        let (_b0, b1) = span(&hit, 4);
        let (c0, c1) = span(&hit, 6);
        let first = &source[a0..c0];
        let last = &source[c0..c1];
        let gap = &source[b1..c0];
        let ws_len = gap.iter().take_while(|c| crate::scan::py_isspace(**c)).count();
        let whitespace = &gap[..ws_len];
        let mut rep = last.to_vec();
        rep.extend_from_slice(whitespace);
        rep.extend_from_slice(rstrip(first));
        result.push((FAMILY.to_string(), edit(source, &[(hs, c1, rep)])));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_record_read_first.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(answer(Some(variants(&text(a[0]), &text(a[1]), &header))))
        }
        _ => None,
    }
}
