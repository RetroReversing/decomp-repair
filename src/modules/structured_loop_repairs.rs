//! structured_loop_repairs.py: recover a single-entry conditional back edge as a `do { } while ()` loop. Complete (`Flow`
//! nesting beyond `local_flow::MAX_DEPTH`, and any input where the Python's `statement_end` raises, is handed back as `ni`).
use super::integer_repair_support::{edit, IDENT};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close_paren, re, rstrip, slice};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};

type Text = Vec<char>;

/// `variants(source, name)`; `None`: hand back to the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let mut flow = match analyze_checked(source, name, None, false) {
        Err(_) => return None,
        Ok(None) => return Some(vec![]),
        Ok(Some(f)) => f,
    };
    let part = flow.part.clone();
    let clean = &part.clean;
    let mut result: Vec<(Text, Text)> = vec![];
    let if_re = re(r"\bif\s*\(");
    let else_re = re(r"\s*else\b");
    let jump_re = re(r"\s*(?:break|continue)\b");
    let case_re = re(r"\b(?:case\s+[^:]+|default)\s*:");
    let switch_re = re(r"\bswitch\s*\(");
    let decl_re = re(&format!(r"(?<=[;{{}}])\s*(?:struct\s+)?({IDENT})\s+\**\s*{IDENT}\s*(?:[;=,\[])"));
    let labels = flow.labels.clone();
    for (label, index) in &labels {
        let entry = flow.nodes[*index].clone();
        let between = rstrip(&clean[part.opening + 1..entry.start]);
        if !matches!(between.last(), None | Some(';' | '{' | '}')) {
            continue;
        }
        let jumps: Vec<usize> = flow.gotos.iter().filter(|(_, k)| k == label).map(|(i, _)| *i).collect();
        if jumps.len() != 1 {
            continue;
        }
        let jump = flow.nodes[jumps[0]].clone();
        if jump.start <= entry.end {
            continue;
        }
        let region = &clean[entry.end..jump.start];
        for hit in if_re.find_all(region) {
            let start = entry.end + hit[0].unwrap();
            let opening = entry.end + hit[1].unwrap() - 1;
            let Some(end) = close_paren(clean, opening) else { continue };
            let body = flow.skip(end, part.end);
            let stop = flow.statement_end_at(body, part.end).ok()??;
            let text = strip(slice(clean, body, stop));
            let lab: String = escape(label).iter().collect();
            if fullmatch(&[&cs(&format!(r"(?:\{{\s*)?goto\s+{lab}\s*;\s*(?:\}})?"))], 0, text).is_none() {
                continue;
            }
            if else_re.match_at(&clean[stop..], 0).is_some() {
                continue;
            }
            let inner = &clean[entry.end..start];
            if inner.iter().filter(|&&c| c == '{').count() != inner.iter().filter(|&&c| c == '}').count() {
                continue;
            }
            let mut padded = vec![';'];
            padded.extend_from_slice(inner);
            let bad = decl_re.find_all(&padded).iter().any(|m| {
                let w = &padded[m[2].unwrap()..m[3].unwrap()];
                !["goto", "return", "case", "break", "continue"].iter().any(|k| cs(k) == w)
            });
            if bad {
                continue;
            }
            let mut safe = true;
            for (i, key) in &flow.gotos {
                let target = &flow.nodes[flow.labels.iter().find(|(l, _)| l == key).unwrap().1];
                let origin = &flow.nodes[*i];
                if !(entry.start <= origin.start && origin.start < stop) && entry.start <= target.start && target.start < stop {
                    safe = false;
                }
            }
            for node in &flow.nodes {
                if entry.end <= node.start && node.start < start && jump_re.match_at(&clean[node.start..node.end], 0).is_some() {
                    if node.successors.is_empty()
                        || node.successors.iter().any(|&n| !(entry.end <= flow.nodes[n].start && flow.nodes[n].start < start))
                    {
                        safe = false;
                    }
                }
            }
            for m in case_re.find_all(inner) {
                let pos = entry.end + m[0].unwrap();
                let mut contained = false;
                for sw in switch_re.find_all(&inner[..m[0].unwrap()]) {
                    let sw = entry.end + sw[0].unwrap();
                    if flow.statement_end_at(sw, part.end).ok()?? > pos {
                        contained = true;
                    }
                }
                if !contained {
                    safe = false;
                }
            }
            if !safe {
                continue;
            }
            let mut replacement = cs("do {");
            replacement.extend_from_slice(&source[entry.end..start]);
            replacement.extend(cs("} while ("));
            replacement.extend_from_slice(&source[opening + 1..end - 1]);
            replacement.extend(cs(");"));
            result.push((cs("structured_backedge"), edit(source, &[(entry.start, stop, replacement)])));
            if result.len() >= 4 {
                return Some(result);
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "structured_loop_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
