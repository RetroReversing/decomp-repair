//! initializer_clusters.py: pure comma initializers exposed as statements, joined with a nearby independent address
//! initializer. `allocation_repairs.initialization_orders` (still Python, a 75-line helper no other ported module needs) is
//! ported here as a private function. Nesting beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::allocator_call_guards::{context, declarations, dominators};
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, locals_for, split_args, view, Decl, IDENT, NUMBER};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close_paren, re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, strip, sub};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "initialization_cluster";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn join_spaced(parts: &[&[char]]) -> Text {
    let mut out: Text = vec![];
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.extend_from_slice(p);
    }
    out
}

/// `declared = {d['name']: d for d in ...}`: insertion-ordered, a later declaration replaces an earlier one in place.
fn declared_of(part: &super::integer_repair_support::View, decls: Vec<Decl>) -> Vec<(Text, Decl)> {
    let mut out: Vec<(Text, Decl)> = vec![];
    for d in decls {
        let n = d.name(part).to_vec();
        match out.iter_mut().find(|(k, _)| *k == n) {
            Some(slot) => slot.1 = d,
            None => out.push((n, d)),
        }
    }
    out
}

fn lookup<'a>(declared: &'a [(Text, Decl)], n: &[char]) -> Option<&'a Decl> {
    declared.iter().find(|(k, _)| k == n).map(|(_, d)| d)
}

/// The shared `array_atom` of both patterns: the declared arrays, escaped and sorted, or a never-matching group.
fn array_atom(body: &[char]) -> (BTreeSet<Text>, String) {
    let found = re(&format!(r"\b(?:char|[su](?:8|16|32)|int)\s+({IDENT})\s*\[\s*{NUMBER}\s*\]"));
    let arrays: BTreeSet<Text> = found.find_all(body).iter().map(|m| grp(body, m, 1).unwrap().to_vec()).collect();
    let atom = if arrays.is_empty() { "(?!)".to_string() } else { arrays.iter().map(|a| e(a)).collect::<Vec<_>>().join("|") };
    (arrays, atom)
}

/// `allocation_repairs.initialization_orders(source, name, header='')`.
fn initialization_orders(source: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let mut decls = declarations(&part);
    decls.extend(locals_for(&part));
    let declared = declared_of(&part, decls);
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&both).iter().map(|m| grp(&both, m, 1).unwrap().to_vec()).collect();
    let body = part.body();
    let (arrays, array_atom) = array_atom(body);
    let atom = format!(r"(?:{NUMBER}|(?&)\s*{IDENT}(?:\s*\.\s*{IDENT})*|{array_atom})");
    let hits = re(&format!(r"\b({IDENT})\s*=\s*({atom})\s*;")).find_all(body);
    let mut out: Vec<Text> = vec![];
    let ob = part.opening + 1;
    let hs = |h: &Vec<Option<usize>>| h[0].unwrap();
    let he = |h: &Vec<Option<usize>>| h[1].unwrap();
    for pair in hits.windows(2) {
        let (left, right) = (&pair[0], &pair[1]);
        if !strip(slice(body, he(left), hs(right))).is_empty() {
            continue;
        }
        let (start, mid, end) = (ob + hs(left), ob + hs(right), ob + he(right));
        let (a, b) = (grp(body, left, 1).unwrap(), grp(body, right, 1).unwrap());
        let prefix = super::pattern_repairs::rstrip(slice(&part.clean, ob, start));
        if !prefix.is_empty() && !";{}".contains(*prefix.last().unwrap()) {
            continue;
        }
        if a == b {
            continue;
        }
        let (Some(da), Some(db)) = (lookup(&declared, a), lookup(&declared, b)) else { continue };
        if da.end > start || db.end > start {
            continue;
        }
        let (lv, rv) = (grp(body, left, 2).unwrap(), grp(body, right, 2).unwrap());
        let used = idents(&join_spaced(&[lv, rv]));
        if used.contains(a) || used.contains(b) {
            continue;
        }
        let whole = idents(&join_spaced(&[&body[hs(left)..he(left)], &body[hs(right)..he(right)]]));
        if whole.iter().any(|w| macros.contains(w)) {
            continue;
        }
        let left_end = ob + he(left);
        out.push(edit(source, &[(start, left_end, slice(source, mid, end).to_vec()), (mid, end, slice(source, start, left_end).to_vec())]));
    }
    // Permute a small, contiguous group together.
    let mut groups: Vec<Vec<&Vec<Option<usize>>>> = vec![];
    for hit in &hits {
        match groups.last_mut() {
            Some(g) if strip(slice(body, he(g[g.len() - 1]), hs(hit))).is_empty() => g.push(hit),
            _ => groups.push(vec![hit]),
        }
    }
    let mut clustered: Vec<Text> = vec![];
    for group in groups {
        let mut group = group;
        if group.len() > 4 {
            let score = |items: &[&Vec<Option<usize>>]| -> usize {
                items
                    .iter()
                    .filter(|h| {
                        let v = grp(body, h, 2).unwrap();
                        super::pattern_repairs::lstrip(v).first() == Some(&'&') || arrays.contains(strip(v))
                    })
                    .count()
            };
            let mut best = 0;
            for i in 0..=group.len() - 4 {
                if score(&group[i..i + 4]) > score(&group[best..best + 4]) {
                    best = i;
                }
            }
            group = group[best..best + 4].to_vec();
        }
        if !(3..=4).contains(&group.len()) {
            continue;
        }
        let start = ob + hs(group[0]);
        let names: Vec<Text> = group.iter().map(|h| grp(body, h, 1).unwrap().to_vec()).collect();
        let prefix = super::pattern_repairs::rstrip(slice(&part.clean, ob, start));
        let unique: BTreeSet<&Text> = names.iter().collect();
        if (!prefix.is_empty() && !";{}".contains(*prefix.last().unwrap())) || unique.len() != names.len() {
            continue;
        }
        if names.iter().any(|v| lookup(&declared, v).is_none_or(|d| d.end > start)) {
            continue;
        }
        let values: Vec<&[char]> = group.iter().map(|h| grp(body, h, 2).unwrap()).collect();
        let used = idents(&join_spaced(&values));
        if names.iter().any(|n| used.contains(n)) {
            continue;
        }
        let texts: Vec<&[char]> = group.iter().map(|h| &body[hs(h)..he(h)]).collect();
        if idents(&join_spaced(&texts)).iter().any(|w| macros.contains(w)) {
            continue;
        }
        for order in permutations(group.len()) {
            if order.iter().enumerate().all(|(i, &o)| i == o) {
                continue;
            }
            let edits: Vec<(usize, usize, Text)> = group
                .iter()
                .zip(&order)
                .map(|(a, &o)| (ob + hs(a), ob + he(a), slice(source, ob + hs(group[o]), ob + he(group[o])).to_vec()))
                .collect();
            clustered.push(edit(source, &edits));
        }
        break;
    }
    let tail: Vec<Text> = out[out.len().saturating_sub(6)..].to_vec();
    let mut all: Vec<Text> = vec![];
    for t in clustered.into_iter().chain(tail) {
        if !all.contains(&t) {
            all.push(t);
        }
    }
    all.truncate(24);
    all
}

