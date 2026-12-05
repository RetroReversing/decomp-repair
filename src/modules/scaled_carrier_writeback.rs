//! scaled_carrier_writeback.py: a scaled index written back into the variable it came from before the narrowed value is
//! read (`variants`). Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::arm_block_support::{brace_pairs, statements};
use super::csource::rfind_char;
use super::integer_repair_support::{address_taken, edit, view, View, IDENT, NUMBER};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{re, re_m, slice, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip, finditer};
use super::cs;
use std::collections::BTreeSet;

const LIMIT: usize = 8;
const FAMILY: &str = "scaled_carrier_writeback";
const WIDE: &str = r"(?:[su]32|int|long|(?:un)?signed(?:\s+(?:int|long))?)";

fn site() -> crate::pyre::Regex {
    re(&format!(
        r"(?<=[(=])(\s*)\(\s*(?:\(\s*({IDENT})(?:\s*&\s*({NUMBER}))?\s*\)|({IDENT}))\s*(\*|<<)\s*({NUMBER})\s*\)\s*&\s*({NUMBER})(?=\s*[);])"
    ))
}

/// `_kind(clean, part, name)`: the 32-bit type `name` is declared with, as a parameter or a local, else `None`.
fn kind(clean: &[char], part: &View, name: &[char]) -> Option<(Text, bool)> {
    let a = rfind_char(clean, '}', part.opening);
    let b = rfind_char(clean, ';', part.opening);
    let from = (a.max(b) + 1) as usize;
    let head = &clean[from..part.opening];
    let n = esc(name);
    let mut found: Vec<Text> = vec![];
    for m in re(&format!(r"(?:[(,]\s*)({WIDE})\s+{n}\s*(?=[,)])")).find_all(head) {
        found.push(head[m[2].unwrap()..m[3].unwrap()].to_vec());
    }
    let region = slice(clean, part.opening, part.end);
    for m in re_m(&format!(r"^[ \t]*({WIDE})\s+{n}\s*;")).find_all(region) {
        found.push(region[m[2].unwrap()..m[3].unwrap()].to_vec());
    }
    if found.len() != 1 {
        return None;
    }
    let parameter = re(&format!(r"[(,]\s*{WIDE}\s+{n}\s*[,)]")).search(head, 0).is_some();
    Some((collapse(&found[0]), parameter))
}

