//! record_lifetime_repairs.py: reuse existing, unescaped record fields without guessing types (`variants`, `fields`, `sink_zero`).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::csource::blank;
use super::integer_repair_support::{edit, locals_for, refs, view, View, INTEGER, NUMBER};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{close, close_paren, re, re_m, rstrip, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{find_ch, finditer, fullmatch, strip};
use super::cs;
use std::collections::BTreeSet;

const FAMILIES: [&str; 3] = ["record_value_forwarding", "narrow_definition_lifetime", "sink_zero_initialization"];
const IDENT: &str = r"[A-Za-z_]\w*";

type Out = Vec<(&'static str, Text)>;
/// variable to (member to type spelling): both in insertion order.
type Records = Vec<(Text, Vec<(Text, Text)>)>;

/// `fields(part, header)`.
fn fields(part: &View, header: &[char]) -> Records {
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let mut types: Vec<(Text, Text)> = vec![];
    for hit in re(&format!(r"\btypedef\s+struct(?:\s+{IDENT})?\s*\{{([^{{}}]*)\}}\s*({IDENT})\s*;")).find_all(&context) {
        let n = context[hit[4].unwrap()..hit[5].unwrap()].to_vec();
        let b = context[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        match types.iter_mut().find(|(k, _)| *k == n) {
            None => types.push((n, b)),
            Some(e) => e.1 = vec![],
        }
    }
    let body = part.body();
    let mut declarations: Vec<(Text, Text)> = vec![];
    for m in re(&format!(r"\bstruct\s*\{{([^{{}}]*)\}}\s*({IDENT})\s*;")).find_all(body) {
        declarations.push((body[m[4].unwrap()..m[5].unwrap()].to_vec(), body[m[2].unwrap()..m[3].unwrap()].to_vec()));
    }
    for m in re(&format!(r"\b({IDENT})\s+({IDENT})\s*;")).find_all(body) {
        let t = &body[m[2].unwrap()..m[3].unwrap()];
        if let Some((_, b)) = types.iter().find(|(k, _)| k == t) {
            declarations.push((body[m[4].unwrap()..m[5].unwrap()].to_vec(), b.clone()));
        }
    }
    let mut result: Records = vec![];
    for (variable, b) in &declarations {
        if re(r"\b(?:volatile|union)\b").search(b, 0).is_some() {
            continue;
        }
        if declarations.iter().filter(|(v, _)| v == variable).count() != 1 {
            continue;
        }
        let mut members: Vec<(Text, Text)> = vec![];
        for decl in re(&format!(r"(?:^|;)\s*({INTEGER})\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;")).find_all(b) {
            let ty = collapse(&b[decl[2].unwrap()..decl[3].unwrap()]);
            for member in re(IDENT).find_all(&b[decl[4].unwrap()..decl[5].unwrap()]) {
                let mn = b[decl[4].unwrap() + member[0].unwrap()..decl[4].unwrap() + member[1].unwrap()].to_vec();
                match members.iter_mut().find(|(k, _)| *k == mn) {
                    Some(e) => e.1 = ty.clone(),
                    None => members.push((mn, ty.clone())),
                }
            }
        }
        result.push((variable.clone(), members));
    }
    result
}

/// `straight_nodes(flow, node, limit=12)`: node indexes.
fn straight_nodes(flow: &Flow, node: usize) -> Vec<usize> {
    let mut predecessors: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); flow.nodes.len()];
    for (i, item) in flow.nodes.iter().enumerate() {
        for &nxt in &item.successors {
            predecessors[nxt].insert(i);
        }
    }
    let mut result = vec![node];
    let text_ok = cs(r"\s*[^;{}]+;\s*");
    for _ in 0..12 {
        let current = &flow.nodes[*result.last().unwrap()];
        if current.successors.len() != 1 {
            break;
        }
        let nxt = *current.successors.iter().next().unwrap();
        let item = &flow.nodes[nxt];
        let text = &flow.part.clean[item.start..item.end];
        if result.iter().any(|&r| flow.nodes[r] == *item)
            || predecessors[nxt].len() != 1
            || item.start < current.end
            || fullmatch(&[&text_ok], 0, text).is_none()
            || re(r"\s*(?:return|goto|break|continue|if|while|for|switch)\b").match_at(text, 0).is_some()
        {
            break;
        }
        result.push(nxt);
    }
    result
}

fn dedup_out(v: Out) -> Out {
    dedup(v)
}

/// `sink_zero(source, name, flow)`.
fn sink_zero(source: &[char], flow: &Flow) -> Out {
    let part = &flow.part;
    let clean = &part.clean;
    let mut result: Out = vec![];
    for decl in locals_for(part) {
        let v = decl.name(part).to_vec();
        let ve = st(&v);
        let pattern = re(&format!(r"\b{ve}\s*=\s*0\s*;\s*if\s*\("));
        for hit in pattern.find_all(part.body()) {
            let start = part.opening + 1 + hit[0].unwrap();
            let prefix = rstrip(&clean[part.opening + 1..start]);
            if let Some(l) = prefix.last() {
                if !";{}".contains(*l) {
                    continue;
                }
            }
            let opening = part.opening + hit[1].unwrap();
            let Some(end) = close_paren(clean, opening) else { continue };
            if end == 0 || re(&format!(r"\b{ve}\b")).search(&clean[opening + 1..end - 1], 0).is_some() {
                continue;
            }
            let body = flow.skip(end, part.end);
            if clean.get(body) != Some(&'{') {
                continue;
            }
            let stop = close(clean, body, '{', '}').filter(|&s| s != 0);
            let arm: &[char] = match stop {
                Some(s) => &clean[body + 1..s - 1],
                None => &[],
            };
            let Some(assignment) = fullmatch(&[&cs(&format!(r"\s*{ve}\s*=(?!=)([^;{{}}]+);\s*"))], 0, arm) else { continue };
            if re(&format!(r"\b{ve}\b")).search(&arm[assignment[2].unwrap()..assignment[3].unwrap()], 0).is_some() {
                continue;
            }
            let stop = stop.unwrap();
            let following = flow.skip(stop, part.end);
            if re(r"else\b").match_at(&clean[following..], 0).is_some() {
                continue;
            }
            let zero_end = find_ch(clean, ';', start, clean.len()).map_or(0, |p| p + 1);
            let mut r = cs(" else { ");
            r.extend_from_slice(&v);
            r.extend(cs("=0; }"));
            result.push((FAMILIES[2], edit(source, &[(start, zero_end, vec![]), (stop, stop, r)])));
        }
    }
    result.truncate(4);
    result
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Out, Bail> {
    let part = view(source, name);
    let flow = analyze_checked(source, name, None, false)?;
    let (Some(part), Some(flow)) = (part, flow) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"))
        .find_all(&both)
        .iter()
        .map(|m| both[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    let idents = |t: &[char]| -> Vec<Text> { re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect() };
    let hits_macro = |t: &[char]| idents(t).iter().any(|i| macros.contains(i));
    let records = fields(&part, header);
    let mut result: Out = vec![];
    for decl in locals_for(&part) {
        let variable = decl.name(&part).to_vec();
        let ve = st(&variable);
        let dtype = decl.type_(&part).to_vec();
        for (hs, he) in refs(&part, &decl) {
            let Some(node_index) = flow.nodes.iter().position(|n| n.start <= hs && hs < n.end) else { continue };
            let node = &flow.nodes[node_index];
            let Some(definition) = fullmatch(&[&cs(&format!(r"\s*{ve}\s*=(?!=)([^;{{}}]+);\s*"))], 0, &clean[node.start..node.end]) else { continue };
            let dtext = &clean[node.start + definition[2].unwrap()..node.start + definition[3].unwrap()];
            if re(&format!(r"\b{ve}\b")).search(dtext, 0).is_some() {
                continue;
            }
            let chain = straight_nodes(&flow, node_index);
            let mut cast = re(r"\s*\(\s*(s16|u16|short|unsigned short)\s*\)").match_at(dtext, 0);
            if let Some(c) = &cast {
                let operand = strip(&dtext[c[1].unwrap()..]).to_vec();
                let whole = if operand.first() == Some(&'(') {
                    close_paren(&operand, 0) == Some(operand.len())
                } else {
                    fullmatch(&[&cs(&format!(r"{IDENT}|-?{NUMBER}"))], 0, &operand).is_some()
                };
                if !whole {
                    cast = None;
                }
            }
            if let Some(c) = &cast {
                let ty = st(&dtype);
                if ["s32", "int", "u32", "unsigned int"].contains(&ty.as_str()) {
                    let compatible = ty == "s32" || ty == "int";
                    let end = chain[1..]
                        .iter()
                        .find(|&&n| flow.nodes[n].defines.contains(&variable))
                        .map(|&n| flow.nodes[n].start)
                        .unwrap_or(flow.nodes[*chain.last().unwrap()].end);
                    let segment = &clean[node.start..end];
                    let boundary = flow.at(end);
                    let dead = match boundary {
                        Some(b) => !b.live.contains(&variable),
                        None => flow.nodes[*chain.last().unwrap()].successors.iter().all(|&i| !flow.nodes[i].live.contains(&variable)),
                    };
                    let uses: Vec<(usize, usize)> = refs(&part, &decl).into_iter().filter(|&(s, _)| node.start <= s && s < end).collect();
                    let mut fresh = cs("__repair_narrow_");
                    fresh.extend_from_slice(&variable);
                    let fresh_in_source = source.windows(fresh.len()).any(|w| w == fresh.as_slice());
                    if compatible
                        && dead
                        && uses.len() > 1
                        && !fresh_in_source
                        && !hits_macro(segment)
                        && re(r"\b(?:sizeof|typeof|__typeof__)\b").search(segment, 0).is_none()
                        && re(&format!(r"\b{ve}\s*=(?!=)")).find_all(segment).len() == 1
                        && re(&format!(r"\+\+|--|\b{ve}\s*(?:[+*/%&|^<>-]=)")).search(segment, 0).is_none()
                    {
                        let mut d = cs("\n");
                        d.extend_from_slice(&dtext[c[2].unwrap()..c[3].unwrap()]);
                        d.push(' ');
                        d.extend_from_slice(&fresh);
                        d.push(';');
                        let mut edits: Vec<Edit> = vec![(decl.end, decl.end, d)];
                        edits.extend(uses.iter().map(|&(s, e)| (s, e, fresh.clone())));
                        result.push((FAMILIES[1], edit(source, &edits)));
                    }
                }
            }
            let mut window: Vec<usize> = vec![];
            for &ci in &chain {
                let item = &flow.nodes[ci];
                let text = &clean[item.start..item.end];
                if re(&format!(r"\b{IDENT}\s*\(|\+\+|--")).search(text, 0).is_some() || hits_macro(text) {
                    break;
                }
                if ci != node_index && item.defines.contains(&variable) {
                    break;
                }
                window.push(ci);
            }
            if window.len() < 2 {
                continue;
            }
            let last = &flow.nodes[*window.last().unwrap()];
            for &wi in &window[1..] {
                let copy = &flow.nodes[wi];
                let store_p = cs(&format!(r"\s*({IDENT})\s*\.\s*({IDENT})\s*=\s*{ve}\s*;\s*"));
                let ctext = &clean[copy.start..copy.end];
                let Some(store) = fullmatch(&[&store_p], 0, ctext) else { continue };
                let s1 = &ctext[store[2].unwrap()..store[3].unwrap()];
                let s2 = &ctext[store[4].unwrap()..store[5].unwrap()];
                let field_type = records.iter().find(|(v, _)| v == s1).and_then(|(_, m)| m.iter().find(|(k, _)| k == s2)).map(|(_, t)| t);
                if field_type != Some(&dtype) {
                    continue;
                }
                let prefix = &clean[part.opening + 1..last.end];
                let uses = word_re(s1).find_all(prefix);
                let plain = uses.iter().filter(|u| re(r"\s*\.").match_at(&prefix[u[1].unwrap()..], 0).is_none()).count();
                if plain != 1 {
                    continue;
                }
                let mut member = s1.to_vec();
                member.push('.');
                member.extend_from_slice(s2);
                let region = &clean[node.start..last.end];
                let member_refs = re(&format!(r"\b{}\s*\.\s*{}\b", st(s1), st(s2))).find_all(region);
                if member_refs.len() != 1 {
                    continue;
                }
                if last.successors.iter().any(|&i| flow.nodes[i].live.contains(&variable)) {
                    continue;
                }
                let mut replacements: Vec<Edit> = vec![(hs, he, member.clone()), (copy.start, copy.end, vec![])];
                let all_refs = refs(&part, &decl);
                replacements.extend(all_refs.iter().filter(|&&(s, _)| copy.end <= s && s < last.end).map(|&(s, e)| (s, e, member.clone())));
                replacements.extend(all_refs.iter().filter(|&&(s, _)| he <= s && s < copy.start).map(|&(s, e)| (s, e, member.clone())));
                result.push((FAMILIES[0], edit(source, &replacements)));
                if result.len() >= 8 {
                    return Ok(dedup_out(result));
                }
            }
        }
    }
    result.extend(sink_zero(source, &flow));
    let mut out = dedup_out(result);
    out.truncate(12);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "record_lifetime_repairs.variants" => {
            if a.get(2) == Some(&"none") {
                return Some("ni".to_string());
            }
            let header = a.get(2).map(|h| text(h)).unwrap_or_default();
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Ok(r) => encode(&r),
                Err(_) => "ni".to_string(),
            })
        }
        _ => Some("ni".to_string()),
    }
}
