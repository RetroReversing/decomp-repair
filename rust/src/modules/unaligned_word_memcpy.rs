//! unaligned_word_memcpy.py: m2c's unaligned four-byte copy, written as the `__builtin_memcpy` it came from.
use super::csource::{blank, find};
use super::pattern_repairs::{close_paren, finditer, group, lstrip, re, span};
use super::wave5_l_util::*;
use super::{cs, rx};
use crate::pyre::DOTALL;

const LIMIT: usize = 6;
const FAMILY: &str = "unaligned_word_memcpy";

fn strip_t(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    if !super::pattern_repairs::contains(source, "M2C_UNALIGNED32") {
        return vec![];
    }
    let clean = blank(source);
    let Some(opening) = clean.iter().skip(sp.0).position(|&c| c == '{').map(|k| k + sp.0) else { return vec![] };
    let mark = re(r"=\s*M2C_UNALIGNED32\s*\(");
    let semi = re(r"\s*;");
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for hit in finditer(&mark, &clean, opening, sp.1) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        // max of rfind results (each -1 when absent), plus one
        let best = [';', '{', '}'].iter().map(|&m| rfind_in(&clean, m, opening, hs)).max().unwrap();
        let mut begin = (best + 1) as usize;
        let seg = &clean[begin..hs];
        begin += seg.len() - lstrip(seg).len();
        let end = match close_paren(&clean, he - 1) {
            Some(e) if e != 0 => e,
            _ => continue,
        };
        let Some(sc) = semi.match_at(&clean, end) else { continue };
        let to = address(strip_t(&source[begin..hs]), &clean);
        let origin = address(strip_t(&source[he..end - 1]), &clean);
        if let (Some(to), Some(origin)) = (to, origin) {
            let mut t = cs("__builtin_memcpy((char *) ");
            t.extend(to);
            t.extend(cs(", (char *) "));
            t.extend(origin);
            t.extend(cs(", 4);"));
            edits.push((begin, sc[1].unwrap(), t));
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    let mut groups: Vec<Vec<usize>> = vec![(0..edits.len()).collect()];
    if edits.len() > 1 {
        for k in 0..edits.len() {
            groups.push(vec![k]);
        }
    }
    let mut out = vec![];
    for g in groups.into_iter().take(LIMIT) {
        let mut child = source.to_vec();
        for &k in g.iter().rev() {
            let (b, e, t) = &edits[k];
            let mut n = child[..*b].to_vec();
            n.extend_from_slice(t);
            n.extend_from_slice(&child[*e..]);
            child = n;
        }
        out.push((FAMILY.to_string(), child));
    }
    out
}

/// `_address(access, context)`: the address of the word `access` reads or writes, as an expression, or `None`.
fn address(access: &[char], context: &[char]) -> Option<Text> {
    let field = re(
        r"M2C_FIELD\(\s*(?P<base>[^;{}]+?)\s*,\s*[^,;{}()]+?\*\s*,\s*(?P<offset>-?(?:0[xX][0-9A-Fa-f]+|\d+))\s*\)\Z",
    );
    if let Some(m) = field.match_at(access, 0) {
        let mut t = cs("((char *) (");
        t.extend_from_slice(group(access, &m, 1));
        t.extend(cs(") + "));
        t.extend_from_slice(group(access, &m, 2));
        t.push(')');
        return Some(t);
    }
    let deref = rx(
        &[&cs(r"\*\s*\(\s*(?:s32|u32|int|M2C_UNK|M2C_UNK32)\s*\*\s*\)\s*(?P<at>\(.*\)|[A-Za-z_]\w*)\Z")],
        DOTALL,
    );
    if let Some(m) = deref.match_at(access, 0) {
        let at = group(access, &m, 1);
        return if at[0] != '(' || close_paren(at, 0) == Some(at.len()) { Some(at.to_vec()) } else { None };
    }
    if re(r"[A-Za-z_]\w*\Z").match_at(access, 0).is_some() {
        let n = esc(access);
        if re(&format!(r"\b{n}\s*\[")).search(context, 0).is_some() {
            return Some(access.to_vec());
        }
        return if re(&format!(r"\bextern\b[^;{{}}()]*\b{n}\s*;")).search(context, 0).is_some() {
            let mut t = cs("&");
            t.extend_from_slice(access);
            Some(t)
        } else {
            None
        };
    }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unaligned_word_memcpy.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
