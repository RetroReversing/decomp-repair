//! arm_constant_pair.py: a literal that only seems constant, assigned in both arms of the `if` that picks its sibling.
use super::csource::{blank, find, strip};
use super::{cs, escape, rx};
use crate::scan::py_isspace;

const FAMILY: &str = "arm_constant_pair";
const FAMILY_STATEMENT: &str = "arm_constant_pair_statement";
type S = Vec<char>;

const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";

fn cat(parts: &[&[char]]) -> S {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn lstrip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    &t[a..]
}
fn names(w: &[char], t: &[char]) -> bool {
    rx(&[&cs(r"(?<![\w.>])"), &escape(w), &cs(r"\b")], 0).search(t, 0).is_some()
}

fn statement_children(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(S, S)> {
    let arm = |v: &str, k: &str| format!(r"\{{?\s*(?P<{v}>{ID})\s*=\s*(?P<{k}>{NUM})\s*;\s*\}}?");
    let pat = format!(
        r"(?<![\w.>])(?P<w>{ID})\s*=\s*(?P<k>{NUM})\s*;(?P<gap>\s*)if\s*\((?P<c>[^;{{}}]*)\)\s*{}\s*else\s*{}",
        arm("v1", "k1"),
        arm("v2", "k2")
    );
    let re = rx(&[&cs(&pat)], 0);
    let view = &clean[..hi.min(clean.len())];
    let mut out = vec![];
    let (mut pos, mut adv) = (lo, false);
    while let Some(m) = re.search_from(view, pos, adv) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        adv = ms == me;
        pos = me;
        let g = |n: usize| view[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].to_vec();
        let (w, k, gap, c, v1, k1, v2, k2) = (g(1), g(2), g(3), g(4), g(5), g(6), g(7), g(8));
        let v = v1;
        if v2 != v || w == v || names(&w, &c) {
            continue;
        }
        if !names(&w, &view[me..]) {
            continue;
        }
        let arms = cat(&[
            &gap, &cs("if ("), strip(&c), &cs(") { "), &w, &cs(" = "), &k, &cs("; "), &v, &cs(" = "), &k1, &cs("; } else { "), &w, &cs(" = "), &k, &cs("; "), &v,
            &cs(" = "), &k2, &cs("; }"),
        ]);
        let matched = &source[ms..me];
        let keep = matched.iter().rposition(|&c| !py_isspace(c)).map_or(0, |i| i + 1);
        out.push((cs(FAMILY_STATEMENT), cat(&[&source[..ms], lstrip(&arms), &matched[keep..], &source[me..]])));
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let mut out = statement_children(source, &clean, lo, hi);
    let hi_c = hi.min(clean.len());
    let view = &clean[..hi_c];
    let pick_re = rx(
        &[&cs(&format!(r"(?<![\w.>])(?P<v>{ID})\s*=\s*(?P<c>(?:[^;?{{}}=]|[!=<>]=)+?)\s*\?\s*(?P<k1>{NUM})\s*:\s*(?P<k2>{NUM})\s*;"))],
        0,
    );
    let scale_re = rx(&[&cs(&format!(r"(?<![\w.>])(?P<w>{ID})\s*=\s*\(\s*(?P<k>{NUM})\s*\*(?P<e>[^;]*)\)\s*/(?P<f>[^;]*);"))], 0);
    let (mut pos, mut adv) = (lo, false);
    while let Some(p) = pick_re.search_from(view, pos, adv) {
        let (ps, pe) = (p[0].unwrap(), p[1].unwrap());
        adv = ps == pe;
        pos = pe;
        let g = |n: usize| view[p[2 * n].unwrap()..p[2 * n + 1].unwrap()].to_vec();
        let (v, c, k1, k2) = (g(1), g(2), g(3), g(4));
        let (mut spos, mut sadv) = (pe, false);
        while let Some(sc) = scale_re.search_from(view, spos, sadv) {
            let (ss, se) = (sc[0].unwrap(), sc[1].unwrap());
            sadv = ss == se;
            spos = se;
            let between = &clean[pe..ss];
            let w = view[sc[2].unwrap()..sc[3].unwrap()].to_vec();
            if between.iter().filter(|&&x| x == ';').count() > 3 || w == v || between.contains(&'{') || between.contains(&'}') {
                break;
            }
            if names(&w, between) {
                continue;
            }
            let (ka, kb) = (sc[4].unwrap(), sc[5].unwrap());
            let k = view[ka..kb].to_vec();
            let arms = cat(&[
                &cs("if ("), strip(&c), &cs(") { "), &w, &cs(" = "), &k, &cs("; "), &v, &cs(" = "), &k1, &cs("; } else { "), &w, &cs(" = "), &k, &cs("; "), &v,
                &cs(" = "), &k2, &cs("; }"),
            ]);
            let edited = cat(&[&source[..ka], &w, &source[kb..]]);
            let edited = cat(&[&edited[..ps], &arms, &edited[pe..]]);
            out.push((cs(FAMILY), edited));
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_constant_pair.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
