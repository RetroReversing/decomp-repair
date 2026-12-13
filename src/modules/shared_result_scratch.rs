//! shared_result_scratch.py: successive pointer results tested and filled through one scratch local.
//! Complete for every argument (no keep-Python domain).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from, splice, Edit};
use super::wave3_m_util::{grp, span};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "shared_result_scratch";
const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";
const SCRATCH: &str = "shared_result";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn site_re() -> Regex {
    re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<var>{IDENT})[ \t]*=[ \t]*(?P<call>{IDENT}[ \t]*\([^;{{}}]*\))[ \t]*;(?P<between>(?:\s*[^;{{}}\n]+;){{0,3}}?)\s*if\s*\(\s*(?P=var)\s*(?:!=\s*(?:NULL|0)\s*)?\)\s*\{{"
    ))
}

fn named(var: &[char]) -> Regex {
    re(&format!(r"(?<![\w.])(?<!->){}\b", e(var)))
}

struct Site {
    hit: Caps,
    arm_end: usize,
    decl: Caps,
}

/// `_sites(clean, opening, end)`: `(match, arm end, declaration match)` for each guarded call result one scratch could receive.
fn sites(clean: &[char], opening: usize, end: usize) -> Vec<Site> {
    let body = slice(clean, opening, end);
    let mut found = vec![];
    for hit in site_re().find_all(body) {
        let var = grp(body, &hit, 2).unwrap().to_vec();
        let arm_open = hit[1].unwrap() - 1;
        let arm_end = close(body, arm_open, '{', '}');
        let ve = e(&var);
        let decl = re_m(&format!(r"^[ \t]*(?P<type>(?:struct[ \t]+)?{IDENT}[ \t]*\*+)[ \t]*{ve}[ \t]*;[ \t]*\n")).search(body, 0);
        let (Some(arm_end), Some(decl)) = (arm_end, decl) else { continue };
        if named(&var).search(grp(body, &hit, 4).unwrap(), 0).is_some() {
            continue;
        }
        let writes = re(&format!(
            r"(?<![\w.>*]){ve}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{ve}\b|\b{ve}\s*(?:\+\+|--)|(?&)\s*{ve}\b(?!\s*(?:->|\[))"
        ))
        .find_all(body);
        if writes.len() != 1 {
            continue;
        }
        found.push(Site { hit, arm_end, decl });
    }
    found
}

fn nows(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    if slice(&clean, opening, end).contains(&'#') || re(&format!(r"\b{SCRATCH}\b")).search(&clean, 0).is_some() {
        return vec![];
    }
    let body = slice(&clean, opening, end);
    let mut groups: Vec<(Text, Vec<Site>)> = vec![];
    for site in sites(&clean, opening, end) {
        let key = nows(grp(body, &site.decl, 1).unwrap());
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push(site),
            None => groups.push((key, vec![site])),
        }
    }
    let mut result = vec![];
    for (_, list) in &groups {
        if list.len() < 2 || list.windows(2).any(|w| w[0].arm_end > w[1].hit[0].unwrap()) {
            continue;
        }
        result.push((FAMILY.to_string(), rewrite(source, &clean, opening, end, list)));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

fn rewrite(source: &[char], clean: &[char], opening: usize, end: usize, sites: &[Site]) -> Text {
    let body = slice(source, opening, end).to_vec();
    let blank_ = slice(clean, opening, end);
    let mut edits: Vec<Edit> = vec![];
    for Site { hit, arm_end, decl } in sites {
        let var = grp(blank_, hit, 2).unwrap().to_vec();
        let nm = named(&var);
        let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
        let (hs, _) = (hit[0].unwrap(), 0);
        let kept = nm.find_all(blank_).iter().any(|u| {
            let us = u[0].unwrap();
            !((hs <= us && us < *arm_end) || (ds <= us && us < de))
        });
        let indent = grp(blank_, hit, 1).unwrap();
        let mut copy: Text = vec![];
        if kept {
            copy.push('\n');
            copy.extend_from_slice(indent);
            copy.extend_from_slice(&var);
            copy.extend(cs(&format!(" = {SCRATCH};")));
        }
        let (bs, be) = span(hit, 4);
        let (vs, _) = span(hit, 2);
        let (cs_, ce) = span(hit, 3);
        let mut first: Text = cs(&format!("{SCRATCH} = "));
        first.extend_from_slice(&body[cs_..ce]);
        edits.push((vs, ce, first));
        let mut mid = cs(";");
        mid.extend(copy);
        edits.push((ce, bs, mid));
        let mut pos = be;
        let uses: Vec<Caps> = {
            let t = &blank_[..(*arm_end).min(blank_.len())];
            let mut out = vec![];
            let mut adv = false;
            while let Some(c) = nm.search_from(t, pos, adv) {
                let (s, en) = (c[0].unwrap(), c[1].unwrap());
                adv = en == s;
                pos = en;
                out.push(c);
            }
            out
        };
        for u in uses {
            edits.push((u[0].unwrap(), u[1].unwrap(), cs(SCRATCH)));
        }
        if !kept {
            edits.push((ds, de, vec![]));
        }
    }
    let first = &sites[0].decl;
    let ty = super::wave3_m_util::strip(grp(blank_, first, 1).unwrap());
    let gap = if ty.last() == Some(&'*') { "" } else { " " };
    let fs = first[0].unwrap();
    let tail = slice_from(blank_, fs);
    let ws = re(r"[ \t]*").match_at(tail, 0).unwrap()[1].unwrap();
    let mut ins: Text = tail[..ws].to_vec();
    ins.extend_from_slice(ty);
    ins.extend(cs(&format!("{gap}{SCRATCH};\n")));
    edits.push((fs, fs, ins));
    edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    let body = splice(body, &edits);
    let mut out = slice(source, 0, opening).to_vec();
    out.extend(body);
    out.extend_from_slice(slice_from(source, end));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_result_scratch.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
