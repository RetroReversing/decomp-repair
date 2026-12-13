//! phase_donor_repairs.py: a later phase's scratch values written through the dead locals of an earlier phase.
//! Texts are `&[char]`, offsets code points. Complete.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::line_scan::with_local;
use super::pattern_repairs::{contains, re, re_m, slice, Edit};
use super::wave3_m_util::{grp, join};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "phase_donor";
const SCALAR: &str = "scalar_member_local";
const ADDRESS: &str = "address_donor";
const PRODUCT: &str = "product_donor";
const LIMIT: usize = 24;
const WORD: &str = r"(?:s32|u32|int|unsigned(?:\s+int)?|signed(?:\s+int)?|long)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn loops(part: &View) -> bool {
    re_m(r"\b(?:for|while|do|goto)\b|^\s*\w+\s*:(?!:)").search(part.body(), 0).is_some()
}

/// `_words(part)`: plain 32-bit integer locals, name -> (start, end) of the declaration statement.
fn words(part: &View) -> Vec<(Text, (usize, usize))> {
    let mut found: Vec<(Text, (usize, usize))> = vec![];
    let region = slice(&part.clean, part.opening + 1, part.end);
    for m in re_m(&format!(r"^[ \t]*(?:register\s+)?{WORD}\s+({IDENT})\s*;")).find_all(region) {
        let name = region[m[2].unwrap()..m[3].unwrap()].to_vec();
        let n = esc(&name);
        if re(&format!(r"(?&)\s*{n}\b")).search(part.body(), 0).is_some()
            || re(&format!(r"\b{n}\s*[;=,]")).find_all(part.body()).is_empty()
        {
            continue;
        }
        let span = (part.opening + 1 + m[0].unwrap(), part.opening + 1 + m[1].unwrap());
        if let Some(e) = found.iter_mut().find(|(k, _)| *k == name) {
            e.1 = span;
        } else {
            found.push((name, span));
        }
    }
    found
}

/// `_dead_before(part, name, decl_end, at)`.
fn dead_before(part: &View, name: &[char], decl_end: usize, at: usize) -> Option<usize> {
    let n = esc(name);
    let hits: Vec<usize> = re(&format!(r"(?<![\w.>]){n}\b")).find_all(slice(&part.clean, decl_end, part.end)).iter().map(|m| m[0].unwrap()).collect();
    let before: Vec<usize> = hits.iter().copied().filter(|&s| decl_end + s < at).collect();
    let after = hits.iter().any(|&s| decl_end + s >= at);
    if after || before.len() < 2 {
        return None;
    }
    let assign = re(&format!(r"{n}\s*(?:[-+*&|^]|<<|>>)?=(?!=)"));
    let assigned = before.iter().any(|&s| assign.match_at(slice(&part.clean, decl_end + s, part.clean.len()), 0).is_some());
    if assigned { Some(decl_end + before[before.len() - 1]) } else { None }
}

fn scalar_member_local(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut out = vec![];
    let region = slice(&part.clean, part.opening + 1, part.end);
    let union_re = re(&format!(r"(?:register\s+)?union\s*(?:{IDENT}\s*)?\{{([^{{}}]*)\}}\s*({IDENT})\s*;"));
    for union in union_re.find_all(region) {
        let members_text: Text = region[union[2].unwrap()..union[3].unwrap()].iter().map(|&c| if c == '*' { ' ' } else { c }).collect();
        let mut members: Vec<(Text, Text)> = vec![];
        for m in re(&format!(r"([\w\s]+?)\s+\*?\s*({IDENT})\s*;")).find_all(&members_text) {
            let t = strip(&members_text[m[2].unwrap()..m[3].unwrap()]).to_vec();
            let n = members_text[m[4].unwrap()..m[5].unwrap()].to_vec();
            if let Some(e) = members.iter_mut().find(|(k, _)| *k == n) {
                e.1 = t;
            } else {
                members.push((n, t));
            }
        }
        let get = |k: &str| members.iter().find(|(n, _)| *n == cs(k)).map(|(_, t)| t.clone());
        let (Some(value), Some(_)) = (get("value"), get("pointer")) else { continue };
        let u = region[union[4].unwrap()..union[5].unwrap()].to_vec();
        let eu = esc(&u);
        let uses = re(&format!(r"(?<![\w.>]){eu}\.value\b")).find_all(region);
        if uses.is_empty() || re(&format!(r"(?<![\w.>]){eu}\.pointer\b")).search(part.body(), 0).is_none() {
            continue;
        }
        let local = join(&[&u, &cs("_value")]);
        if re(&format!(r"\b{}\b", esc(&local))).search(&part.clean, 0).is_some() {
            continue;
        }
        let Some(declaration) = with_local(source, &part, &join(&[&value, &cs(" "), &local, &cs(";")])) else { continue };
        let mut edits: Vec<Edit> = vec![declaration];
        for m in &uses {
            edits.push((part.opening + 1 + m[0].unwrap(), part.opening + 1 + m[1].unwrap(), local.clone()));
        }
        out.push(edit(source, &edits));
    }
    out
}

