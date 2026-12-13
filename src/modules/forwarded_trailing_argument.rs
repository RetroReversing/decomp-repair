//! forwarded_trailing_argument.py: one more argument at the end of a callee's calls, when the target's registers hold
//! the caller's parameters there. Public: [`variants`] (`None`: `target_call_arity_repairs::calls` was left to
//! Python for this assembly).
use super::integer_repair_support::{calls, edit, split_args, view};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, Edit};
use super::passthrough_argument_repairs::{transfer, CALLER_SAVED, CALLER_SAVED_MORE, NO_GPR_WRITE};
use super::target_call_arity_repairs as arity;
use super::untouched_argument_parameter::{definition, header_counts, param_name, params};
use super::wave3_m_util::strip;
use super::{cs, escape};
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "forwarded_trailing_argument";
const ARGUMENTS: [&str; 4] = ["a0", "a1", "a2", "a3"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

type Site = BTreeMap<usize, (usize, bool)>;

/// `_sites(asm)`: `{callee: [{argument register index: (parameter index, written by a copy)}]}` for the `jal`s before any branch.
fn sites(asm: &[char]) -> Vec<(Text, Vec<Site>)> {
    let rows = arity::instructions(asm);
    let mut registers: Vec<(String, usize)> = ARGUMENTS.iter().enumerate().map(|(i, r)| (r.to_string(), i)).collect();
    let mut written: Vec<String> = vec![];
    let mut found: Vec<(Text, Vec<Site>)> = vec![];
    let dest_re = re(r"\$(\w+)");
    let mut step = |row: &(String, Text), registers: &mut Vec<(String, usize)>, written: &mut Vec<String>| -> bool {
        let (op, operands) = row;
        if !transfer(registers, op, operands) {
            return false;
        }
        if let Some(m) = dest_re.match_at(operands, 0) {
            if !NO_GPR_WRITE.contains(&op.as_str()) {
                let d = st(group(operands, &m, 1));
                if !written.contains(&d) {
                    written.push(d);
                }
            }
        }
        true
    };
    let mut pc = 0;
    while pc < rows.len() {
        let (op, operands) = rows[pc].clone();
        pc += 1;
        if op != "jal" {
            if !step(&rows[pc - 1], &mut registers, &mut written) {
                break;
            }
            continue;
        }
        registers.retain(|(r, _)| r != "ra");
        if pc == rows.len() || !step(&rows[pc], &mut registers, &mut written) {
            break;
        }
        pc += 1;
        let mut site = Site::new();
        for (i, reg) in ARGUMENTS.iter().enumerate() {
            if let Some((_, o)) = registers.iter().find(|(r, _)| r == reg) {
                site.insert(i, (*o, written.iter().any(|w| w == reg)));
            }
        }
        let key = strip(&operands).to_vec();
        match found.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1.push(site),
            None => found.push((key, vec![site])),
        }
        let saved = |r: &str| CALLER_SAVED.contains(&r) || CALLER_SAVED_MORE.contains(&r);
        registers.retain(|(r, _)| !saved(r));
        written.retain(|r| !saved(r));
    }
    found
}

