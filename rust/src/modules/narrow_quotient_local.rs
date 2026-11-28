//! narrow_quotient_local.py: a 16-bit mask on a quotient stored in a word local: the local becomes a halfword and the
//! operands signed. Nothing is left to Python.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::{cs, escape};

type S = Vec<char>;
const FAMILY: &str = "narrow_quotient_local";
const LIMIT: usize = 4;
const WORD: &str = r"(?:s32|int|u32|unsigned(?:\s+int)?)";
const UNSIGNED: &str = r"(?:u32|unsigned(?:\s+int)?)";

fn esc(x: &[char]) -> String { escape(x).iter().collect() }
fn st(x: &[char]) -> String { x.iter().collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let quotient = re(&format!(
        r"(?<![\w.>])(?P<x>{IDENT})\s*=\s*\(\s*(?P<e>\(.*?\)|{IDENT})\s*/\s*(?P<k>\d+)\s*\)\s*&\s*0[xX]0*[fF]{{4}}\s*;"
    ));
    let region = slice(clean, part.opening, part.end);
    let ident = re(IDENT);
    let mut result: Vec<(S, S)> = vec![];
    for hit in finditer(&quotient, clean, part.opening, part.end) {
        let local = group(clean, &hit, quotient.names["x"]);
        let l = esc(local);
        let Some(decl) = re_m(&format!(r"^([ \t]*){WORD}[ \t]+{l}[ \t]*;")).search(region, 0) else { continue };
        let assigns = re(&format!(r"(?<![\w.>]){l}\s*=(?!=)")).find_all(region).len();
        if assigns != 1 {
            continue;
        }
        let (a, b) = (part.opening + decl[0].unwrap(), part.opening + decl[1].unwrap());
        let indent = slice(region, decl[2].unwrap(), decl[3].unwrap());
        let (es, ee) = (hit[2 * quotient.names["e"]].unwrap(), hit[2 * quotient.names["e"] + 1].unwrap());
        let k = st(group(clean, &hit, quotient.names["k"]));
        let narrow = vec![
            (a, b, cs(&format!("{}u16 {};", st(indent), st(local)))),
            (hit[0].unwrap(), hit[1].unwrap(), cs(&format!("{} = ({} / {k});", st(local), st(slice(source, es, ee))))),
        ];
        let mut seen: Vec<S> = vec![];
        let mut operands = vec![];
        for m in ident.find_all(group(clean, &hit, quotient.names["e"])) {
            let id = group(group(clean, &hit, quotient.names["e"]), &m, 0).to_vec();
            if seen.contains(&id) {
                continue;
            }
            seen.push(id.clone());
            let pat = re_m(&format!(r"^([ \t]*){UNSIGNED}[ \t]+{}[ \t]*;", esc(&id)));
            if let Some(u) = pat.search(region, 0) {
                let ind = st(slice(region, u[2].unwrap(), u[3].unwrap()));
                operands.push((part.opening + u[0].unwrap(), part.opening + u[1].unwrap(), cs(&format!("{ind}s32 {};", st(&id)))));
            }
        }
        if !operands.is_empty() {
            let mut all = narrow.clone();
            all.extend(operands);
            result.push((cs(FAMILY), edit(source, &all)));
        }
        result.push((cs(FAMILY), edit(source, &narrow)));
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_quotient_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