/// `_dead_after(part, flow, statement, local, parameter)`.
fn dead_after(part: &View, flow: &Flow, statement: (usize, usize), local: &[char], parameter: bool) -> bool {
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    if address_taken(region, local) {
        return false;
    }
    if parameter || !flow.names.contains(local) {
        if re(r"\b(?:for|while|do|goto)\b").search(region, 0).is_some() {
            return false;
        }
        return word_re(local).search(slice(clean, statement.1, part.end), 0).is_none();
    }
    let Some(node) = flow.at(statement.0) else { return false };
    if node.start != statement.0 {
        return false;
    }
    let mut after: BTreeSet<&Text> = BTreeSet::new();
    for &n in &node.successors {
        after.extend(flow.nodes[n].live.iter());
    }
    !after.iter().any(|x| x.as_slice() == local)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let site = site();
    let hits = finditer(&site, clean, part.opening, part.end);
    if hits.is_empty() {
        return Ok(vec![]);
    }
    let flow = analyze_checked(source, name, None, false)?;
    let pairs = brace_pairs(clean, part.opening as isize, part.end as isize).ok_or(Bail)?;
    let (Some(flow), Some(pairs)) = (flow, pairs) else { return Ok(vec![]) };
    if pairs.is_empty() {
        return Ok(vec![]);
    }
    let number_stmt = |local: &[char]| cs(&format!(r"{}\s*&=\s*({NUMBER})\s*;", esc(local)));
    let mut out: Vec<(&'static str, Text)> = vec![];
    for hit in &hits {
        let g = |k: usize| hit[2 * k].map(|a| clean[a..hit[2 * k + 1].unwrap()].to_vec());
        let local = g(2).or_else(|| g(4)).unwrap();
        let Some((kind, parameter)) = kind(clean, &part, &local) else { continue };
        let hs = hit[0].unwrap();
        let block = pairs.iter().filter(|&&(o, c)| o < hs && hs < c).max().copied().ok_or(Bail)?;
        let spans = statements(clean, block.0 as isize + 1, block.1 as isize).ok_or(Bail)?;
        let Some(at) = spans.iter().position(|&(s, e)| s <= hs && hs < e) else { continue };
        let statement = spans[at];
        let text = &clean[statement.0..statement.1];
        if text.contains(&'{') || word_re(&local).find_all(text).len() != 1 {
            continue;
        }
        if !dead_after(&part, &flow, statement, &local, parameter) {
            continue;
        }
        let line = rfind_char(source, '\n', statement.0) + 1;
        let indent: Text = source[line as usize..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let mut mask = g(3);
        let mut earlier: Option<(usize, usize)> = None;
        if mask.is_none() && at > 0 {
            let previous = spans[at - 1];
            let t = strip(&clean[previous.0..previous.1]);
            if let Some(m) = fullmatch(&[&number_stmt(&local)], 0, t) {
                mask = Some(t[m[2].unwrap()..m[3].unwrap()].to_vec());
                earlier = Some(previous);
            }
        }
        let mut carrier = local.clone();
        carrier.extend(cs("_unscaled"));
        if word_re(&carrier).search(clean, 0).is_some() {
            continue;
        }
        let (op, k, m) = (g(5).unwrap(), g(6).unwrap(), g(7).unwrap());
        let space = g(1).map_or(0, |s| s.len());
        let mut value: Text = local.clone();
        value.extend(cs(" & "));
        value.extend_from_slice(&m);
        let value: Edit = (hs + space, hit[1].unwrap(), value);
        let mut declare: Text = cs("\n");
        declare.extend_from_slice(&indent);
        declare.extend_from_slice(&kind);
        declare.push(' ');
        declare.extend_from_slice(&carrier);
        declare.push(';');
        let declare: Edit = (part.opening + 1, part.opening + 1, declare);
        let mut first: Text = local.clone();
        if let Some(mk) = &mask {
            first.extend(cs(" & "));
            first.extend_from_slice(mk);
        }
        let mut split: Text = carrier.clone();
        split.extend(cs(" = "));
        split.extend(first);
        split.extend(cs(";\n"));
        split.extend_from_slice(&indent);
        split.extend_from_slice(&local);
        split.extend(cs(" = "));
        split.extend_from_slice(&carrier);
        split.push(' ');
        split.extend_from_slice(&op);
        split.push(' ');
        split.extend_from_slice(&k);
        split.extend(cs(";\n"));
        split.extend_from_slice(&indent);
        let edits: Vec<Edit> = if let Some(e) = earlier {
            let seg = &clean[e.0..e.1];
            let lead = seg.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
            vec![declare, (e.0 + lead, statement.0, split), value.clone()]
        } else {
            vec![declare, (statement.0, statement.0, split), value.clone()]
        };
        let mut children = vec![edits];
        if mask.is_none() {
            let mut alone: Text = local.clone();
            alone.extend(cs(" = "));
            alone.extend_from_slice(&local);
            alone.push(' ');
            alone.extend_from_slice(&op);
            alone.push(' ');
            alone.extend_from_slice(&k);
            alone.extend(cs(";\n"));
            alone.extend_from_slice(&indent);
            children.push(vec![(statement.0, statement.0, alone), value]);
        }
        for child in children {
            let result = edit(source, &child);
            if result != source && !out.iter().any(|(_, t)| *t == result) {
                out.push((FAMILY, result));
            }
        }
    }
    out.truncate(LIMIT);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "scaled_carrier_writeback.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        _ => Some("ni".to_string()),
    }
}
