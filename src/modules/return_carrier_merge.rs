//! return_carrier_merge.py: m2c's returned carrier and the values copied into it, written as one variable (`variants`).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::integer_repair_support::{edit, locals_for, view, Decl, View};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{close, re, rstrip, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{find_ch, rfind_ch, strip};
use super::cs;
use std::collections::BTreeSet;

const FAMILY: &str = "return_carrier_merge";
const LIMIT: usize = 3;
const IDENT: &str = r"[A-Za-z_]\w*";

/// `_mentions(clean, start, end, name)`: spans of `\bname\b` in `clean[:end]` at or after `start`, but not after `.` or `->`.
fn mentions(clean: &[char], start: usize, end: usize, name: &[char]) -> Vec<(usize, usize)> {
    let member = re(r"(?:\.|->)\s*$");
    re(&format!(r"\b{}\b", st(name)))
        .find_all(&clean[..end.min(clean.len())])
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(s, _)| s >= start && member.search(&clean[start.max(s.saturating_sub(4))..s], 0).is_none())
        .collect()
}

/// `_guarded_comma(clean, at, carrier)`.
fn guarded_comma(clean: &[char], at: usize, carrier: &[char]) -> bool {
    let heads = re(r"\bif\s*\(").find_all(&clean[..at]);
    for head in heads.iter().rev() {
        let Some(stop) = close(clean, head[1].unwrap() - 1, '(', ')') else { continue };
        if stop <= at {
            continue;
        }
        let Some(brace) = re(r"\s*\{").match_at(clean, stop) else { return false };
        let open = brace[1].unwrap() - 1;
        let end = match close(clean, open, '{', '}') {
            Some(e) if e > 0 => e,
            _ => return false,
        };
        return re(&format!(r"\b{}\s*=\s*{IDENT}\s*;\s*\}}$", st(carrier))).search(&clean[open..end], 0).is_some();
    }
    false
}

struct Copies {
    items: Vec<(usize, Text)>,
    carrier: Text,
}

/// `_interferes(flow, clean, group, copies)`.
fn interferes(flow: &mut Flow, clean: &[char], group: &BTreeSet<Text>, copies: &Copies) -> bool {
    for (start, _) in &copies.items {
        for k in 0..flow.nodes.len() {
            let (ns, ne) = (flow.nodes[k].start, flow.nodes[k].end);
            if ns <= *start && *start < ne {
                flow.nodes[k].defines.insert(copies.carrier.clone());
                if mentions(clean, ns, ne, &copies.carrier).len() == 1 {
                    flow.nodes[k].uses.remove(&copies.carrier);
                }
            }
        }
    }
    for node in flow.nodes.iter_mut() {
        node.live = BTreeSet::new();
    }
    let mut changed = true;
    while changed {
        changed = false;
        for k in (0..flow.nodes.len()).rev() {
            let mut outgoing: BTreeSet<Text> = BTreeSet::new();
            for &n in &flow.nodes[k].successors {
                outgoing.extend(flow.nodes[n].live.iter().cloned());
            }
            let node = &flow.nodes[k];
            let mut live = node.uses.clone();
            live.extend(outgoing.difference(&node.defines).cloned());
            if live != node.live {
                flow.nodes[k].live = live;
                changed = true;
            }
        }
    }
    let declared: Vec<usize> = flow.locals.iter().map(|d| d.start).collect();
    for node in &flow.nodes {
        if declared.iter().any(|&at| node.start <= at && at < node.end) {
            continue;
        }
        let mut outgoing: BTreeSet<Text> = BTreeSet::new();
        for &n in &node.successors {
            outgoing.extend(flow.nodes[n].live.iter().cloned());
        }
        for name in node.defines.intersection(group) {
            let same: BTreeSet<&Text> = copies
                .items
                .iter()
                .filter(|(start, _)| *name == copies.carrier && node.start <= *start && *start < node.end)
                .map(|(_, s)| s)
                .collect();
            if outgoing.intersection(group).any(|x| !same.contains(x) && x != name) {
                return true;
            }
        }
    }
    false
}

/// `re.sub(pattern, repl, text)` where `repl(match)` builds the replacement.
fn sub_with(pattern: &str, text: &[char], repl: impl Fn(&[char], &[Option<usize>]) -> Text) -> Text {
    let mut out: Text = vec![];
    let mut last = 0;
    for m in re(pattern).find_all(text) {
        out.extend_from_slice(&text[last..m[0].unwrap()]);
        out.extend(repl(text, &m));
        last = m[1].unwrap();
    }
    out.extend_from_slice(&text[last..]);
    out
}

fn function_name(part: &View) -> Text {
    let heads = re(&format!(r"({IDENT})\s*\([^{{}};]*\)\s*$")).find_all(&part.clean[..part.opening]);
    // `re.findall(..., clean[:opening])` over the whole text: every non-overlapping match, the last one wins
    match heads.last() {
        Some(h) => part.clean[h[2].unwrap()..h[3].unwrap()].to_vec(),
        None => vec![],
    }
}

