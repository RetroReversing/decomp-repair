//! measured_arithmetic_repairs.py: typed width and floating lifetime proposals for MIPS register differences.
//! `halfword_use` hands back (`None`) only when a mask literal is not an integer Python's `int()` would read within
//! 127 bits (Python would raise or the value would not fit); everything else is complete.
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, integer, plain_repair_view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, slice_from, span, Edit};
use super::cs;

type Text = Vec<char>;

const HALFWORD: &str = "signed_halfword_store_mask";
const FLOAT_REUSE: &str = "dead_float_constant_reuse";
const FLOAT: &str = r"(?:f32|f64|float|double)";
const FLOAT_VALUE: &str = r"[+-]?(?:[0-9]+\.[0-9]*|\.[0-9]+|[0-9]+[eE][+-]?[0-9]+)(?:[eE][+-]?[0-9]+)?[fF]?";
const SHORT: &str = r"(?:s16|short|signed\s+short)";

fn count(pattern: &str, text: &[char]) -> usize {
    re(pattern).find_all(text).len()
}

fn last_in(t: &[char], allowed: &[Option<char>]) -> bool {
    allowed.contains(&t.last().copied())
}

/// `halfword_use(source, name, header, masks)`.
pub fn halfword_use(source: &[char], name: &[char], header: &[char], masks: &[i128]) -> Option<Vec<(String, Text)>> {
    let Some(part) = plain_repair_view(source, name, header) else { return Some(vec![]) };
    let declarations = re(&format!(r"\b({SHORT})\s+({IDENT})\s*;"));
    let stores = re(r"\*\(\s*(?:s16|u16|short|unsigned\s+short)\s*\*\s*\)[^;{}=]+=(?!=)\s*([^;{}]+);");
    let mut result = vec![];
    let clean = &part.clean;
    for decl in finditer(&declarations, clean, part.opening + 1, part.end - 1) {
        let var: String = group(clean, &decl, 2).iter().collect();
        let (_, dend) = span(&decl, 0);
        let tail = slice(clean, dend, part.end);
        if count(&format!(r"\b{var}\s*=(?!=)"), tail) != 1
            || re(&format!(
                r"(?<!&)&(?!&)\s*\(*\s*{var}\b|\b{var}\s*(?:\+\+|--|(?:[-+*/%|^&]|<<|>>)=)|(?:\+\+|--)\s*{var}\b|\b(?:sizeof|__alignof__)\s*\(?\s*{var}\b"
            ))
            .search(tail, 0)
            .is_some()
        {
            continue;
        }
        if count(&format!(r"\b(?:{SHORT}|s32|u32|int|u16|float|double)\s+{var}\b"), part.body()) != 1 {
            continue;
        }
        let Some(load) = re(&format!(r"\b{var}\s*=\s*\*\(\s*{SHORT}\s*\*\s*\)\s*[^;{{}}]+;")).search(tail, 0) else { continue };
        for store in finditer(&stores, clean, dend + load[1].unwrap(), part.end - 1) {
            let (rs, re_) = span(&store, 1);
            let rhs = &clean[rs..re_];
            let mut sites = vec![];
            for m in re(&format!(r"\b{var}\b\s*&(?!&)\s*({NUMBER})")).find_all(rhs) {
                let v = integer(group(rhs, &m, 1))?;
                if masks.contains(&v) {
                    sites.push(m);
                }
            }
            if sites.len() != 1 {
                continue;
            }
            let start = rs + sites[0][0].unwrap();
            let (ts, te) = span(&decl, 1);
            let edits: Vec<Edit> = vec![(ts, te, cs("int")), (start, start, cs("(unsigned short)"))];
            result.push((HALFWORD.to_string(), edit(source, &edits)));
            if result.len() == 2 {
                return Some(result);
            }
        }
    }
    Some(result)
}

