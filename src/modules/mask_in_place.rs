//! mask_in_place.py: a local's mask written back into the local before the statement that reads it. Complete (`Flow` nesting
//! beyond `local_flow::MAX_DEPTH` is handed back as `ni`).
use super::arm_block_support::{brace_pairs, statements};
use super::integer_repair_support::{edit, view, IDENT};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{finditer, re};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::pyre::MULTILINE;
use crate::scan::py_isspace;
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "mask_in_place";
const LIMIT: usize = 16;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn words(t: &[char]) -> Vec<&[char]> {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect()
}

fn join_words(t: &[char]) -> Text {
    let mut out = vec![];
    for (k, w) in words(t).iter().enumerate() {
        if k > 0 {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

type Site = ((Text, Text), Vec<(usize, usize, Text)>);

/// `_sites(source, name)`: `None` hands back to the Python.
fn sites(source: &[char], name: &[char]) -> Option<Vec<Site>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if part.body().iter().all(|&c| py_isspace(c)) {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let mask = re(&format!(
        r"(?<=[(,])(\s*)(\(\s*((?:unsigned\s+)?{IDENT})\s*\)\s*)?({IDENT})\s*&\s*(~?\s*(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)(?=\s*[),])"
    ));
    let found = finditer(&mask, clean, part.opening, part.end);
    if found.is_empty() {
        return Some(vec![]);
    }
    // _top
    let decl = format!(r"^[ \t]*((?:signed\s+|unsigned\s+|const\s+)?{IDENT})[ \t]*(\**)[ \t]*({IDENT})[ \t]*;");
    let mut top: BTreeMap<Text, (Text, Text)> = BTreeMap::new();
    for (s, e) in statements(clean, part.opening as isize + 1, part.end as isize - 1)? {
        let stripped = super::wave3_m_util::strip(&clean[s..e]);
        let Some(m) = fullmatch(&[&cs(&decl)], MULTILINE, stripped) else { break };
        top.insert(stripped[m[6].unwrap()..m[7].unwrap()].to_vec(), (join_words(&stripped[m[2].unwrap()..m[3].unwrap()]), stripped[m[4].unwrap()..m[5].unwrap()].to_vec()));
    }
    let flow = match analyze_checked(source, name, None, false) {
        Err(_) => return None,
        Ok(f) => f,
    };
    let pairs = brace_pairs(clean, part.opening as isize, part.end as isize)?;
    let (Some(pairs), Some(flow)) = (pairs, flow) else { return Some(vec![]) };
    if pairs.is_empty() {
        return Some(vec![]);
    }
    let mut out: Vec<Site> = vec![];
    for hit in found {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let local = clean[hit[8].unwrap()..hit[9].unwrap()].to_vec();
        let Some((kind, stars)) = top.get(&local) else { continue };
        let mut block: Option<(usize, usize)> = None;
        for &(o, c) in &pairs {
            if o < hs && hs < c && block.map_or(true, |b| o > b.0) {
                block = Some((o, c));
            }
        }
        let block = block?;
        let spans = statements(clean, block.0 as isize + 1, block.1 as isize)?;
        let Some(&(ss, se)) = spans.iter().find(|&&(s, e)| s <= hs && hs < e) else { continue };
        if clean[ss..se].contains(&'{') {
            continue;
        }
        let text = &clean[ss..se];
        if re(&format!(r"\b{}\b", esc(&local))).find_all(text).len() != 1 || re(&format!(r"(?&)\s*{}\b", esc(&local))).search(text, 0).is_some() {
            continue;
        }
        let Some(node) = flow.at(ss) else { continue };
        if node.start != ss {
            continue;
        }
        let mut live_after = false;
        for &n in &node.successors {
            if flow.nodes[n].live.contains(&local) {
                live_after = true;
            }
        }
        if live_after {
            continue;
        }
        let mask_text = {
            let j = join_words(&clean[hit[10].unwrap()..hit[11].unwrap()]);
            let mut o = vec![];
            let mut i = 0;
            while i < j.len() {
                if j[i] == '~' && j.get(i + 1) == Some(&' ') {
                    o.push('~');
                    i += 2;
                } else {
                    o.push(j[i]);
                    i += 1;
                }
            }
            o
        };
        let line = source[..ss].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let cast: Option<Text> = hit[6].map(|a| clean[a..hit[7].unwrap()].to_vec());
        let (setting, operand): (Text, Text);
        if !stars.is_empty() {
            let word = cast.clone().filter(|c| !c.is_empty()).unwrap_or_else(|| cs("u32"));
            let mut s = local.clone();
            s.extend(cs(" = ("));
            s.extend_from_slice(kind);
            s.push(' ');
            s.extend_from_slice(stars);
            s.extend(cs(")(("));
            s.extend_from_slice(&word);
            s.extend(cs(") "));
            s.extend_from_slice(&local);
            s.extend(cs(" & "));
            s.extend_from_slice(&mask_text);
            s.extend(cs(");\n"));
            s.extend_from_slice(&indent);
            setting = s;
            let mut o = cs("(");
            o.extend_from_slice(&word);
            o.extend(cs(") "));
            o.extend_from_slice(&local);
            operand = o;
        } else {
            let mut s = local.clone();
            s.extend(cs(" &= "));
            s.extend_from_slice(&mask_text);
            s.extend(cs(";\n"));
            s.extend_from_slice(&indent);
            setting = s;
            operand = match &cast {
                Some(c) if !c.is_empty() => {
                    let mut o = cs("(");
                    o.extend_from_slice(c);
                    o.extend(cs(") "));
                    o.extend_from_slice(&local);
                    o
                }
                _ => local.clone(),
            };
        }
        let operand_at = hs + (hit[3].unwrap() - hit[2].unwrap());
        out.push(((local, mask_text), vec![(ss, ss, setting), (operand_at, he, operand)]));
    }
    Some(out)
}

/// `variants(source, name)`; `None`: hand back to the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let sites = sites(source, name)?;
    let mut groups: Vec<((Text, Text), Vec<(usize, usize, Text)>)> = vec![];
    for (key, edits) in &sites {
        match groups.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => v.extend(edits.iter().cloned()),
            None => groups.push((key.clone(), edits.clone())),
        }
    }
    let mut candidates: Vec<&Vec<(usize, usize, Text)>> = sites.iter().map(|(_, e)| e).collect();
    candidates.extend(groups.iter().map(|(_, e)| e).filter(|e| e.len() > 2));
    let mut out: Vec<(Text, Text)> = vec![];
    for edits in candidates {
        let result = edit(source, edits);
        let entry = (cs(FAMILY), result.clone());
        if result != source && !out.contains(&entry) {
            out.push(entry);
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mask_in_place.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