fn address_donor(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    if loops(&part) {
        return vec![];
    }
    let words = words(&part);
    let mut out = vec![];
    let region = slice(&part.clean, part.opening + 1, part.end);
    let addr = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*\(void\s*\*\)\s*(\([^;{{}}]*\))\s*;"));
    for assignment in addr.find_all(region) {
        let t = region[assignment[2].unwrap()..assignment[3].unwrap()].to_vec();
        let e = region[assignment[4].unwrap()..assignment[5].unwrap()].to_vec();
        let et = esc(&t);
        let at = part.opening + 1 + assignment[0].unwrap();
        let Some(declaration) = re_m(&format!(r"^[ \t]*(?:register\s+)?void\s*\*\s*{et}\s*;[ \t]*\n?")).search(region, 0) else { continue };
        if re(&format!(r"(?<![\w.>]){et}\s*=(?!=)")).find_all(part.body()).len() != 1 {
            continue;
        }
        if re(&format!(r"(?&)\s*{et}\b")).search(part.body(), 0).is_some() {
            continue;
        }
        let after = part.opening + 1 + assignment[1].unwrap();
        let uses = re(&format!(r"(?<![\w.>]){et}\b")).find_all(slice(&part.clean, after, part.end));
        if uses.is_empty() {
            continue;
        }
        for (donor, (_, decl_end)) in &words {
            let last = dead_before(&part, donor, *decl_end, at);
            if last.is_none()
                || re(&format!(r"\(\s*(?:const\s+)?[\w\s]+\*\s*\)\s*\(?\s*{}\b", esc(donor))).search(part.body(), 0).is_none()
            {
                continue;
            }
            let pointer = join(&[&cs("((void *) "), donor, &cs(")")]);
            let mut edits: Vec<Edit> = vec![
                (at, after, join(&[donor, &cs(" = (s32) "), &e, &cs(";")])),
                (part.opening + 1 + declaration[0].unwrap(), part.opening + 1 + declaration[1].unwrap(), vec![]),
            ];
            for m in &uses {
                edits.push((after + m[0].unwrap(), after + m[1].unwrap(), pointer.clone()));
            }
            out.push(edit(source, &edits));
            break;
        }
    }
    out
}

fn product_donor(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    if loops(&part) {
        return vec![];
    }
    let words = words(&part);
    let mut out = vec![];
    let region = slice(&part.clean, part.opening + 1, part.end);
    let prod = re(&format!(
        r"(?<![\w.>])({IDENT}(?:\.{IDENT})?)\s*=\s*\(\s*(?:\((?:s32|int)\)\s*)?\(([^;{{}}()]*\*[^;{{}}()]*)\)\s*\)\s*>>\s*(\d{{1,2}})\s*;"
    ));
    for stage in prod.find_all(region) {
        let lhs = region[stage[2].unwrap()..stage[3].unwrap()].to_vec();
        let p = region[stage[4].unwrap()..stage[5].unwrap()].to_vec();
        let k = region[stage[6].unwrap()..stage[7].unwrap()].to_vec();
        let at = part.opening + 1 + stage[0].unwrap();
        let mut ranked: Vec<(bool, i64, Text)> = vec![];
        for (donor, (_, decl_end)) in &words {
            let joined = join(&[&p, &lhs]);
            if *donor == lhs || re(&format!(r"(?<![\w.>]){}\b", esc(donor))).search(&joined, 0).is_some() {
                continue;
            }
            let Some(last) = dead_before(&part, donor, *decl_end, at) else { continue };
            let upto = at - part.opening - 1;
            let held = re(&format!(r"(?<![\w.>]){}\s*>>=", esc(donor))).search(&part.body()[..upto.min(part.body().len())], 0).is_some();
            ranked.push((!held, -(last as i64), donor.clone()));
        }
        ranked.sort();
        for (_, _, donor) in ranked.into_iter().take(2) {
            let statement = join(&[&donor, &cs(" = "), strip(&p), &cs("; "), &lhs, &cs(" = "), &donor, &cs(" >> "), &k, &cs(";")]);
            out.push(edit(source, &[(at, part.opening + 1 + stage[1].unwrap(), statement)]));
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    if view(source, name).is_none() {
        return vec![];
    }
    type Step = fn(&[char], &[char]) -> Vec<Text>;
    let pools: [(&str, Step); 3] = [(SCALAR, scalar_member_local), (ADDRESS, address_donor), (PRODUCT, product_donor)];
    let mut results: Vec<(String, Text)> = vec![];
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    seen.insert(source.to_vec());
    let combos: Vec<Vec<usize>> = vec![vec![0, 1, 2], vec![0, 1], vec![0, 2], vec![1, 2], vec![0], vec![1], vec![2]];
    for chosen in combos {
        let mut partial: Vec<(Text, Vec<&str>)> = vec![(source.to_vec(), vec![])];
        for &c in &chosen {
            let (family, step) = pools[c];
            let mut next = vec![];
            for (text, labels) in &partial {
                for rewritten in step(text, name) {
                    if rewritten != *text {
                        let mut l = labels.clone();
                        l.push(family);
                        next.push((rewritten, l));
                    }
                }
            }
            partial = next;
        }
        for (text, labels) in partial {
            if seen.contains(&text) {
                continue;
            }
            seen.insert(text.clone());
            results.push((if labels.len() > 1 { FAMILY } else { labels[0] }.to_string(), text));
        }
    }
    results.truncate(LIMIT);
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "phase_donor_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