/// `itertools.permutations(range(n))` in lexicographic order.
fn permutations(n: usize) -> Vec<Vec<usize>> {
    fn go(rest: &mut Vec<usize>, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if rest.is_empty() {
            out.push(cur.clone());
            return;
        }
        for i in 0..rest.len() {
            let x = rest.remove(i);
            cur.push(x);
            go(rest, cur, out);
            cur.pop();
            rest.insert(i, x);
        }
    }
    let mut out = vec![];
    go(&mut (0..n).collect(), &mut vec![], &mut out);
    out
}

/// `variants(source, name, header='')`; `Err(())`: a flow nested too deeply for the port.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some((part, _, macros)) = context(source, name, header) else { return Ok(vec![]) };
    let pointer_decls = declarations(&part);
    let mut all = pointer_decls.clone();
    all.extend(locals_for(&part));
    let declared = declared_of(&part, all);
    let values: Vec<Decl> = declared.iter().map(|(_, d)| d.clone()).collect();
    let flow = analyze_checked(source, name, Some(&values), false).map_err(|_| ())?;
    let dom = flow.as_ref().map(dominators).unwrap_or_default();
    let (array_names, array_atom) = array_atom(part.body());
    let _ = array_names;
    let assignment = cs(&format!(r"\s*({IDENT})\s*=\s*({NUMBER}|(?&)\s*{IDENT}|{array_atom})\s*"));
    let macro_names: BTreeSet<Text> = macros.iter().map(|m| m.0.clone()).collect();
    let body = part.body();
    let ob = part.opening + 1;
    let keywords = ["if", "while", "for", "switch", "sizeof"];
    let mut out: Vec<(String, Text)> = vec![];
    for hit in re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*\(\s*\(")).find_all(body) {
        let word = grp(body, &hit, 1).unwrap();
        if macro_names.contains(word) || keywords.iter().any(|k| cs(k) == word) {
            continue;
        }
        let call_start = ob + hit[0].unwrap();
        let inner = part.opening + hit[1].unwrap();
        let Some(end) = close_paren(&part.clean, inner) else { continue };
        let pieces: Vec<Text> = split_args(slice(&part.clean, inner + 1, end - 1)).iter().map(|&(a, b)| part.clean[inner + 1 + a..inner + 1 + b].to_vec()).collect();
        if !(3..=5).contains(&pieces.len()) || fullmatch(&[&cs(&format!(r"\s*{IDENT}\s*"))], 0, &pieces[pieces.len() - 1]).is_none() {
            continue;
        }
        let last = &pieces[pieces.len() - 1];
        let items: Vec<Option<(Text, Text)>> = pieces[..pieces.len() - 1]
            .iter()
            .map(|p| fullmatch(&[&assignment], 0, p).map(|m| (grp(p, &m, 1).unwrap().to_vec(), grp(p, &m, 2).unwrap().to_vec())))
            .collect();
        if items.iter().any(|i| i.is_none()) {
            continue;
        }
        let items: Vec<(Text, Text)> = items.into_iter().map(|i| i.unwrap()).collect();
        let names: BTreeSet<Text> = items.iter().map(|m| m.0.clone()).collect();
        if names.len() != items.len() || names.iter().any(|v| lookup(&declared, v).is_none_or(|d| d.end > call_start)) {
            continue;
        }
        let values_text = join_spaced(&items.iter().map(|m| &m.1[..]).collect::<Vec<_>>());
        if idents(&values_text).iter().any(|w| names.contains(w)) || idents(last).iter().any(|w| names.contains(w)) {
            continue;
        }
        let Some(call_open) = (call_start..inner).find(|&i| part.clean[i] == '(') else { continue };
        let Some(call_end) = close_paren(&part.clean, call_open) else { continue };
        if re(r"\s*;").match_at(slice_from(&part.clean, call_end), 0).is_none() {
            continue;
        }
        let rest = slice(&part.clean, end, call_end);
        let piece_refs: Vec<&[char]> = pieces.iter().map(|p| &p[..]).collect();
        let mut combined = join_spaced(&piece_refs);
        combined.extend_from_slice(rest);
        if idents(rest).iter().any(|w| names.contains(w))
            || idents(&combined).iter().any(|w| macro_names.contains(w))
            || re(&format!(r"\+\+|--|=(?!=)|\b{IDENT}\s*\(")).search(rest, 0).is_some()
        {
            continue;
        }
        let mut statements: Text = vec![];
        for (k, m) in items.iter().enumerate() {
            if k > 0 {
                statements.push('\n');
            }
            statements.extend_from_slice(&m.0);
            statements.extend_from_slice(&cs(" = "));
            statements.extend_from_slice(&m.1);
            statements.push(';');
        }
        statements.push('\n');
        let base = edit(source, &[(inner, end, last.clone()), (call_start, call_start, statements.clone())]);
        out.push((FAMILY.to_string(), base.clone()));
        // Delay a constant address until after the last reached call when the call dominates every use of that unescaped pointer.
        let call_index = flow.as_ref().and_then(|f| f.nodes.iter().position(|n| n.start <= ob + hit[2].unwrap() && ob + hit[2].unwrap() < n.end));
        if let (Some(flow), Some(call_index)) = (flow.as_ref(), call_index) {
            for decl in pointer_decls.iter().take(8) {
                let variable = decl.name(&part).to_vec();
                if names.contains(&variable) || macros.iter().any(|(_, _, mb)| idents(mb).contains(&variable)) {
                    continue;
                }
                let writes: Vec<usize> = (0..flow.nodes.len())
                    .filter(|&i| flow.nodes[i].defines.contains(&variable) && !(flow.nodes[i].start <= decl.start && decl.start < flow.nodes[i].end))
                    .collect();
                let uses: Vec<usize> = (0..flow.nodes.len()).filter(|&i| flow.nodes[i].uses.contains(&variable)).collect();
                let dominated = |i: usize, by: usize| dom.get(&i).is_some_and(|s| s.contains(&by));
                if writes.len() != 1 || !dominated(call_index, writes[0]) || uses.is_empty() {
                    continue;
                }
                let initial = &flow.nodes[writes[0]];
                let text = slice(&part.clean, initial.start, initial.end);
                if fullmatch(&[&cs(&format!(r"\s*{}\s*=\s*&\s*{IDENT}\s*;", e(&variable)))], 0, text).is_none() {
                    continue;
                }
                if uses.iter().any(|&i| !dominated(i, call_index)) {
                    continue;
                }
                let mut parents: std::collections::BTreeMap<usize, BTreeSet<usize>> = dom.keys().map(|&i| (i, BTreeSet::new())).collect();
                for &i in dom.keys() {
                    for child in &flow.nodes[i].successors {
                        if dom.contains_key(child) {
                            parents.get_mut(child).unwrap().insert(i);
                        }
                    }
                }
                let (mut current, mut anchor) = (call_index, call_start);
                let mut visited: BTreeSet<usize> = BTreeSet::new();
                while parents[&current].len() == 1 && !visited.contains(&current) && visited.len() < 16 {
                    visited.insert(current);
                    let previous = *parents[&current].iter().next().unwrap();
                    let node = &flow.nodes[previous];
                    if node.start <= initial.end || node.successors.len() != 1 {
                        break;
                    }
                    let nt = slice(&part.clean, node.start, node.end);
                    if fullmatch(&[&cs(&format!(r"\s*{IDENT}\s*=(?!=)[^;{{}}]+;"))], 0, nt).is_none() {
                        break;
                    }
                    if re(&format!(r"\b{IDENT}\s*\(")).search(nt, 0).is_some() {
                        break;
                    }
                    anchor = node.start;
                    current = previous;
                }
                if block_path(&part, initial.start) != block_path(&part, anchor) {
                    continue;
                }
                let found = re(&format!(r"(?&)\s*({IDENT})")).search(text, 0).unwrap();
                let operand = grp(text, &found, 1).unwrap();
                if re(&format!(r"\b{IDENT}\s+\**\s*{}\s*(?=[;=,\[])", e(operand))).search(slice(&part.clean, initial.end, anchor), 0).is_some() {
                    continue;
                }
                let mut moved_at: Text = slice(source, initial.start, initial.end).to_vec();
                moved_at.push('\n');
                moved_at.extend_from_slice(&statements);
                let moved = edit(source, &[(initial.start, initial.end, vec![]), (inner, end, last.clone()), (anchor, anchor, moved_at)]);
                out.push((FAMILY.to_string(), moved.clone()));
                out.extend(initialization_orders(&moved, name, header).into_iter().map(|c| (FAMILY.to_string(), c)));
                break;
            }
        }
        // One preceding pure pointer-address assignment may join this group across independent scalar arithmetic.
        let before = slice(&part.clean, ob, call_start);
        let priors = re(&format!(r"\b({IDENT})\s*=\s*((?&)\s*{IDENT})\s*;")).find_all(before);
        for prior in &priors[priors.len().saturating_sub(3)..] {
            let variable = grp(before, prior, 1).unwrap();
            if lookup(&declared, variable).is_none() || names.contains(variable) {
                continue;
            }
            let gap = slice_from(before, prior[1].unwrap());
            if re(&format!(r"[{{}}:]|\b(?:goto|if|while|for|do|return)\b|\+\+|--|\b{IDENT}\s*\(")).search(gap, 0).is_some() {
                continue;
            }
            if re(&format!(r"\b{}\b", e(variable))).search(gap, 0).is_some() || re(r"\[|->|\*\s*\(").search(gap, 0).is_some() {
                continue;
            }
            let start = ob + prior[0].unwrap();
            let assign = re(&format!(r"\b({IDENT})\s*=(?!=)[^;{{}}]+;"));
            let assignments = assign.find_all(gap);
            if !strip(&sub(&assign, &[], gap, 0)).is_empty() {
                continue;
            }
            if assignments.iter().any(|a| lookup(&declared, grp(gap, a, 1).unwrap()).is_none_or(|d| d.end > start)) {
                continue;
            }
            let prefix = super::pattern_repairs::rstrip(slice(&part.clean, ob, start));
            if !prefix.is_empty() && !";{}".contains(*prefix.last().unwrap()) {
                continue;
            }
            let mut pg = before[prior[0].unwrap()..prior[1].unwrap()].to_vec();
            pg.extend_from_slice(gap);
            if idents(&pg).iter().any(|w| macro_names.contains(w)) {
                continue;
            }
            if !idents(gap).iter().any(|w| names.contains(w)) && names.iter().all(|v| lookup(&declared, v).unwrap().end < start) {
                let lifted = edit(source, &[(start, start, statements.clone()), (inner, end, last.clone())]);
                out.push((FAMILY.to_string(), lifted.clone()));
                out.extend(initialization_orders(&lifted, name, header).into_iter().map(|c| (FAMILY.to_string(), c)));
            }
            // No access to the pointer's storage escapes (declarations() enforces it).
            let prior_end = ob + prior[1].unwrap();
            let mut put = statements.clone();
            put.extend_from_slice(slice(source, start, prior_end));
            put.push('\n');
            let moved = edit(source, &[(start, prior_end, vec![]), (inner, end, last.clone()), (call_start, call_start, put)]);
            out.push((FAMILY.to_string(), moved.clone()));
            out.extend(initialization_orders(&moved, name, header).into_iter().map(|c| (FAMILY.to_string(), c)));
            break;
        }
        out.extend(initialization_orders(&base, name, header).into_iter().map(|c| (FAMILY.to_string(), c)));
        if out.len() >= 48 {
            break;
        }
    }
    let mut unique: Vec<(String, Text)> = vec![];
    for item in out {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique.truncate(48);
    Ok(unique)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let _ = st;
    match name {
        "initializer_clusters.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                Err(()) => "ni".to_string(),
            })
        }
        _ => None,
    }
}
