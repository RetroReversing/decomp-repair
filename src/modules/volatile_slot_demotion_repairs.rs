//! volatile_slot_demotion_repairs.py: `volatile` members the agent forced into m2c's locals struct, turned back into
//! plain locals (or, for `&locals.other`, into that expression at each read).
//! `variants` returns `None` where the Python raises (`scope.index('\n', ...)` finds no newline after an address
//! assignment): the caller keeps the Python.
use super::csource::sub;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, span};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "volatile_slot_demotion";
type Text = Vec<char>;

/// `text.strip()`.
fn strip(t: &[char]) -> &[char] {
    super::pattern_repairs::lstrip(super::pattern_repairs::rstrip(t))
}

/// `_name_and_type(text)`: `(name, type)` of a member, `None` when it has no name.
fn name_and_type(text: &[char]) -> Option<(Text, Text)> {
    let plain = sub(&re(r"\bvolatile\b"), text, &[]);
    let hit = re(&format!(r"({IDENT})\s*(\[[^\]]*\])?\s*$")).search(&plain, 0)?;
    let kind0 = strip(&plain[..hit[0].unwrap()]).to_vec();
    let kind = sub(&re(r"\s*\*\s*"), &kind0, &cs(" *"));
    let mut out = vec![];
    for word in kind.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(word);
    }
    Some((slice(&plain, hit[2].unwrap(), hit[3].unwrap()).to_vec(), out))
}

struct Plan {
    member: Text,
    kind: Text,
    uses: Vec<(usize, usize)>,
    assign: (usize, usize),
    value: Text,
    address: bool,
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let structure_rx = re_m(&format!(
        r"^(?P<indent>[ \t]*)struct[ \t]*\{{[ \t]*\n(?P<body>(?:[^{{}}]*\n)*?)[ \t]*\}}[ \t]*(?P<name>{IDENT})[ \t]*;[ \t]*\n"
    ));
    let (g_body, g_name) = (structure_rx.names["body"], structure_rx.names["name"]);
    let limited = slice(clean, 0, part.end);
    let Some(structure) = structure_rx.search(limited, part.opening) else { return Some(vec![]) };
    let body = group(clean, &structure, g_body).to_vec();
    let member_rx = re_m(r"^[ \t]*(?P<text>[^;{}\n]+);[ \t]*\n");
    let g_text = member_rx.names["text"];
    let members: Vec<(usize, usize, Text)> = finditer(&member_rx, &body, 0, body.len())
        .iter()
        .map(|h| (h[0].unwrap(), h[1].unwrap(), strip(group(&body, h, g_text)).to_vec()))
        .collect();
    let vol = re(r"\bvolatile\b");
    let pad = re(r"u8\s+\w+\[\d+\]\Z");
    let is_pad = |t: &[char]| pad.match_at(t, 0).is_some();
    let volatile: Vec<usize> = (0..members.len()).filter(|&i| vol.search(&members[i].2, 0).is_some() && !members[i].2.contains(&'[')).collect();
    if volatile.is_empty() || members.iter().any(|m| vol.search(&m.2, 0).is_some() && m.2.contains(&'[')) {
        return Some(vec![]);
    }
    let first = volatile[0];
    for i in first..members.len() {
        if !volatile.contains(&i) && !is_pad(&members[i].2) {
            return Some(vec![]);
        }
    }
    let cut = if first > 0 && is_pad(&members[first - 1].2) { first - 1 } else { first };
    let holder = group(clean, &structure, g_name).to_vec();
    let holder_s: String = holder.iter().collect();
    let base = span(&structure, 0).1;
    let scope = slice(clean, base, part.end).to_vec();
    let eq = re(r"[ \t]*=(?!=)");
    let rest_rx = re(r"[ \t]*=[ \t]*([^;]*);");
    let mut plans: Vec<Plan> = vec![];
    for &i in &volatile {
        let Some((member, kind)) = name_and_type(&members[i].2) else { return Some(vec![]) };
        let member_s: String = member.iter().collect();
        let uses_rx = re(&format!(r"(?<![\w.>]){holder_s}\.{member_s}\b"));
        let uses: Vec<(usize, usize)> = finditer(&uses_rx, &scope, 0, scope.len()).iter().map(|h| span(h, 0)).collect();
        if uses.is_empty() {
            return Some(vec![]);
        }
        let assigns: Vec<(usize, usize)> = uses.iter().copied().filter(|u| eq.match_at(slice_from(&scope, u.1), 0).is_some()).collect();
        if assigns.len() != 1 {
            return Some(vec![]);
        }
        let assign = assigns[0];
        let tail = slice_from(&scope, assign.1);
        let value: Option<Text> = rest_rx.match_at(tail, 0).map(|r| strip(&tail[r[2].unwrap()..r[3].unwrap()]).to_vec());
        let value = value.filter(|v| !v.is_empty());
        let addr_rx = re(&format!(r"(?&)\s*{holder_s}\.{IDENT}\Z"));
        let address = value.as_ref().is_some_and(|v| addr_rx.match_at(v, 0).is_some());
        plans.push(Plan { member, kind, uses, assign, value: value.unwrap_or_default(), address });
    }
    let mut result: Vec<(Text, Text)> = vec![];
    let all: Vec<usize> = (0..plans.len()).collect();
    let mut subsets = vec![all.clone()];
    if plans.iter().any(|p| p.address) && plans.iter().any(|p| !p.address) {
        subsets.push((0..plans.len()).filter(|&k| !plans[k].address).collect());
    }
    let body_start = span(&structure, g_body).0;
    let body_end = span(&structure, g_body).1;
    for chosen in subsets {
        if chosen.is_empty() {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![(body_start + members[cut].0, body_end, vec![])];
        let mut locals: Text = vec![];
        for (k, plan) in plans.iter().enumerate() {
            if !chosen.contains(&k) {
                continue;
            }
            let member_s: String = plan.member.iter().collect();
            let local = cs(&format!("__repair_slot_{member_s}"));
            if plan.address {
                for use_ in &plan.uses {
                    if *use_ == plan.assign {
                        let stop = super::pattern_repairs::find_text(&scope, &[';'], use_.1)? + 1;
                        let line_start = scope[..use_.0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                        let line_end = super::pattern_repairs::find_text(&scope, &['\n'], stop)? + 1;
                        edits.push((base + line_start, base + line_end, vec![]));
                    } else {
                        edits.push((base + use_.0, base + use_.1, plan.value.clone()));
                    }
                }
            } else {
                locals.extend(cs("    "));
                locals.extend(&plan.kind);
                if !plan.kind.ends_with(&['*']) {
                    locals.push(' ');
                }
                locals.extend(&local);
                locals.extend(cs(";\n"));
                for use_ in &plan.uses {
                    edits.push((base + use_.0, base + use_.1, local.clone()));
                }
            }
        }
        if chosen.len() != plans.len() {
            let mut keep: Text = vec![];
            for i in cut..members.len() {
                let nm = name_and_type(&members[i].2).map(|x| x.0);
                if (0..plans.len()).any(|k| !chosen.contains(&k) && Some(&plans[k].member) == nm.as_ref()) {
                    keep.extend(cs("        "));
                    keep.extend(&members[i].2);
                    keep.extend(cs(";\n"));
                }
            }
            edits[0].2 = keep;
        }
        edits.push((base, base, locals));
        let text = edit(source, &edits);
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((cs(FAMILY), text));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_slot_demotion_repairs.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