/// `_merge(source, part, group, survivor, declared)`.
fn merge(source: &[char], part: &View, group: &BTreeSet<Text>, survivor: &[char], declared: &[(Text, Decl)]) -> Option<Text> {
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end);
    let mut edits: Vec<Edit> = vec![];
    for member in group.iter().filter(|m| m.as_slice() != survivor) {
        let declaration = &declared.iter().find(|(k, _)| k == member).unwrap().1;
        let line = rfind_ch(source, '\n', 0, declaration.start).map_or(0, |p| p + 1);
        let stop = find_ch(source, '\n', declaration.end, source.len());
        let tail_end = stop.unwrap_or(source.len().saturating_sub(1)).max(declaration.end.min(source.len()));
        let tail = if stop.is_some() { &source[declaration.end..tail_end] } else { &source[declaration.end.min(source.len().saturating_sub(1))..source.len().saturating_sub(1)] };
        let alone = strip(&source[line..declaration.start]).is_empty() && strip(tail).is_empty();
        let span = if alone { (line, stop.map_or(0, |p| p + 1)) } else { (declaration.start, declaration.end) };
        edits.push((span.0, span.1, vec![]));
        for (s, e) in mentions(clean, start, end, member) {
            if !(span.0 <= s && s < span.1) {
                edits.push((s, e, survivor.to_vec()));
            }
        }
    }
    let text = edit(source, &edits);
    view(&text, &function_name(part))?;
    let sv = st(survivor);
    let text = sub_with(&format!(r"\(\s*{sv}\s*=\s*{sv}\s*,\s*(\([^()]*\))\s*\)"), &text, |t, m| t[m[2].unwrap()..m[3].unwrap()].to_vec());
    let text = sub_with(&format!(r"(:[ \t]*\n)([ \t]*){sv}\s*=\s*{sv}\s*;"), &text, |t, m| {
        let mut r = t[m[2].unwrap()..m[3].unwrap()].to_vec();
        r.extend_from_slice(&t[m[4].unwrap()..m[5].unwrap()]);
        r.push(';');
        r
    });
    Some(sub_with(&format!(r"\n[ \t]*{sv}\s*=\s*{sv}\s*;(?=[ \t]*\n)"), &text, |_, _| vec![]))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end);
    let Some(returned) = re(&format!(r"\breturn\s+({IDENT})\s*;\s*\}}\s*$")).search(&clean[..end], 0) else { return Ok(vec![]) };
    let carrier = clean[returned[2].unwrap()..returned[3].unwrap()].to_vec();
    let declared: Vec<(Text, Decl)> = locals_for(&part).into_iter().map(|d| (d.name(&part).to_vec(), d)).collect();
    let get = |n: &[char]| declared.iter().rev().find(|(k, _)| k == n).map(|(_, d)| d);
    let Some(cdecl) = get(&carrier) else { return Ok(vec![]) };
    let mut copies = Copies { items: vec![], carrier: carrier.clone() };
    let copy_re = re(&format!(r"{}\s*=(?!=)\s*({IDENT})\s*([;,])", st(&carrier)));
    for (hs, _) in mentions(clean, start, end, &carrier) {
        if hs == cdecl.name_span.0 || rstrip(&clean[..hs]).ends_with(&cs("return")) {
            continue;
        }
        let Some(copy) = copy_re.match_at(clean, hs) else { return Ok(vec![]) };
        let target = clean[copy[2].unwrap()..copy[3].unwrap()].to_vec();
        if get(&target).is_none() || target == carrier {
            return Ok(vec![]);
        }
        let before = rstrip(&clean[..hs]);
        let sep = clean[copy[4].unwrap()];
        if sep == ',' && !(before.last() == Some(&'(') && guarded_comma(clean, hs, &carrier)) {
            return Ok(vec![]);
        }
        if sep == ';' && !matches!(before.last(), Some(';' | '{' | '}' | ':')) {
            return Ok(vec![]);
        }
        copies.items.push((hs, target));
    }
    if copies.items.is_empty() {
        return Ok(vec![]);
    }
    let sources = dedup(copies.items.iter().map(|(_, v)| v.clone()).collect());
    let mut group: BTreeSet<Text> = sources.iter().cloned().collect();
    group.insert(carrier.clone());
    let types: BTreeSet<Text> = group.iter().map(|m| collapse(get(m).unwrap().type_(&part))).collect();
    if types.len() != 1 {
        return Ok(vec![]);
    }
    let body = &clean[start..end];
    for member in &group {
        let m = st(member);
        if re(&format!(r"(?:\+\+|--)\s*{m}\b|\b{m}\s*(?:\+\+|--|(?:<<|>>|[-+*/%&|^])=)")).search(body, 0).is_some() {
            return Ok(vec![]);
        }
    }
    let Some(mut flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    if !group.is_subset(&flow.names) || interferes(&mut flow, clean, &group, &copies) {
        return Ok(vec![]);
    }
    let mut result: Vec<(&'static str, Text)> = vec![];
    let mut order = sources.clone();
    order.push(carrier.clone());
    for survivor in order.iter().take(LIMIT) {
        if let Some(text) = merge(source, &part, &group, survivor, &declared) {
            if !text.is_empty() && !result.iter().any(|(_, t)| *t == text) {
                result.push((FAMILY, text));
            }
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "return_carrier_merge.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        _ => Some("ni".to_string()),
    }
}
