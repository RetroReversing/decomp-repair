//! call_scope_repairs.py: single-call one-shot scopes (`do { f(); } while (0);`), and moving an existing wrapper to a neighbour.
//! Complete (`Flow` nesting beyond `local_flow::MAX_DEPTH` is handed back as `ni`).
use super::integer_repair_support::{edit, view, IDENT};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close_paren, re, re_m};
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const LIMIT: usize = 24;
const KEYWORDS: [&str; 8] = ["if", "while", "for", "switch", "sizeof", "return", "do", "if"];

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `variants(source, name, header='')`; `None`: hand back to the Python.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let flow = match analyze_checked(source, name, None, false) {
        Err(_) => return None,
        Ok(None) => return Some(vec![]),
        Ok(Some(f)) => f,
    };
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let macros: BTreeSet<Text> =
        re_m(r"^\s*#\s*define\s+(\w+)").find_all(&both).iter().map(|m| both[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    if both.windows(8).any(|w| w == ['_', '_', 'L', 'I', 'N', 'E', '_', '_']) {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let float_re = re(&format!(r"\b(?:f32|f64|float|double)\s+({IDENT})\s*;"));
    let body = part.body();
    let floats: BTreeSet<Text> = float_re.find_all(body).iter().map(|m| body[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    let head_re = re(r"\bdo\s*\{\s*$");
    let tail_re = re(r"\s*\}\s*while\s*\(\s*0\s*\)\s*;");
    let hit_re = re(&format!(r"\s*({IDENT})\s*\("));
    let semi = [r"\s*;"];
    let skip = re(r"[{}]|\b(?:break|continue|goto)\b");
    let mut candidates: Vec<(bool, usize, Text)> = vec![];
    let mut wrapped: Vec<(usize, usize, (usize, usize))> = vec![];
    let mut calls: Vec<(usize, usize)> = vec![];
    for node in &flow.nodes {
        let text = &clean[node.start..node.end];
        let Some(hit) = hit_re.match_at(text, 0) else { continue };
        let callee = &text[hit[2].unwrap()..hit[3].unwrap()];
        if macros.contains(callee) || KEYWORDS.iter().any(|k| cs(k) == callee) {
            continue;
        }
        let opening = node.start + hit[1].unwrap() - 1;
        let Some(end) = close_paren(clean, opening) else { continue };
        if end > node.end || fullmatch(&[&cs(semi[0])], 0, &clean[end..node.end]).is_none() {
            continue;
        }
        if !idents(text).is_disjoint(&macros) || skip.search(text, 0).is_some() {
            continue;
        }
        let prefix = &clean[..node.start];
        let head = head_re.search(prefix, 0);
        let tail = tail_re.match_at(&clean[node.end..], 0);
        if let (Some(h), Some(t)) = (&head, &tail) {
            wrapped.push((h[0].unwrap(), node.end + t[1].unwrap(), (node.start, node.end)));
            calls.push((node.start, node.end));
            continue;
        }
        calls.push((node.start, node.end));
        let mut replacement = cs("do { ");
        replacement.extend_from_slice(&source[node.start..node.end]);
        replacement.extend(cs(" } while (0);"));
        let candidate = edit(source, &[(node.start, node.end, replacement)]);
        candidates.push((floats.is_disjoint(&idents(text)), node.start, candidate));
    }
    candidates.sort();
    let mut out: Vec<(Text, Text)> = candidates.into_iter().take(LIMIT).map(|(_, _, c)| (cs("call_one_shot_scope"), c)).collect();
    out.extend(shifted(source, &wrapped, &calls));
    Some(out)
}

/// `shifted(source, wrapped, calls)`: move an existing one-shot wrapper to the call statement just before or after it.
pub fn shifted(source: &[char], wrapped: &[(usize, usize, (usize, usize))], calls: &[(usize, usize)]) -> Vec<(Text, Text)> {
    let mut result = vec![];
    let mut by_start: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    for &c in calls {
        by_start.insert(c.0, c);
    }
    let order: Vec<(usize, usize)> = by_start.into_values().collect();
    let inside: BTreeSet<usize> = wrapped.iter().map(|w| w.2 .0).collect();
    for &(start, end, node) in wrapped {
        let index = order.iter().position(|n| n.0 == node.0).unwrap();
        let before = if index > 0 { Some(order[index - 1]) } else { None };
        let after = if index + 1 < order.len() { Some(order[index + 1]) } else { None };
        for other in [before, after] {
            let Some(other) = other else { continue };
            if inside.contains(&other.0) {
                continue;
            }
            let mut replacement = cs("do { ");
            replacement.extend_from_slice(&source[other.0..other.1]);
            replacement.extend(cs(" } while (0);"));
            result.push((
                cs("call_one_shot_scope_shift"),
                edit(source, &[(start, end, source[node.0..node.1].to_vec()), (other.0, other.1, replacement)]),
            ));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_scope_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
