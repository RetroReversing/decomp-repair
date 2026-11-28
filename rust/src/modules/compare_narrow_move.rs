//! compare_narrow_move.py: a narrow callee's result compared with a word local, moved so the call comes first (and the
//! callee widened). Complete for every argument.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close_paren, finditer, re, re_m, Edit};
use super::wave3_m_util::{grp, span};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeMap;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "compare_narrow_move";
const LIMIT: usize = 6;
const NARROW: &str = r"(?:unsigned\s+(?:short|char)|signed\s+(?:short|char)|short|char|[su](?:8|16))";
const WIDE: &str = r"(?:(?:unsigned|signed)[ \t]+(?:int|long)|unsigned|int|long|[su]32)";
const OP: &str = r"(?:<=|>=|==|!=|(?<![<\-])<(?!<)|(?<![>\-])>(?!>))";

fn mirror(op: &[char]) -> &'static str {
    match op.iter().collect::<String>().as_str() { "<" => ">", ">" => "<", "<=" => ">=", ">=" => "<=", "==" => "==", _ => "!=" }
}

fn idents(t: &[char]) -> Vec<Text> {
    finditer(&re(IDENT), t, 0, t.len()).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `_locals(part)`: name -> the match of its declaration (groups 1 lead, 2 type, 3 gap, 4 names).
fn locals(part: &View) -> BTreeMap<Text, Caps> {
    let local = re_m(&format!(r"^([ \t]*)({WIDE})([ \t]+)({IDENT}(?:[ \t]*,[ \t]*{IDENT})*)[ \t]*;"));
    let mut out = BTreeMap::new();
    for hit in finditer(&local, &part.clean, part.opening + 1, part.end) {
        for l in idents(grp(&part.clean, &hit, 4).unwrap()) { out.insert(l, hit.clone()); }
    }
    out
}

/// `_compares(part, source, callee, local_names)`: `(start, end, local, replacement)`.
fn compares(part: &View, source: &[char], callee: &[char], names: &BTreeMap<Text, Caps>) -> Vec<(usize, usize, Text, Option<Text>)> {
    let clean = &part.clean;
    let mut out = vec![];
    let cal = escape(callee).iter().collect::<String>();
    let before = re(r"(?:\(|&&|\|\||\?|(?<![=<>!+\-*/%&|^])=|\breturn)\s*$");
    let after = re(r"\s*(?:\)|&&|\|\||\?|;)");
    let left_re = re(&format!(r"(?<![\w.>])({IDENT})\s*({OP})\s*$"));
    let right_re = re(&format!(r"\s*{OP}\s*({IDENT})\b"));
    for hit in finditer(&re(&format!(r"(?<![\w.>]){cal}\s*\(")), clean, 0, part.end) {
        let (hs, he) = span(&hit, 0);
        if hs <= part.opening { continue; }
        let Some(end) = close_paren(clean, he - 1) else { continue };
        let call = &source[hs..end];
        let region = &clean[part.opening..hs];
        if let Some(left) = left_re.search(region, 0) {
            let x = grp(region, &left, 1).unwrap().to_vec();
            if names.contains_key(&x) {
                let start = part.opening + left[0].unwrap();
                if before.search(&clean[..start], 0).is_some() && after.match_at(clean, end).is_some() {
                    let op = grp(region, &left, 2).unwrap();
                    let mut t = call.to_vec();
                    t.extend(cs(&format!(" {} ", mirror(op))));
                    t.extend_from_slice(&x);
                    out.push((start, end, x, Some(t)));
                }
                continue;
            }
        }
        if let Some(right) = right_re.match_at(clean, end) {
            let x = grp(clean, &right, 1).unwrap().to_vec();
            if names.contains_key(&x) && before.search(&clean[..hs], 0).is_some() && after.match_at(clean, right[1].unwrap()).is_some() {
                out.push((hs, right[1].unwrap(), x, None));
            }
        }
    }
    out
}

/// `_retype(locals_, chosen, narrow)`.
fn retype(locals_: &BTreeMap<Text, Caps>, chosen: &[Text], narrow: &[char], clean: &[char]) -> Vec<Edit> {
    let mut hits: BTreeMap<usize, &Caps> = BTreeMap::new();
    for x in chosen { let h = &locals_[x]; hits.insert(h[0].unwrap(), h); }
    let mut out = vec![];
    for h in hits.values() {
        let names = idents(grp(clean, h, 4).unwrap());
        let kept: Vec<&Text> = names.iter().filter(|n| !chosen.contains(n)).collect();
        let join = |v: Vec<&Text>| v.iter().map(|t| t.iter().collect::<String>()).collect::<Vec<_>>().join(", ");
        let mut text = format!("{} {};", narrow.iter().collect::<String>(), join(names.iter().filter(|n| chosen.contains(n)).collect()));
        if !kept.is_empty() {
            text = format!("{} {};\n{}{}", grp(clean, h, 2).unwrap().iter().collect::<String>(), join(kept), grp(clean, h, 1).unwrap().iter().collect::<String>(), text);
        }
        out.push((h[4].unwrap(), h[1].unwrap(), cs(&text)));
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let locals_ = locals(&part);
    let mut out: Vec<Text> = vec![];
    let decl_re = re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?((?:volatile\s+)?({NARROW}))[ \t]+({IDENT})\s*\([^;{{}}]*\)\s*;"));
    for decl in finditer(&decl_re, &part.clean, 0, part.opening) {
        let dname = grp(&part.clean, &decl, 3).unwrap();
        if dname == name { continue; }
        let cmp = compares(&part, source, dname, &locals_);
        if cmp.is_empty() { continue; }
        let base: Text = {
            let b = grp(&part.clean, &decl, 2).unwrap();
            let mut words: Vec<Text> = vec![];
            let mut cur: Text = vec![];
            for &c in b { if py_isspace(c) { if !cur.is_empty() { words.push(std::mem::take(&mut cur)); } } else { cur.push(c); } }
            if !cur.is_empty() { words.push(cur); }
            words.join(&' ')
        };
        let mut edits: Vec<Edit> = vec![(decl[2].unwrap(), decl[3].unwrap(), cs("s32"))];
        let mut chosen: Vec<Text> = cmp.iter().map(|c| c.2.clone()).collect();
        chosen.sort();
        chosen.dedup();
        edits.extend(retype(&locals_, &chosen, &base, &part.clean));
        let swaps: Vec<Edit> = cmp.iter().filter_map(|(s, e, _, t)| t.clone().map(|t| (*s, *e, t))).collect();
        if !swaps.is_empty() {
            let mut all = edits.clone();
            all.extend(swaps);
            out.push(edit(source, &all));
        }
        out.push(edit(source, &edits));
    }
    let mut uniq: Vec<Text> = vec![];
    for t in out { if !uniq.contains(&t) { uniq.push(t); } }
    let _ = strip;
    uniq.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_narrow_move.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
