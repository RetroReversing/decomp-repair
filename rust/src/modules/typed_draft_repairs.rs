//! typed_draft_repairs.py: raw field macros `W(p, 0x10)` turned into `p->member` only through an unambiguous record layout.
//! `variants(source, name, header)` returns `[(family, new_source, header)]`. `None` (`ni`, keep the Python): the Python
//! raises (`int(text, 0)` of a leading-zero decimal like `010`) or an offset exceeds 128 bits.
use super::compiler_shape_repairs::fields;
use super::csource::blank;
use super::pattern_repairs::{finditer, group, re, re_m, slice, splice, Edit};
use super::escape;

type Text = Vec<char>;
const ID: &str = r"[A-Za-z_]\w*";
const SCALARS: &[&str] = &[
    "char", "signed char", "unsigned char", "s8", "u8", "short", "unsigned short", "s16", "u16", "int", "unsigned int", "s32", "u32", "float", "f32",
];

/// `int(text, 0)` for `0[xX]hex+|[0-9]+`; `None` when Python raises or the value exceeds 128 bits.
fn int0(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return i128::from_str_radix(h, 16).ok();
    }
    let v = s.parse::<i128>().ok()?;
    if s.len() > 1 && s.starts_with('0') && v != 0 {
        return None;
    }
    Some(v)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text, Text)>> {
    let clean = blank(source);
    let sig = re(&format!(r"\b{}\s*\(([^()]*)\)\s*{{", escape(name).iter().collect::<String>())).search(&clean, 0);
    let Some(sig) = sig else { return Some(vec![]) };
    let mut joined = header.to_vec();
    joined.extend_from_slice(source);
    if re(r"\bvolatile\b").search(&blank(&joined), 0).is_some() {
        return Some(vec![]);
    }
    let sig_args = group(&clean, &sig, 1);
    let mut params: Vec<(Text, Text)> = vec![]; // (name, type), later duplicates replace earlier
    for m in finditer(&re(&format!(r"\b({ID})\s*\*\s*({ID})\b")), sig_args, 0, sig_args.len()) {
        let (t, n) = (group(sig_args, &m, 1).to_vec(), group(sig_args, &m, 2).to_vec());
        if let Some(p) = params.iter_mut().find(|p| p.0 == n) {
            p.1 = t;
        } else {
            params.push((n, t));
        }
    }
    let body = slice(&clean, sig[1].unwrap(), clean.len());
    params.retain(|(p, _)| {
        let pe: String = escape(p).iter().collect();
        re(&format!(r"\b{ID}\s+\**\s*{pe}\s*[;=,)]")).search(body, 0).is_none()
    });
    let mut layout: Vec<((Text, i128), Vec<(Text, Text)>)> = vec![];
    for (record, typ, member, offset) in fields(header)? {
        match layout.iter_mut().find(|(k, _)| k.0 == record && k.1 == offset) {
            Some((_, v)) => v.push((typ, member)),
            None => layout.push(((record, offset), vec![(typ, member)])),
        }
    }
    let mut macros: Vec<(Text, Text)> = vec![];
    let pattern = format!(r"^\s*#define\s+({ID})\(\s*({ID})\s*,\s*({ID})\s*\)\s+\(\*\(({ID})\s*\*\)\s*\(\(u8\s*\*\)\s*\2\s*\+\s*\3\)\)\s*$");
    for m in finditer(&re_m(&pattern), header, 0, header.len()) {
        let ty = group(header, &m, 4);
        if SCALARS.iter().any(|s| s.chars().eq(ty.iter().copied())) {
            let n = group(header, &m, 1).to_vec();
            if let Some(e) = macros.iter_mut().find(|e| e.0 == n) {
                e.1 = ty.to_vec();
            } else {
                macros.push((n, ty.to_vec()));
            }
        }
    }
    let mut edits: Vec<Edit> = vec![];
    let call = re(&format!(r"\b({ID})\(\s*({ID})\s*,\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*\)"));
    for m in finditer(&call, &clean, 0, clean.len()) {
        let (mac, par) = (group(&clean, &m, 1), group(&clean, &m, 2));
        let Some(mt) = macros.iter().find(|e| e.0 == mac) else { continue };
        let Some(pt) = params.iter().find(|p| p.0 == par) else { continue };
        let offset = int0(group(&clean, &m, 3))?;
        let Some((_, choices)) = layout.iter().find(|(k, _)| k.0 == pt.1 && k.1 == offset) else { continue };
        if choices.len() != 1 || choices[0].0 != mt.1 {
            continue;
        }
        let mut text = par.to_vec();
        text.extend("->".chars());
        text.extend_from_slice(&choices[0].1);
        edits.push((m[0].unwrap(), m[1].unwrap(), text));
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    edits.reverse();
    let out = splice(source.to_vec(), &edits);
    Some(vec![("cpu-retail-typed-fields".to_string(), out, header.to_vec())])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "typed_draft_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t, h)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t), s(h)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