/// `variants(source, name, asm, header='', callees='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char], callees: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if asm.is_empty() || !asm.windows(3).any(|w| w == ['j', 'a', 'l']) {
        return Some(vec![]);
    }
    let e: String = escape(name).iter().collect();
    let before = rstrip(&part.clean[..part.opening]).to_vec();
    let Some(head) = re(&format!(r"\b{e}\s*\(([^()]*)\)\s*$")).search(&before, 0) else { return Some(vec![]) };
    let head_params = group(&before, &head, 1).to_vec();
    if head_params.windows(3).any(|w| w == ['.', '.', '.']) {
        return Some(vec![]);
    }
    let names: Vec<Option<Text>> = params(&head_params).iter().map(|p| param_name(p)).collect();
    if names.is_empty() || names.iter().any(|n| n.is_none()) {
        return Some(vec![]);
    }
    let names: Vec<Text> = names.into_iter().flatten().collect();
    let body = slice(&part.clean, part.opening, part.end).to_vec();
    let mut counts: Vec<(Text, usize)> = vec![];
    for (callee, _) in arity::calls(asm, false, false)? {
        match counts.iter_mut().find(|(k, _)| *k == callee) {
            Some(c) => c.1 += 1,
            None => counts.push((callee, 1)),
        }
    }
    let ident = re(r"[A-Za-z_]\w*\Z");
    let mut result: Vec<(String, Text)> = vec![];
    for (callee, sites) in sites(asm) {
        let count = counts.iter().find(|(k, _)| *k == callee).map(|c| c.1);
        if callee == name || ident.match_at(&callee, 0).is_none() || Some(sites.len()) != count {
            continue;
        }
        let found = calls(&part, &callee);
        if found.len() != sites.len() {
            continue;
        }
        let given: Vec<Vec<Text>> = found
            .iter()
            .map(|&(start, end)| {
                let inner = &part.clean[start..end];
                if strip(inner).is_empty() {
                    vec![]
                } else {
                    split_args(inner).into_iter().map(|(x, y)| strip(&part.source[start + x..start + y]).to_vec()).collect()
                }
            })
            .collect();
        let k = given[0].len();
        if k >= 4 || given.iter().any(|each| each.len() != k) {
            continue;
        }
        if !sites.iter().all(|s| s.get(&k).map_or(false, |v| v.0 < names.len())) || !sites.iter().any(|s| s[&k].1) {
            continue;
        }
        let slots: Vec<&Text> = sites.iter().map(|s| &names[s[&k].0]).collect();
        if slots.iter().zip(&given).any(|(slot, each)| each.contains(slot)) {
            continue;
        }
        let touched = slots.iter().any(|slot| {
            let sl = st(slot);
            re(&format!(
                r"(?<![\w.>]){sl}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{sl}\b|\b{sl}\s*(?:\+\+|--)|(?&)\s*{sl}\b"
            ))
            .search(&body, 0)
            .is_some()
        });
        if touched {
            continue;
        }
        if let Some(matched) = definition(callees, &callee) {
            if matched.len() != k + 1 {
                continue;
            }
        }
        if header_counts(header, &callee).iter().any(|&c| c != (k + 1) as i64) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        let ce: String = escape(&callee).iter().collect();
        let prefix = &part.clean[..head[0].unwrap()];
        let decl = re_m(&format!(r"^[^\n;{{}}#=]*\b{ce}\s*\(([^()]*)\)\s*;")).search(prefix, 0);
        if let Some(d) = decl {
            let ps = strip(group(prefix, &d, 1)).to_vec();
            if !ps.is_empty() {
                let void = ps == cs("void");
                if ps.windows(3).any(|w| w == ['.', '.', '.']) || (void && k != 0) || (!void && params(&ps).len() != k) {
                    continue;
                }
                let mut rep = if void { cs("s32") } else { ps.clone() };
                if !void {
                    rep.extend(cs(", s32"));
                }
                edits.push((d[2].unwrap(), d[3].unwrap(), rep));
            }
        }
        for ((start, end), (each, slot)) in found.iter().zip(given.iter().zip(&slots)) {
            let mut parts: Vec<Text> = each.clone();
            parts.push((*slot).clone());
            edits.push((*start, *end, parts.join(&[',', ' '][..])));
        }
        result.push((FAMILY.to_string(), edit(source, &edits)));
    }
    result.truncate(4);
    let _ = finditer;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "forwarded_trailing_argument.variants" => {
            let header = a.get(3).map_or(vec![], |c| text(c));
            let callees = a.get(4).map_or(vec![], |c| text(c));
            match variants(&text(a[0]), &text(a[1]), &text(a[2]), &header, &callees) {
                Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
                None => Some("ni".to_string()),
            }
        }
        _ => None,
    }
}
