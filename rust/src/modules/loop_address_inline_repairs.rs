//! loop_address_inline_repairs.py: an address m2c kept in a variable across a loop, written where it is used.
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, re, re_m, span, splice, Edit};
use super::wave6m_util::*;

const IDENT: &str = r"[A-Za-z_]\w*";
const FAMILY: &str = "loop_address_inline";

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean.get(sp.0..sp.1.min(clean.len())).and_then(|r| r.iter().position(|&c| c == '{')).map(|i| i + sp.0) else {
        return vec![];
    };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let body = &clean[opening..end];
    let mut result = vec![];
    let declared_re = re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+({IDENT})\s*;[ \t]*\n"));
    for declared in declared_re.find_all(body) {
        let var = group(body, &declared, 1).to_vec();
        let vs: String = var.iter().collect();
        let stores_re = re_m(&format!(r"^[ \t]*{vs}\s*=(?!=)\s*({IDENT})\s*\+\s*(0[xX][0-9a-fA-F]+|\d+)\s*;[ \t]*\n"));
        let stores = stores_re.find_all(body);
        if stores.len() < 2 {
            continue;
        }
        let key = |s: &Vec<Option<usize>>| (group(body, s, 1).to_vec(), group(body, s, 2).to_vec());
        let first = key(&stores[0]);
        if stores.iter().any(|s| key(s) != first) {
            continue;
        }
        let (base, k) = first;
        let (d0, d1) = span(&declared, 0);
        let mention_re = re(&format!(r"(?<![\w.>]){vs}\b"));
        let mentions: Vec<_> = mention_re
            .find_all(body)
            .into_iter()
            .filter(|m| {
                let st = m[0].unwrap();
                !(d0 <= st && st < d1) && !stores.iter().any(|s| s[0].unwrap() <= st && st < s[1].unwrap())
            })
            .collect();
        if mentions.len() != 1 {
            continue;
        }
        let bs: String = base.iter().collect();
        let do_re = re(r"\s*do\b");
        let before_re = re(&format!(r"(?<![\w.>]){bs}\s*=(?!=)[^;]*;\s*$"));
        let mut ok = true;
        for s in &stores {
            let (s0, s1) = span(s, 0);
            let after = do_re.match_at(&body[s1..], 0).is_some();
            let before = before_re.search(&body[..s0], 0).is_some();
            if !(after || before) {
                ok = false;
            }
        }
        if !ok {
            continue;
        }
        let use_ = opening + mentions[0][0].unwrap();
        let mut rep = base.clone();
        rep.extend(chars(" + "));
        rep.extend_from_slice(&k);
        let mut edits: Vec<Edit> = vec![(use_, use_ + var.len(), rep), (opening + d0, opening + d1, vec![])];
        for s in &stores {
            let (s0, s1) = span(s, 0);
            edits.push((opening + s0, opening + s1, vec![]));
        }
        edits.sort();
        edits.reverse();
        result.push((FAMILY.to_string(), splice(source.to_vec(), &edits)));
    }
    result.truncate(2);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "loop_address_inline_repairs.variants" => Some(encode_variants(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
