//! postinc_copy_split.py: a post-increment copy `x = v++;` written as two locals `t = v++; x = t;`.
use super::integer_repair_support::{edit, view, INTEGER, IDENT};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::cs;

const FAMILY: &str = "postinc_copy_split";
const LIMIT: usize = 8;
type S = Vec<char>;

fn txt(t: &[char], m: &[Option<usize>], k: usize) -> S {
    t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    if re(r"\b(?:asm|__asm__|volatile)\b").search(body, 0).is_some() || re("__repair_postinc_").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let statement = re_m(&format!(r"(?:(?<=[;{{}}])|^)([ \t]*)({IDENT})\s*=\s*({IDENT})\s*(\+\+|--)\s*;"));
    let declaration = re(&format!(r"(?<![\w*])({INTEGER})\s+({IDENT})\s*;"));
    let integer_full = re(&format!(r"^(?:{INTEGER})$"));
    let mut sites: Vec<(Vec<Option<usize>>, Vec<Option<usize>>)> = vec![];
    for hit in finditer(&statement, &part.clean, part.opening, part.end) {
        let (dest, var) = (txt(&part.clean, &hit, 2), txt(&part.clean, &hit, 3));
        if dest == var || integer_full.search(&dest, 0).is_some() || hit[0].unwrap() < part.opening {
            continue;
        }
        let mut found = None;
        for d in finditer(&declaration, &part.clean, part.opening, hit[0].unwrap()) {
            if txt(&part.clean, &d, 2) == dest {
                found = Some(d);
            }
        }
        if let Some(d) = found {
            sites.push((hit, d));
        }
    }
    if sites.is_empty() {
        return vec![];
    }
    let build = |chosen: &[&(Vec<Option<usize>>, Vec<Option<usize>>)]| -> S {
        let mut edits: Vec<Edit> = vec![];
        let mut declared: Vec<(usize, S)> = vec![];
        for (number, (hit, decl)) in chosen.iter().enumerate() {
            let temp = format!("__repair_postinc_{number}");
            let (dest, var, op) = (txt(&part.clean, hit, 2), txt(&part.clean, hit, 3), txt(&part.clean, hit, 4));
            let mut rep = cs(&format!("{temp} = "));
            rep.extend(&var);
            rep.extend(&op);
            rep.extend(cs("; "));
            rep.extend(&dest);
            rep.extend(cs(&format!(" = {temp};")));
            edits.push((hit[4].unwrap(), hit[1].unwrap(), rep));
            let mut d = cs(" ");
            d.extend(txt(&part.clean, decl, 1));
            d.extend(cs(&format!(" {temp};")));
            let at = decl[1].unwrap();
            match declared.iter_mut().find(|(k, _)| *k == at) {
                Some((_, v)) => v.extend(d),
                None => declared.push((at, d)),
            }
        }
        for (at, text) in declared {
            edits.push((at, at, text));
        }
        edit(source, &edits)
    };
    let mut plans: Vec<Vec<&(Vec<Option<usize>>, Vec<Option<usize>>)>> = vec![];
    if sites.len() > 1 {
        plans.push(sites.iter().collect());
    }
    for s in &sites {
        plans.push(vec![s]);
    }
    let mut results: Vec<(S, S)> = vec![];
    for chosen in plans {
        let text = build(&chosen);
        if text != source && !results.iter().any(|(_, t)| *t == text) {
            results.push((cs(FAMILY), text));
        }
        if results.len() >= LIMIT {
            break;
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "postinc_copy_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
