//! loop_counter_own.py: a loop counter that the function also uses for unrelated values gets a variable of its own.
//! Complete for every argument.
use super::c_scan;
use super::integer_repair_support::{address_taken, edit, view, IDENT, INTEGER};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{grp, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "loop_counter_own";
const LIMIT: usize = 4;

fn word(v: &[char]) -> crate::pyre::Regex {
    let v: String = escape(v).iter().collect();
    re(&format!(r"\b{v}\b"))
}

/// `_sets_first(clean, lo, hi, v)`.
fn sets_first(clean: &[char], lo: usize, hi: usize, v: &[char]) -> bool {
    let w = word(v);
    let Some(first) = w.search(slice(clean, lo, hi), 0) else { return true };
    let at = lo + first[0].unwrap();
    if re(r"(?:^|[;{}:])\s*$").search(slice(clean, lo, at), 0).is_none() && re(r"[;{}:]\s*$").search(slice(clean, 0, at), 0).is_none() {
        return false;
    }
    let vs: String = v.iter().collect();
    let Some(set) = re(&format!(r"{vs}\s*=(?!=)\s*([^;]*);")).match_at(slice(clean, at, hi), 0) else { return false };
    let e = grp(slice(clean, at, hi), &set, 1).unwrap();
    w.search(e, 0).is_none()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|goto)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut results = vec![];
    let for_ = re(&format!(r"\bfor\s*\(\s*({IDENT})\s*=\s*[^;]*;"));
    let segment = re(r"\b(?:case\b[^;{}]*?[^:]:(?!:)|default\s*:)");
    for lp in finditer(&for_, clean, part.opening + 1, part.end) {
        let lstart = lp[0].unwrap();
        let v = grp(clean, &lp, 1).unwrap().to_vec();
        let region = slice(clean, part.opening, part.end);
        let vs: String = v.iter().collect();
        let Some(decl) = re_m(&format!(r"^([ \t]*)({INTEGER})\s+{vs}\s*;")).search(region, 0) else { continue };
        if address_taken(part.body(), &v) { continue; }
        let Some(paren) = clean[lstart..].iter().position(|&c| c == '(').map(|p| p + lstart) else { continue };
        let header = c_scan::close(clean, paren as isize, &['('], &[')']).unwrap();
        if header < 0 { continue; }
        let header = header as usize;
        let rest = slice(clean, header + 1, part.end);
        let end: isize = if let Some(after) = re(r"\s*\{").match_at(rest, 0) {
            c_scan::close(clean, (header + 1 + after[1].unwrap() - 1) as isize, &['{'], &['}']).unwrap() + 1
        } else {
            match clean[header + 1..].iter().position(|&c| c == ';') { Some(p) => (header + 1 + p + 1) as isize, None => 0 }
        };
        if end <= 0 { continue; }
        let end = end as usize;
        let dend = part.opening + decl[1].unwrap();
        let before = slice(clean, dend, lstart);
        let w = word(&v);
        if w.search(before, 0).is_some() || w.search(slice(clean, end, part.end), 0).is_none() { continue; }
        let mut cuts = vec![end];
        cuts.extend(finditer(&segment, clean, end, part.end).iter().map(|m| m[0].unwrap()));
        cuts.push(part.end);
        if !cuts.windows(2).all(|c| sets_first(clean, c[0], c[1], &v)) { continue; }
        let mut fresh = v.clone();
        fresh.extend(cs("_loop"));
        if word(&fresh).search(clean, 0).is_some() { continue; }
        let mut edits: Vec<Edit> = w.find_all(slice(clean, lstart, end)).iter()
            .map(|m| { let (a, b) = span(m, 0); (a + lstart, b + lstart, fresh.clone()) }).collect();
        let mut ins: Text = cs("\n");
        ins.extend_from_slice(grp(region, &decl, 1).unwrap());
        ins.extend_from_slice(grp(region, &decl, 2).unwrap());
        ins.push(' ');
        ins.extend_from_slice(&fresh);
        ins.push(';');
        edits.push((dend, dend, ins));
        results.push((cs(FAMILY), edit(source, &edits)));
        if results.len() >= LIMIT { break; }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_counter_own.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