/// `reused_float(source, name, header)`.
pub fn reused_float(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = plain_repair_view(source, name, header) else { return vec![] };
    let clean = &part.clean;
    let declaration = re(&format!(r"\b({FLOAT})\s+({IDENT})\s*(?:=\s*({FLOAT_VALUE})\s*)?;"));
    let mut locals: Vec<(Text, Text)> = vec![];
    for d in finditer(&declaration, clean, part.opening + 1, part.end - 1) {
        let (d0, _) = span(&d, 0);
        if block_path(&part, d0) == vec![part.opening] && last_in(rstrip(slice(clean, part.opening + 1, d0)), &[None, Some(';')]) {
            locals.push((group(clean, &d, 1).to_vec(), group(clean, &d, 2).to_vec()));
        }
    }
    let mut types: Vec<(Text, Text)> = vec![];
    for (t, v) in &locals {
        if locals.iter().filter(|(_, e)| e == v).count() == 1 {
            types.push((v.clone(), t.clone()));
        }
    }
    let type_of = |n: &[char]| types.iter().find(|(v, _)| v == n).map(|(_, t)| t.clone());
    let literals = re(&format!(r"(?:({FLOAT})\s+)?({IDENT})\s*=(?!=)\s*({FLOAT_VALUE})\s*;"));
    let mut prior: Vec<Vec<Option<usize>>> = vec![];
    let mut result = vec![];
    for hit in finditer(&literals, clean, part.opening + 1, part.end - 1) {
        let name_ = group(clean, &hit, 2).to_vec();
        let n: String = name_.iter().collect();
        let (h0, h1) = span(&hit, 0);
        if type_of(&name_).is_none() || block_path(&part, h0) != vec![part.opening] {
            continue;
        }
        if !last_in(rstrip(slice(clean, part.opening + 1, h0)), &[None, Some(';'), Some('}')]) {
            continue;
        }
        if re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{n}\b")).search(part.body(), 0).is_some() {
            continue;
        }
        let tail = slice(clean, h1, part.end - 1);
        if re(&format!(r"(?:[*/]\s*{n}\b|\b{n}\s*[*/])")).search(tail, 0).is_none()
            || re(&format!(
                r"\b(?:{FLOAT}|int)\s+{n}\b|\b{n}\s*(?:=(?!=)|[-+*/]=)|\b(?:sizeof|__alignof__)\s*\(?\s*{n}\b"
            ))
            .search(tail, 0)
            .is_some()
        {
            prior.push(hit);
            continue;
        }
        for donor in prior.iter().rev() {
            let old = group(clean, donor, 2).to_vec();
            let o: String = old.iter().collect();
            if old == name_ || type_of(&old) != type_of(&name_) || re(&format!(r"\b{o}\b")).search(tail, 0).is_some() {
                continue;
            }
            let between = slice(clean, span(donor, 0).1, h0);
            if re(&format!(r"\b{o}\b")).search(between, 0).is_none() || re(&format!(r"\b{o}\s*=(?!=)")).search(between, 0).is_some() {
                continue;
            }
            let uses = re(&format!(r"(?<![.>\w]){n}\b")).find_all(tail);
            if uses.is_empty() {
                continue;
            }
            let (vs, ve) = span(&hit, 3);
            let value = &source[vs..ve];
            let mut replacement: Text = old.clone();
            replacement.extend(cs(" = "));
            replacement.extend_from_slice(value);
            replacement.push(';');
            if hit[2].is_some() {
                let mut r: Text = group(clean, &hit, 1).to_vec();
                r.push(' ');
                r.extend_from_slice(&name_);
                r.extend(cs(" = ("));
                r.extend_from_slice(&old);
                r.extend(cs(" = "));
                r.extend_from_slice(value);
                r.extend(cs(");"));
                replacement = r;
            }
            let mut edits: Vec<Edit> = vec![(h0, h1, replacement)];
            for u in &uses {
                edits.push((h1 + u[0].unwrap(), h1 + u[1].unwrap(), old.clone()));
            }
            result.push((FLOAT_REUSE.to_string(), edit(source, &edits)));
            if result.len() == 2 {
                return result;
            }
        }
        prior.push(hit);
    }
    let _ = slice_from;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |r: &[(String, Text)]| list(r, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "measured_arithmetic_repairs.halfword_use" => {
            let masks: Vec<i128> = items(a[3]).iter().map(|x| x.parse().unwrap()).collect();
            Some(match halfword_use(&text(a[0]), &text(a[1]), &text(a[2]), &masks) {
                Some(r) => out(&r),
                None => "ni".to_string(),
            })
        }
        "measured_arithmetic_repairs.reused_float" => Some(out(&reused_float(&text(a[0]), &text(a[1]), &text(a[2])))),
        _ => None,
    }
}
