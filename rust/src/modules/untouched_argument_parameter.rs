//! untouched_argument_parameter.py: a middle argument the target never sets: the caller's own incoming register, passed on.
//! Public: [`variants`]`(source, name, asm, header, callees)` (`header` and `callees` default to the empty text). Complete for
//! every argument except those where the Python raises in `target_call_arity_repairs.calls` (`ni`).
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, split_args, view, IDENT};
use super::passthrough_argument_repairs::incoming_calls;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice};
use super::target_call_arity_repairs::calls;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "untouched_argument_parameter";
const ARGREG: [&str; 4] = ["a0", "a1", "a2", "a3"];

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn join(parts: &[Text]) -> Text {
    parts.join(&[',', ' '][..])
}

/// `_params(text)`.
pub fn params(text: &[char]) -> Vec<Text> {
    let text = strip(text);
    if text.is_empty() || text == cs("void").as_slice() {
        return vec![];
    }
    split_args(text).into_iter().map(|(a, b)| strip(&text[a..b]).to_vec()).collect()
}

/// `_param_name(param)`.
pub fn param_name(param: &[char]) -> Option<Text> {
    let hit = re(&format!(r"({IDENT})\s*$")).search(param, 0)?;
    let name = group(param, &hit, 1).to_vec();
    if re(r"(?:void|[su](?:8|16|32)|int|char|short|long|float|double|f32|f64)\Z").match_at(&name, 0).is_some() {
        None
    } else {
        Some(name)
    }
}

/// `_type_only(param)`.
fn type_only(param: &[char]) -> Text {
    let cut = match param_name(param) {
        Some(name) => {
            let at = (0..param.len()).rev().find(|&i| param[i..].starts_with(&name)).unwrap_or(0);
            &param[..at]
        }
        None => param,
    };
    super::measured_kmc_message_thread::collapse(cut)
}

/// `_definition(callees, callee)`.
pub fn definition(callees: &[char], callee: &[char]) -> Option<Vec<Text>> {
    let clean = blank(callees);
    let hits = finditer(&re(&format!(r"(?<![\w.>]){}\s*\(([^(){{}};]*)\)\s*{{", e(callee))), &clean, 0, clean.len());
    if hits.len() == 1 {
        Some(params(group(&clean, &hits[0], 1)))
    } else {
        None
    }
}

/// `_header_counts(header, name)`.
pub fn header_counts(header: &[char], name: &[char]) -> BTreeSet<i64> {
    let clean = blank(header);
    let mut counts = BTreeSet::new();
    let pat = re_m(&format!(r"^[^\n;{{}}#]*\b{}\s*\(([^()]*)\)\s*;", e(name)));
    for hit in finditer(&pat, &clean, 0, clean.len()) {
        let g = group(&clean, &hit, 1);
        if super::pattern_repairs::contains(g, "...") {
            counts.insert(-1);
        } else if !strip(g).is_empty() {
            counts.insert(params(g).len() as i64);
        }
    }
    counts
}

