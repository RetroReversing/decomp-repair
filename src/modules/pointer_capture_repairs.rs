//! pointer_capture_repairs.py: reuse a dead typed pointer for a later byte-pointer capture, without moving evaluations.
//! Public Python-named functions: `byte_type`, `table_type`, `indirect_call`, `transparent`, `variants`. `None` ("ni")
//! where Python raises (an `assert`, a literal past 127 bits, nesting past `local_flow`'s depth).
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, locals_for, refs, Decl, View, IDENT, INTEGER};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::pointer_pair_repairs::{context, pure, qualified_types, Macros};
use super::switch_case_order_repairs::int0;
use super::wave24a_util::{esc, fullmatch};
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "pointer_capture_reuse";
const LIMIT: usize = 12;

fn cs(s: &str) -> Text {
    s.chars().collect()
}
fn s(t: &[char]) -> String {
    t.iter().collect()
}
fn despace(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}
fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}
fn mget<'a>(macros: &'a Macros, k: &[char]) -> Option<&'a (Text, Option<Text>, Text)> {
    macros.iter().find(|e| e.0 == k)
}

/// `byte_type(typ, combined)`.
pub fn byte_type(typ: &[char], combined: &[char]) -> bool {
    let typ = despace(typ);
    let t = s(&typ);
    if ["char*", "unsignedchar*", "signedchar*"].contains(&t.as_str()) {
        return true;
    }
    (t == "u8*" || t == "s8*") && re(&format!(r"\btypedef\s+(?:unsigned|signed)\s+char\s+{}\s*;", esc(&typ[..typ.len() - 1]))).search(combined, 0).is_some()
}

/// `table_type(expression, combined, local_names)`; `Err`: Python raises or a literal is huge.
pub fn table_type(expression: &[char], combined: &[char], local_names: &BTreeSet<Text>) -> R<Option<Text>> {
    let Some(hit) = fullmatch(&format!(r"\s*({IDENT})\s*\[\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*\]\s*"), expression) else { return Ok(None) };
    let h1 = group(expression, &hit, 1);
    if local_names.contains(h1) {
        return Ok(None);
    }
    let decls = finditer(&re(&format!(r"\b(?:extern\s+)?((?:struct\s+)?{IDENT})\s*\*\s*{}\s*\[\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*\]\s*;", esc(h1))), combined, 0, combined.len());
    if decls.len() != 1 {
        return Ok(None);
    }
    let decl = &decls[0];
    let at = decl[0].unwrap();
    let from = combined[..at].iter().rposition(|c| ";{}".contains(*c)).map_or(0, |i| i + 1);
    let prefix = &combined[from..at];
    let (Some(index), Some(bound)) = (int0(group(expression, &hit, 2))?, int0(group(combined, decl, 2))?) else { return Ok(None) };
    if !strip(prefix).is_empty() || index >= bound {
        return Ok(None);
    }
    let mut t = group(combined, decl, 1).to_vec();
    t.push('*');
    Ok(Some(despace(&t)))
}

/// `indirect_call(expression)`.
pub fn indirect_call(expression: &[char]) -> bool {
    if re(r"\]\s*\(").search(expression, 0).is_some() {
        return true;
    }
    for hit in finditer(&re(r"\)\s*\("), expression, 0, expression.len()) {
        let mut depth: i64 = 1;
        let mut opening = hit[0].unwrap() as isize - 1;
        while opening >= 0 && depth != 0 {
            let c = expression[opening as usize];
            depth += (c == ')') as i64 - (c == '(') as i64;
            opening -= 1;
        }
        let from = ((opening + 2).max(0) as usize).min(expression.len());
        let to = hit[0].unwrap();
        let content: &[char] = if from <= to { &expression[from..to] } else { &[] };
        if depth != 0 || fullmatch(&format!(r"\s*(?:struct\s+)?{IDENT}\s*\*+\s*"), content).is_none() {
            return true;
        }
    }
    false
}

