//! load_scale_fold.py: `m = *p; ...; m *= 3;` written as `m = *p * 3;`. Complete for every argument.
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{grp, span, strip};
use super::{cs, escape};
use std::collections::BTreeMap;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "load_scale_fold";
const SITES: usize = 8;
const BETWEEN: usize = 8;
const KIND: &str = r"(?:(?:unsigned|signed)\s+)?(?:int|long)|[su]32|(?:unsigned|signed)";
const STOP: &str = r"\b(?:goto|return|break|continue|case|default|if|else|while|for|do|switch)\b|\+\+|--";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn locals(part: &View) -> Vec<Text> {
    let mut names: BTreeMap<Text, usize> = BTreeMap::new();
    let region = slice(&part.clean, part.opening, part.end);
    for d in re(&format!(r"(?:\A|(?<=[;{{}}]))\s*(?:{KIND})\s+({IDENT})\s*;")).find_all(region) {
        *names.entry(grp(region, &d, 1).unwrap().to_vec()).or_insert(0) += 1;
    }
    names
        .into_iter()
        .filter(|(n, c)| *c == 1 && re(&format!(r"(?&)\s*{}\b", esc(n))).search(part.body(), 0).is_none())
        .map(|(n, _)| n)
        .collect()
}

fn sites(part: &View) -> Vec<(Caps, Caps, Text)> {
    let mut found = vec![];
    let known = locals(part);
    let set = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*([^;{{}}=?:]+?)\s*;"));
    let stop = re(STOP);
    let load = re(r"\[|->|\A\s*\*|\(\s*\*");
    let sizeof = re(r"\b(?:sizeof)\b");
    let statement = re(r"\s*([^;{}:?]*;)");
    for hit in finditer(&set, &part.clean, part.opening + 1, part.end - 1) {
        let (v, e) = (grp(&part.clean, &hit, 1).unwrap(), grp(&part.clean, &hit, 2).unwrap());
        let vb = format!(r"\b{}\b", esc(v));
        if !known.iter().any(|k| k == v) || re(&vb).search(e, 0).is_some() || load.search(e, 0).is_none()
            || sizeof.search(e, 0).is_some() || stop.search(e, 0).is_some()
        {
            continue;
        }
        let scale = re(&format!(r"\A(?:\s*{}\s*\*=\s*({NUMBER})\s*;)\Z", esc(v)));
        let mut pos = hit[1].unwrap();
        for _ in 0..BETWEEN + 1 {
            let st = if pos <= part.clean.len() { statement.match_at(&part.clean, pos) } else { None };
            let Some(st) = st else { break };
            if pos >= part.end {
                break;
            }
            let s = grp(&part.clean, &st, 1).unwrap();
            if let Some(sc) = scale.match_at(s, 0) {
                found.push((hit.clone(), st.clone(), grp(s, &sc, 1).unwrap().to_vec()));
                break;
            }
            if re(&vb).search(s, 0).is_some() || stop.search(s, 0).is_some() {
                break;
            }
            pos = st[1].unwrap();
        }
    }
    found.truncate(SITES);
    found
}

fn fold(source: &[char], site: &(Caps, Caps, Text)) -> Vec<Edit> {
    let (hit, statement, factor) = site;
    let (es, ee) = span(hit, 2);
    let mut expression: Text = source[es..ee].to_vec();
    let simple = re(&format!(r"\A(?:\*?\s*{IDENT}(?:\s*\[[^\[\]]*\])?(?:\s*(?:->|\.)\s*{IDENT})*)\Z"));
    if simple.match_at(strip(&expression), 0).is_none() {
        let mut w = cs("(");
        w.extend_from_slice(strip(&expression));
        w.push(')');
        expression = w;
    }
    let mut rep: Text = strip(&expression).to_vec();
    rep.extend(cs(" * "));
    rep.extend_from_slice(factor);
    vec![(es, ee, rep), (statement[0].unwrap(), statement[3].unwrap(), vec![])]
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let found = sites(&part);
    let mut out: Vec<Text> = found.iter().map(|s| edit(source, &fold(source, s))).collect();
    if found.len() > 1 {
        let all: Vec<Edit> = found.iter().flat_map(|s| fold(source, s)).collect();
        out.insert(0, edit(source, &all));
    }
    let mut unique: Vec<Text> = vec![];
    for t in out {
        if !unique.contains(&t) {
            unique.push(t);
        }
    }
    unique.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "load_scale_fold.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
