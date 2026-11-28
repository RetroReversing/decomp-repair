//! measured_kmc_halfword_flag_table.py: try the halfword flag access shown by a target for an inferred byte table.
//! Nothing is left to Python.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, escape};

type S = Vec<char>;


/// `rows` are `(marker, target, candidate)` triples.
/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(S, S, S)]) -> Vec<(S, S)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\bvolatile\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let flag = re(&format!(
        r"(?P<lhs>\*\(\s*(?P<table>{IDENT})\s*\+\s*(?P<index>{IDENT})\s*\))\s*=\s*(?P<rhs>\*\(\s*(?P=table)\s*\+\s*(?P=index)\s*\))\s*\|\s*{NUMBER}\s*;"
    ));
    let body = part.body();
    let matches = finditer(&flag, body, 0, body.len());
    if matches.len() != 1 {
        return vec![];
    }
    let hit = &matches[0];
    let g = |n: &str| flag.names[n];
    let table = group(body, hit, g("table")).to_vec();
    let mut context = part.clean.clone();
    context.push('\n');
    context.extend_from_slice(header);
    let t = escape(&table).iter().collect::<String>();
    if re(&format!(r"\bextern\s+char\s+{t}\s*\[\s*\]\s*;")).search(&context, 0).is_none() {
        return vec![];
    }
    let full = |op: &str| re(&format!(r"(?:\b{op}\s+\$\w+,\s*%lo\({t}\)\(\$\w+\))\Z"));
    let (left_load, right_load, left_store, right_store) = (full("lhu"), full("lbu"), full("sh"), full("sb"));
    let changed: Vec<&(S, S, S)> = rows.iter().filter(|r| r.0 != [' ']).collect();
    let fm = |r: &Regex2, x: &S| r.match_at(x, 0).is_some();
    if !changed.iter().any(|r| fm(&left_load, &r.1) && fm(&right_load, &r.2))
        || !changed.iter().any(|r| fm(&left_store, &r.1) && fm(&right_store, &r.2))
    {
        return vec![];
    }
    let start = part.opening + 1;
    let index = group(body, hit, g("index")).iter().collect::<String>();
    let cast = cs(&format!("*(u16 *)({} + {index})", table.iter().collect::<String>()));
    let (l, r) = (flag.names["lhs"], flag.names["rhs"]);
    let fixed = edit(
        source,
        &[
            (start + hit[2 * l].unwrap(), start + hit[2 * l + 1].unwrap(), cast.clone()),
            (start + hit[2 * r].unwrap(), start + hit[2 * r + 1].unwrap(), cast),
        ],
    );
    vec![(cs("measured_halfword_flag_table"), fixed)]
}
type Regex2 = crate::pyre::Regex;

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_halfword_flag_table.variants" => {
            let rows: Vec<(S, S, S)> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