/// `transparent(expression, macros)`.
pub fn transparent(expression: &[char], macros: &Macros) -> bool {
    if indirect_call(expression) {
        return false;
    }
    let mut pending: Vec<Text> = idents(expression).into_iter().filter(|k| mget(macros, k).is_some()).collect();
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    while let Some(key) = pending.pop() {
        if seen.contains(&key) {
            return false;
        }
        seen.insert(key.clone());
        let (_, params, body) = mget(macros, &key).unwrap();
        if indirect_call(body) {
            return false;
        }
        if let Some(params) = params {
            for p in params.split(|&c| c == ',').map(|p| strip(p)) {
                if fullmatch(IDENT, p).is_none() || finditer(&re(&format!(r"\b{p}\b", p = esc(p))), body, 0, body.len()).len() != 1 {
                    return false;
                }
            }
        }
        pending.extend(idents(body).into_iter().filter(|k| mget(macros, k).is_some()));
    }
    pure(expression, macros, 0)
}

type Change = (usize, usize, Text);

fn variants_r(source: &[char], name: &[char], header: &[char]) -> R<Vec<(Text, Text)>> {
    let Some((part, pointers, macros)) = context(source, name, header, false) else { return Ok(vec![]) };
    if pointers.is_empty() {
        return Ok(vec![]);
    }
    let mut combined = blank(header);
    combined.push('\n');
    combined.extend_from_slice(&part.clean);
    if re_m(r"^\s*#\s*(?:if|elif|else|endif|include|undef)\b").search(&combined, 0).is_some() || re(r"\b(?:typeof|__typeof__|__auto_type)\b").search(&combined, 0).is_some() {
        return Ok(vec![]);
    }
    let swapped = super::csource::sub(&re(r"\b(?:const|_Atomic|__atomic)\b"), &combined, &cs("volatile"));
    let unsafe_ = qualified_types(&swapped);
    let pointers: Vec<Decl> = pointers
        .into_iter()
        .filter(|d| mget(&macros, d.name(&part)).is_none() && !idents(d.type_(&part)).iter().any(|w| unsafe_.contains(w) || mget(&macros, w).is_some()))
        .collect();
    let scalars = locals_for(&part);
    let mut declarations: Vec<Decl> = pointers.clone();
    declarations.extend(scalars.iter().cloned());
    let flow = match analyze_checked(source, name, Some(&declarations), false) {
        Err(_) => return Err(()),
        Ok(None) => return Ok(vec![]),
        Ok(Some(f)) => f,
    };
    let clean = &part.clean;
    let sig_from = clean[..part.opening].iter().rposition(|c| ";{}".contains(*c)).map_or(0, |i| i + 1);
    let signature = &clean[sig_from..part.opening];
    let mut names: BTreeSet<Text> = declarations.iter().map(|d| d.name(&part).to_vec()).collect();
    names.extend(idents(signature));
    let scalar_names: BTreeSet<Text> = scalars
        .iter()
        .filter(|d| mget(&macros, d.name(&part)).is_none() && fullmatch(INTEGER, d.type_(&part)).is_some())
        .map(|d| d.name(&part).to_vec())
        .collect();
    let n = flow.nodes.len();
    let mut predecessors: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for (i, node) in flow.nodes.iter().enumerate() {
        for &succ in &node.successors {
            predecessors[succ].insert(i);
        }
    }
    let mut groups: Vec<((Text, Text), Vec<Vec<Change>>)> = vec![];
    for dest in &pointers {
        let dst = dest.name(&part).to_vec();
        if !byte_type(dest.type_(&part), &combined) {
            continue;
        }
        let ed = esc(&dst);
        let init_re = re(&format!(r"\s*{ed}\s*=\s*\(\s*([^()]+)\s*\)\s*([^;{{}}]+);\s*\Z"));
        for (fi, first) in flow.nodes.iter().enumerate() {
            let ft = &clean[first.start..first.end];
            let Some(initial) = init_re.match_at(ft, 0) else { continue };
            if despace(group(ft, &initial, 1)) != despace(dest.type_(&part)) {
                continue;
            }
            let rhs = group(ft, &initial, 2);
            if idents(rhs).iter().any(|w| mget(&macros, w).is_some()) {
                continue;
            }
            let root = re(IDENT).match_at(strip(rhs), 0);
            if let Some(r) = &root {
                let root_text = &strip(rhs)[..r[1].unwrap()];
                if re(&format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){}\s*(?=[;=,)\[])", esc(root_text))).search(part.body(), 0).is_some() {
                    continue;
                }
            }
            let Some(typ) = table_type(rhs, &combined, &names)? else { continue };
            let mut current = fi;
            let mut sink: Option<usize> = None;
            for _ in 0..3 {
                let cur = &flow.nodes[current];
                if cur.successors.len() != 1 {
                    break;
                }
                let nxt = *cur.successors.iter().next().unwrap();
                let node = &flow.nodes[nxt];
                if predecessors[nxt] != BTreeSet::from([current]) || node.start < cur.end {
                    break;
                }
                let text = &clean[node.start..node.end];
                let assignment = re(&format!(r"\s*{ed}\s*=(?!=)([^;{{}}]+);\s*\Z")).match_at(text, 0);
                if let Some(a) = &assignment {
                    let a1 = group(text, a, 1);
                    if finditer(&re(&format!(r"\b{ed}\b")), a1, 0, a1.len()).len() == 1 && transparent(a1, &macros) {
                        sink = Some(nxt);
                        break;
                    }
                }
                let literal = re(&format!(r"\s*({IDENT})\s*=\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\s*;\s*\Z")).match_at(text, 0);
                match literal {
                    Some(l) if scalar_names.contains(group(text, &l, 1)) => current = nxt,
                    _ => break,
                }
            }
            let Some(si) = sink else { continue };
            let sink_node = &flow.nodes[si];
            for reused in &pointers {
                let var = reused.name(&part).to_vec();
                if var == dst || despace(reused.type_(&part)) != typ || !flow.names.contains(&var) {
                    continue;
                }
                if first.live.contains(&var) || sink_node.successors.iter().any(|&i| flow.nodes[i].live.contains(&var)) {
                    continue;
                }
                if !refs(&part, reused).iter().any(|h| h.0 < first.start) {
                    continue;
                }
                let sink_text = &clean[sink_node.start..sink_node.end];
                let ev = esc(&var);
                if re(&format!(r"\b{ev}\b")).search(sink_text, 0).is_some() {
                    continue;
                }
                let rhs_start = first.start + initial[4].unwrap();
                let rhs_end = first.start + initial[5].unwrap();
                let mut rep = var.clone();
                rep.extend(cs(" = "));
                rep.extend_from_slice(slice(source, rhs_start, rhs_end));
                rep.push(';');
                let mut changes: Vec<Change> = vec![(first.start, first.end, rep)];
                let eq = re(r"=(?!=)").search(sink_text, 0).ok_or(())?;
                let rhs_off = eq[1].unwrap();
                let tail = &sink_text[rhs_off..];
                let hits = finditer(&re(&format!(r"\b{ed}\b")), tail, 0, tail.len());
                if hits.len() != 1 {
                    return Err(());
                }
                let mut replacement = cs("((");
                replacement.extend_from_slice(dest.type_(&part));
                replacement.push(')');
                replacement.extend_from_slice(&var);
                replacement.push(')');
                changes.push((sink_node.start + rhs_off + hits[0][0].unwrap(), sink_node.start + rhs_off + hits[0][1].unwrap(), replacement));
                let key = (var.clone(), dst.clone());
                match groups.iter_mut().find(|g| g.0 == key) {
                    Some(g) => g.1.push(changes),
                    None => groups.push((key, vec![changes])),
                }
            }
        }
    }
    let mut result: Vec<(Text, Text)> = vec![];
    for (_, sites) in &groups {
        let sites: Vec<&Vec<Change>> = sites.iter().take(6).collect();
        let mut choices: Vec<Vec<&Vec<Change>>> = vec![];
        for i in 0..sites.len() {
            for j in i + 1..sites.len() {
                choices.push(vec![sites[i], sites[j]]);
            }
        }
        for site in &sites {
            choices.push(vec![site]);
        }
        for chosen in choices {
            let changes: Vec<Change> = chosen.iter().flat_map(|c| c.iter().cloned()).collect();
            let mut spans: Vec<(usize, usize)> = changes.iter().map(|c| (c.0, c.1)).collect();
            spans.sort();
            if spans.windows(2).any(|w| w[0].1 > w[1].0) {
                continue;
            }
            let text = edit(source, &changes);
            if text != source && !result.iter().any(|r| r.1 == text) {
                result.push((cs(FAMILY), text));
            }
            if result.len() == LIMIT {
                return Ok(result);
            }
        }
    }
    Ok(result)
}

/// `variants(source, name, header='')`; `None`: Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    variants_r(source, name, header).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_capture_repairs.variants" => {
            if a.len() != 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
                Some(v) => Some(list(&v, |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)]))),
                None => Some("ni".into()),
            }
        }
        _ => None,
    }
}

#[allow(dead_code)]
fn unused(_: &View) {}
