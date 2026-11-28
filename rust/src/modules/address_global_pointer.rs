//! address_global_pointer.py: a global word `extern s32 D_...;` only used as the left operand of `+`, redeclared `u8 *`.
//! `None` (keep the Python): the function has no `{` after its name in the blanked text (Python slices from -1).
use super::q_util::*;
use super::{cs, rx};

const FAMILY: &str = "address_global_pointer";
const IDENT: &str = r"[A-Za-z_]\w*";

fn base_only(body: &[char], name: &str) -> bool {
    let mention = rx(&[&cs(&format!(r"(?<![\w.>])\b{name}\b"))], 0);
    let after = rx(&[&cs(r"\s*\+(?![+=])")], 0);
    let before = rx(&[&cs(r"(?:[(,;{}]|(?<![=!<>+\-*/%&|^])=|\breturn)\s*$")], 0);
    let ms = mention.find_all(body);
    !ms.is_empty() && ms.iter().all(|m| after.match_at(body, m[1].unwrap()).is_some() && before.search(&body[..m[0].unwrap()], 0).is_some())
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = super::csource::find(source, name) else { return Some(vec![]) };
    let clean = super::csource::blank(source);
    let open = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let body = &clean[open..span.1];
    let shared = super::csource::blank(header);
    let decl = rx(&[&cs(&format!(r"(?m)^[ \t]*extern[ \t]+(?P<kind>M2C_UNK(?:32)?|s32|u32|int)[ \t]+(?P<name>{IDENT})[ \t]*;"))], 0);
    let (ki, ni) = (gi(&decl, "kind"), gi(&decl, "name"));
    let mut found: Vec<(Text, (usize, usize))> = vec![];
    for d in decl.find_all(&clean[..span.0]) {
        let symbol = grp(&clean, &d, ni).unwrap().to_vec();
        let sy: String = symbol.iter().collect();
        let word = rx(&[&cs(&format!(r"\b{sy}\b"))], 0);
        if word.search(&shared, 0).is_none() && base_only(body, &sy) {
            let v = (d[2 * ki].unwrap(), d[2 * ni].unwrap());
            match found.iter_mut().find(|(k, _)| *k == symbol) {
                Some(e) => e.1 = v,
                None => found.push((symbol, v)),
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = (0..found.len()).map(|i| vec![i]).collect();
    if found.len() > 1 {
        groups.push((0..found.len()).collect());
    }
    let mut out = vec![];
    for g in groups {
        let mut text = source.to_vec();
        let mut edits: Vec<(usize, usize)> = g.iter().map(|&i| found[i].1).collect();
        edits.sort();
        edits.reverse();
        for (a, b) in edits {
            text = cat(&[&text[..a], &cs("u8 *"), &text[b..]]);
        }
        out.push((cs(FAMILY), text));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "address_global_pointer.variants" => {
            if a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let header = if a[2] == "none" { vec![] } else { text(a[2]) };
            Some(variants(&text(a[0]), &text(a[1]), &header).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
