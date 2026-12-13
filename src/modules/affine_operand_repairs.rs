//! affine_operand_repairs.py: scalar reuse and affine-counter hypotheses (`variants`, `operand_variants`, `guards`, `counter_variants`).
//! `variants` calls `operand_variants` without evidence rows, so every `operand_focus.weight` is 0 and the focus ordering is the source order.
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH`, or a use outside every flow node (Python raises), is handed back (`ni`).
use super::integer_repair_support::{edit, refs, split_args, Decl, IDENT};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::pyre::DOTALL;
use crate::scan::py_isspace;

const LIMIT: usize = 48;
const MAX_SCRATCH: usize = 16;
const FAM: [&str; 3] = ["paired_operand_reuse", "affine_counter", "affine_counter_guard"];

fn word(t: &[char]) -> bool {
    ["int", "signed int", "s32"].iter().any(|w| cs(w) == t)
}

fn pure(text: &[char]) -> bool {
    re(&format!(r"\b(?:volatile|sizeof)\b|\+\+|--|[=,?:]|\b{IDENT}\s*\(")).search(text, 0).is_none()
}

fn differences(text: &[char]) -> Option<(Text, Text)> {
    let mut depth = 0i64;
    for (i, &c) in text.iter().enumerate() {
        depth += "([".contains(c) as i64 - ")]".contains(c) as i64;
        if c == '-' && depth == 0 && text.get(i + 1) != Some(&'>') {
            return Some((strip(&text[..i]).to_vec(), strip(&text[i + 1..]).to_vec()));
        }
    }
    None
}

fn unparen(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close_paren(&t, 0) == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

fn narrow_load(text: &[char], clean: &[char]) -> bool {
    let text = unparen(text);
    if text.first() == Some(&'*') {
        let pointer = unparen(&text[1..]);
        return re(r"\(\s*(?:s16|signed\s+short|short)\s*\*\s*\)").match_at(&pointer, 0).is_some();
    }
    let Some(array) = fullmatch(&[&cs(&format!(r"({IDENT})\s*\[\s*\d+\s*\]"))], 0, &text) else { return false };
    let name = group(&text, &array, 1);
    let decls = finditer(
        &re(&format!(r"\b((?:unsigned\s+|signed\s+)?short|s16|u16)\s+(?:\*\s*)?{}\s*(?:\[|[,;)])", esc(name))),
        clean,
        0,
        clean.len(),
    );
    decls.len() == 1 && re(r"unsigned\b|u16\b").match_at(group(clean, &decls[0], 1), 0).is_none()
}

struct Site {
    start: usize,
    end: usize,
    dest: Text,
    operands: (Text, Text),
    halfword: bool,
}

fn joined_ops(s: &Site) -> Text {
    let mut t = s.dest.clone();
    t.extend(s.operands.0.clone());
    t.push(' ');
    t.extend(s.operands.1.clone());
    t
}

fn operand_variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let part = &flow.part;
    let clean = &part.clean;
    let mut order: Vec<usize> = (0..flow.nodes.len()).collect();
    order.sort_by_key(|&i| flow.nodes[i].start);
    let mut sites: Vec<Site> = vec![];
    let store_p = cs(r"\s*(.+?)\s*=(?!=)\s*(.*?)\s*;\s*");
    let half = re(r"\(\s*(?:s16|u16|short|signed\s+short|unsigned\s+short)\s*\*\s*\)");
    for &i in &order {
        let node = &flow.nodes[i];
        let text = &clean[node.start..node.end];
        let Some(store) = fullmatch(&[&store_p], DOTALL, text) else { continue };
        let (dest, value) = (group(text, &store, 1), group(text, &store, 2));
        if !pure(dest) || !pure(value) {
            continue;
        }
        let Some(operands) = differences(value) else { continue };
        if !(narrow_load(&operands.0, clean) && narrow_load(&operands.1, clean)) {
            continue;
        }
        let starred = super::pattern_repairs::lstrip(dest).first() == Some(&'*');
        if !dest.contains(&'[') && !starred {
            continue;
        }
        let destination = unparen(dest);
        let halfword = destination.first() == Some(&'*') && half.match_at(&unparen(&destination[1..]), 0).is_some();
        sites.push(Site { start: node.start, end: node.end, dest: dest.to_vec(), operands, halfword });
    }
    if sites.len() < 2 {
        return Ok(vec![]);
    }
    let mut locals: Vec<&Decl> = vec![];
    for d in &flow.locals {
        if !word(d.type_(part)) {
            continue;
        }
        let before = &clean[part.opening + 1..d.start.max(part.opening + 1)];
        if before.iter().filter(|&&c| c == '{').count() == before.iter().filter(|&&c| c == '}').count() {
            locals.push(d);
        }
    }
    locals.truncate(MAX_SCRATCH);
    let used: Vec<bool> = locals.iter().map(|d| !refs(part, d).is_empty()).collect();
    let mut pairs: Vec<(usize, usize)> = vec![];
    for a in 0..locals.len() {
        for b in 0..locals.len() {
            if a != b {
                pairs.push((a, b));
            }
        }
    }
    pairs.sort_by_key(|&(a, b)| (used[a], locals[a].start, locals[b].start));
    let mut result: Vec<(&'static str, Text)> = vec![];
    for (a, b) in pairs {
        let (left, right) = (locals[a], locals[b]);
        let (ln, rn) = (left.name(part), right.name(part));
        let pat = re(&format!(r"\b(?:{}|{})\b", st(ln), st(rn)));
        let selected: Vec<&Site> = sites
            .iter()
            .filter(|s| {
                left.end < s.start && right.end < s.start && flow.dead(ln, s.start) && flow.dead(rn, s.start) && pat.search(&joined_ops(s), 0).is_none()
            })
            .collect();
        if selected.len() < 2 {
            continue;
        }
        let groups: Vec<Vec<&Site>> = vec![
            selected.clone(),
            selected.iter().copied().filter(|s| s.halfword).collect(),
            selected.iter().copied().filter(|s| !s.halfword).collect(),
        ];
        for group_ in groups {
            if group_.len() < 2 {
                continue;
            }
            let mut edits: Vec<Edit> = vec![];
            for s in &group_ {
                let (mut x, mut y) = s.operands.clone();
                if s.halfword {
                    x = [cs("(unsigned short)("), x, cs(")")].concat();
                    y = [cs("(unsigned short)("), y, cs(")")].concat();
                }
                edits.push((s.start, s.end, [ln, &cs(" = "), &x, &cs("; "), rn, &cs(" = "), &y, &cs("; "), &s.dest[..], &cs(" = "), ln, &cs(" - "), rn, &cs(";")].concat()));
            }
            let candidate = edit(source, &edits);
            if !result.iter().any(|(_, t)| *t == candidate) {
                result.push((FAM[0], candidate));
            }
            if result.len() >= LIMIT {
                return Ok(result);
            }
        }
    }
    Ok(result)
}

fn guards(source: &[char], name: &[char]) -> Result<Vec<Edit>, Bail> {
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let part = &flow.part;
    let clean = &part.clean;
    let body = part.body();
    let mut result: Vec<Edit> = vec![];
    for hit in finditer(&re(&format!(r"\bif\s*\(\s*({IDENT})\s*\)\s*\{{")), body, 0, body.len()) {
        let v = group(body, &hit, 1);
        let ev = esc(v);
        let Some(decl) = re(&format!(r"\b(?:int|s32|u32|unsigned(?:\s+int)?)\s+{ev}\s*=\s*[^;{{}}]+;")).search(clean, 0) else { continue };
        let ds = decl[0].unwrap();
        if ds < part.opening {
            continue;
        }
        let before = if part.opening + 1 <= ds { &clean[part.opening + 1..ds] } else { &clean[0..0] };
        let last = rstrip(before).last().copied();
        if !matches!(last, None | Some(';') | Some('}'))
            || before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count()
            || re(&format!(r"\b(?:int|s32|u32|unsigned|short|char)\s+\**\s*{ev}\b")).find_all(body).len() != 1
        {
            continue;
        }
        let opening = part.opening + 1 + hit[1].unwrap() - 1;
        let end = close(clean, opening, '{', '}');
        let other = match end {
            Some(e) => re(r"\s*else\s*\{").match_at(&clean[e..], 0),
            None => None,
        };
        let (Some(end), Some(other)) = (end, other) else { continue };
        let second = end + other[1].unwrap() - 1;
        let stop = close(clean, second, '{', '}');
        let arm = strip(&clean[opening + 1..end - 1]);
        if let Some(stop) = stop {
            if arm == strip(&clean[second + 1..stop - 1])
                && arm.iter().filter(|&&c| c == ';').count() == 1
                && re(r"[{}:]|\b(?:int|unsigned|signed|short|long|char|float|double|struct|union|goto|break|continue)\b").search(arm, 0).is_none()
            {
                result.push((part.opening + 1 + hit[0].unwrap(), stop, strip(&source[opening + 1..end - 1]).to_vec()));
            }
        }
    }
    result.truncate(4);
    Ok(result)
}

fn counter_variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let part = &flow.part;
    let clean = &part.clean;
    let body_all = part.body();
    let mut result: Vec<(&'static str, Text)> = vec![];
    for hit in finditer(&re(r"\bfor\s*\("), body_all, 0, body_all.len()) {
        let opening = part.opening + hit[1].unwrap();
        let Some(end) = close_paren(clean, opening) else { continue };
        let inner = &clean[opening + 1..end - 1];
        let sections: Vec<&[char]> = inner.split(|&c| c == ';').collect();
        if sections.len() != 3 {
            continue;
        }
        let (init, condition, step) = (sections[0], sections[1], sections[2]);
        let initial: Vec<Text> = split_args(init).iter().map(|&(a, b)| strip(&init[a..b]).to_vec()).collect();
        let steps: Vec<Text> = split_args(step).iter().map(|&(a, b)| strip(&step[a..b]).to_vec()).collect();
        let Some(first_init) = initial.first() else { continue };
        let Some(index) = fullmatch(&[&cs(&format!(r"({IDENT})\s*=\s*0"))], 0, first_init) else { continue };
        let idx = group(first_init, &index, 1).to_vec();
        let cond = strip(condition);
        let Some(bound) = fullmatch(&[&cs(&format!(r"{}\s*<\s*([1-9]\d{{0,3}})", esc(&idx)))], 0, cond) else { continue };
        let bound_v = group(cond, &bound, 1).to_vec();
        if steps.is_empty() || !(steps[0] == [idx.clone(), cs("++")].concat() || steps[0] == [cs("++"), idx.clone()].concat()) {
            continue;
        }
        let mut body = end;
        while body < clean.len() && py_isspace(clean[body]) {
            body += 1;
        }
        let stop = if clean.get(body) == Some(&'{') { close(clean, body, '{', '}') } else { None };
        let Some(stop) = stop else { continue };
        if initial.len() != 2 || steps.len() != 2 {
            continue;
        }
        let Some(counter) = fullmatch(&[&cs(&format!(r"({IDENT})\s*=\s*0"))], 0, &initial[1]) else { continue };
        let variable = group(&initial[1], &counter, 1).to_vec();
        let Some(stride) = fullmatch(&[&cs(&format!(r"{}\s*\+=\s*([1-9]\d{{0,3}})", esc(&variable)))], 0, &steps[1]) else { continue };
        let stride_v = group(&steps[1], &stride, 1).to_vec();
        let Some(decl) = flow.locals.iter().find(|d| d.name(part) == &variable[..] && word(d.type_(part))) else { continue };
        let num = |t: &[char]| st(t).parse::<i64>().unwrap();
        if variable == idx
            || re(&format!(r"\b(?:unsigned(?:\s+int)?|int|u32|s32)\s+{}\s*;", esc(&idx))).search(clean, 0).is_none()
            || re(&format!(r"(?&)\s*(?:\(\s*)*{}\b", esc(&idx))).search(body_all, 0).is_some()
            || num(&bound_v) * num(&stride_v) > 2147483647
        {
            continue;
        }
        let body_text = &clean[body + 1..stop - 1];
        let (ev, ei) = (esc(&variable), esc(&idx));
        let mutation = format!(r"\b(?:{ev}|{ei})\s*(?:[+*/%&|^\-]?=|\+\+|--)|(?:\+\+|--)\s*(?:{ev}|{ei})\b");
        if re(&mutation).search(body_text, 0).is_some() || re(&format!(r"\b{IDENT}\s+\**\s*{ei}\s*(?=[;=,\[])")).search(body_text, 0).is_some() {
            continue;
        }
        let all_refs = refs(part, decl);
        let uses: Vec<(usize, usize)> = all_refs.iter().copied().filter(|h| body < h.0 && h.0 < stop).collect();
        if uses.is_empty() || all_refs.iter().any(|h| h.0 >= stop) {
            continue;
        }
        let Some(first) = flow.at(uses[0].0) else { continue };
        if first.start < body || first.start > uses[0].0 {
            continue;
        }
        if fullmatch(&[&cs(&format!(r"{IDENT}\s*=(?!=)[^;]+;"))], DOTALL, strip(&clean[first.start..first.end])).is_none() {
            continue;
        }
        let first_index = flow.nodes.iter().position(|n| n == first).unwrap();
        let loop_nodes: Vec<usize> = (0..flow.nodes.len()).filter(|&i| body < flow.nodes[i].start && flow.nodes[i].start < stop).collect();
        let goto_sources: Vec<usize> = flow.gotos.iter().map(|g| g.0).collect();
        let mut incoming = false;
        for (i, n) in flow.nodes.iter().enumerate() {
            if !loop_nodes.contains(&i) && goto_sources.contains(&i) && n.successors.iter().any(|j| loop_nodes.contains(j)) {
                incoming = true;
            }
        }
        if incoming {
            continue;
        }
        let mut seen: Vec<usize> = vec![];
        let mut pending: Vec<usize> = (0..flow.nodes.len()).filter(|&i| flow.nodes[i].start == opening + 1).collect();
        while let Some(i) = pending.pop() {
            if seen.contains(&i) || i == first_index {
                continue;
            }
            seen.push(i);
            pending.extend(flow.nodes[i].successors.iter().copied());
        }
        let mut hit_seen = false;
        for h in &uses {
            let Some(n) = flow.at(h.0) else { return Err(Bail) };
            let i = flow.nodes.iter().position(|m| m == n).unwrap();
            if seen.contains(&i) {
                hit_seen = true;
                break;
            }
        }
        if hit_seen {
            continue;
        }
        let assignment = [&variable[..], &cs(" = "), &idx, &cs(" * "), &stride_v, &cs("; ")].concat();
        let head = [&initial[0][..], &cs(";"), condition, &cs("; "), &steps[0]].concat();
        let candidate = edit(source, &[(opening + 1, end - 1, head), (first.start, first.start, assignment)]);
        result.push((FAM[1], candidate.clone()));
        for g in guards(&candidate, name)? {
            result.push((FAM[2], edit(&candidate, &[g])));
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    result.truncate(LIMIT);
    Ok(result)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let mut r = operand_variants(source, name)?;
    r.extend(counter_variants(source, name)?);
    Ok(r)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "affine_operand_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        _ => Some("ni".to_string()),
    }
}
