//! element_index_first.py: a global array's element `T[i]` written with the scaled index first.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::wave3_m_util::{fullmatch, grp, span, strip};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

const FAMILY: &str = "element_index_first";
const LIMIT: usize = 16;
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn re(p: &str, f: u32) -> Regex { rx(&[&cs(p)], f) }
fn st(t: &[char]) -> String { t.iter().collect() }

fn size_of(t: &str) -> Option<u32> {
    Some(match t {
        "s32" | "u32" | "int" | "unsigned int" | "signed int" | "long" | "unsigned long" => 4,
        "s16" | "u16" | "short" | "unsigned short" | "signed short" => 2,
        "s8" | "u8" | "char" | "unsigned char" | "signed char" => 1,
        _ => return None,
    })
}

/// `_arrays(context)`: file-scope arrays of one integer type, name -> type spelling.
fn arrays(context: &[char]) -> Vec<(String, String)> {
    let r = re(&format!(r"^\s*(?:extern\s+|static\s+)?((?:unsigned\s+|signed\s+)?{IDENT})\s+({IDENT})\s*\[[^\]]*\]\s*;"), MULTILINE);
    let mut found: Vec<(String, Vec<String>)> = vec![];
    for m in r.find_all(context) {
        let spelling = st(grp(context, &m, 1).unwrap()).split(|c: char| py_isspace(c)).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ");
        if size_of(&spelling).is_some() {
            let n = st(grp(context, &m, 2).unwrap());
            match found.iter_mut().find(|(k, _)| *k == n) {
                Some((_, v)) => { if !v.contains(&spelling) { v.push(spelling); } }
                None => found.push((n, vec![spelling])),
            }
        }
    }
    found.into_iter().filter(|(_, v)| v.len() == 1).map(|(k, mut v)| (k, v.pop().unwrap())).collect()
}

fn pure(t: &[char]) -> bool {
    !strip(t).is_empty()
        && re(r"\+\+|--|,|(?<![=!<>])=(?!=)|[;{}?]", 0).search(t, 0).is_none()
        && re(&format!(r"\b{IDENT}\s*\("), 0).search(t, 0).is_none()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut ctx = blank(header);
    ctx.push('\n');
    ctx.extend_from_slice(&clean[..part.opening]);
    let arrs = arrays(&ctx);
    if arrs.is_empty() { return vec![]; }
    let body = part.body();
    let local_re = re(&format!(r"\b{IDENT}\s+\**\s*({IDENT})\s*[;=\[]"), 0);
    let body_locals: Vec<String> = local_re.find_all(body).iter().map(|m| st(grp(body, m, 1).unwrap())).collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let region = &clean[part.opening..part.end.min(clean.len())];
    let idx_ident = re(&format!(r"{IDENT}|\d+"), 0);
    for hit in re(&format!(r"(?<![\w.>&])({IDENT})\s*\["), 0).find_all(region) {
        let array = st(grp(region, &hit, 1).unwrap());
        let Some((_, typ)) = arrs.iter().find(|(k, _)| *k == array) else { continue };
        if body_locals.contains(&array) { continue; }
        let (hs, he) = span(&hit, 0);
        let open_at = part.opening + he - 1;
        let mut depth = 0i64;
        let mut close_at = None;
        for at in open_at..part.end.min(clean.len()) {
            if clean[at] == '[' { depth += 1 } else if clean[at] == ']' {
                depth -= 1;
                if depth == 0 { close_at = Some(at); break; }
            }
        }
        let Some(close_at) = close_at else { continue };
        if clean.get(close_at + 1) == Some(&'[') { continue; }
        let mut index: Text = strip(&source[open_at + 1..close_at]).to_vec();
        let at0 = part.opening + hs;
        if !pure(&clean[open_at + 1..close_at]) || (at0 > 0 && clean[at0 - 1] == '&') { continue; }
        let idpat = cs(&format!(r"{IDENT}|\d+"));
        if fullmatch(&[idpat.as_slice()], 0, &index).is_none() {
            let mut n = vec!['('];
            n.extend_from_slice(&index);
            n.push(')');
            index = n;
        }
        let _ = &idx_ident;
        let size = size_of(typ).unwrap();
        let shift = 31 - size.leading_zeros();
        let (ix, ar) = (st(&index), &array);
        let forms: Vec<String> = if size > 1 {
            vec![format!("({ix} << {shift}) + (u8 *){ar}"), format!("({ix} * {size}) + (u8 *){ar}")]
        } else { vec![format!("{ix} + (u8 *){ar}")] };
        for form in forms {
            let e: Edit = (part.opening + hs, close_at + 1, cs(&format!("(*({typ} *)({form}))")));
            let result = edit(source, &[e]);
            let item = (cs(FAMILY), result.clone());
            if result != source && !out.contains(&item) { out.push(item); }
            if out.len() >= LIMIT { return out; }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "element_index_first.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