/// `variants(source, name, asm, header='', callees='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char], callees: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let before = rstrip(slice(&part.clean, 0, part.opening)).to_vec();
    let head_re = re(&format!(r"\b{}\s*\((?P<params>[^()]*)\)\s*$", e(name)));
    let Some(head) = head_re.search(&before, 0) else { return Some(vec![]) };
    let (hp0, hp1) = (head[2 * head_re.names["params"]].unwrap(), head[2 * head_re.names["params"] + 1].unwrap());
    let head_text = slice(&before, hp0, hp1);
    if super::pattern_repairs::contains(head_text, "...") {
        return Some(vec![]);
    }
    let ps = params(head_text);
    let mut names = vec![];
    for p in &ps {
        match param_name(p) {
            Some(n) => names.push(n),
            None => return Some(vec![]),
        }
    }
    let incoming = incoming_calls(asm);
    let written = calls(asm, false, false)?;
    let mut result = vec![];
    for (callee, slots) in &incoming {
        let regs = written.iter().rev().find(|(c, _)| c == callee).map(|(_, w)| w);
        let Some(regs) = regs.filter(|r| !r.is_empty()) else { continue };
        if callee.as_slice() == name {
            continue;
        }
        let mut indices = vec![];
        for (r, _) in regs.iter() {
            indices.push(ARGREG.iter().position(|a| cs(a) == *r)?);
        }
        let count = indices.iter().max().unwrap() + 1;
        let untouched: Vec<usize> = (0..count).filter(|k| !indices.contains(k)).collect();
        if untouched.is_empty() || !untouched.iter().all(|k| slots.contains(k)) {
            continue;
        }
        if untouched.iter().any(|&k| k < names.len()) {
            continue;
        }
        let region = slice(&part.clean, part.opening, part.end);
        let sites = finditer(&re(&format!(r"(?<![\w.>]){}\s*\(", e(callee))), region, 0, region.len());
        if sites.len() != 1 {
            continue;
        }
        let paren = part.opening + sites[0][1].unwrap() - 1;
        let inner = slice(&part.clean, paren + 1, part.end);
        let (mut depth, mut stop) = (0i64, None);
        for (i, &ch) in inner.iter().enumerate() {
            depth += "([{".contains(ch) as i64 - ")]}".contains(ch) as i64;
            if depth < 0 {
                stop = Some(paren + 1 + i);
                break;
            }
        }
        let Some(stop) = stop else { continue };
        let inner = slice(&part.clean, paren + 1, stop);
        let spans = if strip(inner).is_empty() { vec![] } else { split_args(inner) };
        if spans.len() != count - untouched.len() {
            continue;
        }
        let matched = definition(callees, callee);
        if matched.as_ref().is_some_and(|m| m.len() != count) {
            continue;
        }
        let mut hc = header_counts(header, callee);
        hc.remove(&(count as i64));
        if !hc.is_empty() {
            continue;
        }
        let own = header_counts(header, name);
        if !own.is_empty() && own != BTreeSet::from([(untouched.iter().max().unwrap() + 1) as i64]) {
            continue;
        }
        let mut given = spans.iter().map(|&(x, y)| strip(slice(source, paren + 1 + x, paren + 1 + y)).to_vec());
        let mut pieces: Vec<Text> = vec![];
        for k in 0..count {
            pieces.push(if untouched.contains(&k) { cs(&format!("arg{k}")) } else { given.next()? });
        }
        let mut edits = vec![(paren + 1, stop, join(&pieces))];
        let mut all = ps.clone();
        for k in names.len()..untouched.iter().max().unwrap() + 1 {
            all.push(cs(&format!("s32 arg{k}")));
        }
        edits.push((hp0, hp1, join(&all)));
        let head_start = head[0].unwrap();
        let decl_re = re_m(&format!(r"^[^\n;{{}}#]*\b{}\s*\(([^()]*)\)\s*;", e(callee)));
        let search_region = slice(&part.clean, 0, head_start);
        let declaration = decl_re.search(search_region, 0);
        if let Some(d) = &declaration {
            let g = group(search_region, d, 1);
            if super::pattern_repairs::contains(g, "...") {
                continue;
            }
            if !strip(g).is_empty() && strip(g) != cs("void").as_slice() {
                let types = params(g);
                if types.len() != spans.len() {
                    continue;
                }
                let new: Vec<Text> = match &matched {
                    Some(m) => m.iter().map(|p| type_only(p)).collect(),
                    None => {
                        let mut new = types.clone();
                        for &k in &untouched {
                            new.insert(k.min(new.len()), cs("s32"));
                        }
                        new
                    }
                };
                edits.push((d[2].unwrap(), d[3].unwrap(), join(&new)));
            }
        }
        let text = edit(source, &edits);
        if text != source {
            result.push((FAMILY.to_string(), text));
        }
    }
    let _ = st;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "untouched_argument_parameter.variants" => {
            let header = a.get(3).map_or(vec![], |c| text(c));
            let callees = a.get(4).map_or(vec![], |c| text(c));
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &header, &callees);
            Some(r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
