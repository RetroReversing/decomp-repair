//! conditional_smoothing_gain.py: reuse the saved local holding either selected gain for a linked blend.
//! Public: [`variants`] `(source, name, rows, header)`, `rows` being `[marker, left, right]` triples.
//! Handed back (`None`, `ni`) where Python raises: a literal Python's `int` rejects (or beyond `i128`), a float literal Python's `float`
//! rejects, a row that is not three strings, and a function nested too deeply for the flow analysis.
use super::balanced_clamp_predicates::bits;
use super::clamp_return_local::field;
use super::integer_repair_support::{edit, integer, Decl, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::quadratic_sign_holder::{aliased, call_of, macros_of, prepare, witnesses};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Row = [Text; 3];
type Key = (i128, BTreeSet<Option<i128>>);

pub const FAMILY: &str = "saved_conditional_smoothing_gain";
pub const PAIRED_FAMILY: &str = "split_capture_and_conditional_gain";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";
const LITERAL: &str = r"\d+\.\d+[fF]";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `(high << 16) | low`; `None` where Python raises (or the constant is beyond 2^100).
fn join16(high: &[char], low: &[char]) -> Option<i128> {
    let (h, l) = (integer(high)?, integer(low)?);
    if !(0..1i128 << 100).contains(&h) || l < 0 {
        return None;
    }
    Some((h << 16) | l)
}

/// `_snapshot_witnesses(rows)`: `(callee, saved register, offset)`; `None` where Python raises.
fn snapshot_witnesses(rows: &[Row]) -> Option<BTreeSet<(Text, Text, i128)>> {
    let aligned: Vec<(&Text, &Text)> = rows.iter().filter(|r| !r[1].is_empty()).map(|r| (&r[1], &r[2])).collect();
    let mut witnessed = BTreeSet::new();
    let saved_return = format!(r"mov\.s ({SAVED}), \$f0");
    let load_p = format!(r"lwc1 (\$f\d+), ({NUMBER})\(\$\w+\)");
    for i in 0..aligned.len().saturating_sub(2) {
        let (call, compiled) = aligned[i];
        if call != compiled || !call.starts_with(&cs("jal ")) {
            continue;
        }
        let (left, right) = aligned[i + 2];
        let (Some(desired), Some(previous)) = (full(&saved_return, left), full(&saved_return, right)) else { continue };
        if group(left, &desired, 1) == group(right, &previous, 1) {
            continue;
        }
        let window = &aligned[(i + 3).min(aligned.len())..(i + 39).min(aligned.len())];
        for (n, (op, actual)) in window.iter().enumerate() {
            let Some(load) = full(&load_p, op) else { continue };
            if op != actual || group(op, &load, 1) != group(right, &previous, 1) {
                continue;
            }
            let mut store = cs("swc1 ");
            store.extend_from_slice(&op[5..]);
            if window[n + 1..].iter().any(|(a, b)| *a == &store && *b == &store) {
                witnessed.insert((call[4..].to_vec(), group(left, &desired, 1).to_vec(), integer(group(op, &load, 2))?));
            }
        }
    }
    Some(witnessed)
}

/// `_site_counts(rows)`; `None` where Python raises.
fn site_counts(rows: &[Row]) -> Option<BTreeMap<(i128, BTreeSet<i128>, Text), usize>> {
    let mut constants: BTreeMap<(Text, Text), Vec<(usize, i128)>> = BTreeMap::new();
    let mut measured: BTreeMap<(i128, BTreeSet<i128>, Text), usize> = BTreeMap::new();
    let load_p = format!(r"lwc1 (\$f\d+), ({NUMBER})\(\$\w+\)");
    let mul_p = format!(r"mul\.s (\$f\d+), \1, ({SAVED})");
    for at in 2..rows.len().saturating_sub(1) {
        let (left, right) = (&rows[at][1], &rows[at][2]);
        let (target, candidate) = (full(r"mtc1 \$at, (\$f\d+)", left), full(r"mtc1 \$at, (\$f\d+)", right));
        if let (Some(target), Some(candidate)) = (target, candidate) {
            if group(left, &target, 1) != group(right, &candidate, 1) {
                let high = full(&format!(r"lui \$at, ({NUMBER})"), &rows[at - 2][1]);
                let low = full(&format!(r"ori \$at, \$at, ({NUMBER})"), &rows[at - 1][1]);
                if let (Some(high), Some(low)) = (high, low) {
                    if rows[at - 2..at].iter().all(|r| r[1] == r[2]) {
                        let v = join16(group(&rows[at - 2][1], &high, 1), group(&rows[at - 1][1], &low, 1))?;
                        constants.entry((group(left, &target, 1).to_vec(), group(right, &candidate, 1).to_vec())).or_default().push((at, v));
                    }
                }
            }
        }
        let (mul, other_mul) = (full(&mul_p, left), full(r"mul\.s (\$f\d+), \1, (\$f\d+)", right));
        let (Some(mul), Some(other_mul)) = (mul, other_mul) else { continue };
        if group(left, &mul, 1) != group(right, &other_mul, 1) || group(left, &mul, 2) == group(right, &other_mul, 2) {
            continue;
        }
        let Some(load) = full(&load_p, &rows[at - 2][1]) else { continue };
        if [at - 2, at - 1, at + 1].iter().any(|&i| rows[i][1] != rows[i][2]) {
            continue;
        }
        let scratch = esc(group(left, &mul, 1));
        let lreg = esc(group(&rows[at - 2][1], &load, 1));
        if full(&format!(r"sub\.s {scratch}, \$f\d+, {lreg}"), &rows[at - 1][1]).is_none()
            || full(&format!(r"add\.s \$f\d+, {scratch}, {lreg}"), &rows[at + 1][1]).is_none()
        {
            continue;
        }
        let list = constants.get(&(group(left, &mul, 2).to_vec(), group(right, &other_mul, 2).to_vec())).cloned().unwrap_or_default();
        let pair: Vec<(usize, i128)> = list[list.len().saturating_sub(2)..].to_vec();
        if pair.len() == 2 && at - pair[0].0 <= 80 && pair[0].1 != pair[1].1 {
            let gains: BTreeSet<i128> = pair.iter().map(|p| p.1).collect();
            let off = integer(group(&rows[at - 2][1], &load, 2))?;
            *measured.entry((off, gains, group(left, &mul, 2).to_vec())).or_insert(0) += 1;
        }
    }
    Some(measured)
}

fn node_index(flow: &Flow, pos: usize) -> Option<usize> {
    flow.nodes.iter().position(|n| n.start <= pos && pos < n.end)
}

fn parents_of(flow: &Flow) -> Vec<Vec<usize>> {
    let mut parents: Vec<Vec<usize>> = vec![vec![]; flow.nodes.len()];
    for (index, node) in flow.nodes.iter().enumerate() {
        for &s in &node.successors {
            parents[s].push(index);
        }
    }
    parents
}

/// `_reaching_literal_writes(flow, parents, start, gain, writes)`: indexes into `writes`, ordered by start.
fn reaching_literal_writes(flow: &Flow, parents: &[Vec<usize>], start: usize, gain: &[char], writes: &[(usize, Caps)], clean: &[char]) -> Option<Vec<usize>> {
    let _ = clean;
    let mut pending: Vec<usize> = parents[start].clone();
    let mut visited: BTreeSet<usize> = BTreeSet::new();
    let mut reached: BTreeSet<usize> = BTreeSet::new();
    while let Some(at) = pending.pop() {
        if !visited.insert(at) {
            continue;
        }
        let node = &flow.nodes[at];
        if node.defines.contains(gain) {
            let matching: Vec<usize> = (0..writes.len()).filter(|&i| node.start <= writes[i].1[2].unwrap() && writes[i].1[2].unwrap() < node.end).collect();
            if matching.len() != 1 {
                return None;
            }
            reached.insert(matching[0]);
            continue;
        }
        if Some(at) == flow.entry || node.uses.contains(gain) || parents[at].is_empty() {
            return None;
        }
        pending.extend(parents[at].iter().copied());
    }
    if reached.len() != 2 {
        return None;
    }
    let mut out: Vec<usize> = reached.into_iter().collect();
    out.sort_by_key(|&i| writes[i].1[0].unwrap());
    Some(out)
}

fn feeds_only_blend(flow: &Flow, definitions: &[usize], blend: usize, gain: &[char]) -> bool {
    let mut pending: Vec<usize> = definitions.iter().flat_map(|&d| flow.nodes[d].successors.iter().copied()).collect();
    let mut visited: BTreeSet<usize> = BTreeSet::new();
    while let Some(at) = pending.pop() {
        if !visited.insert(at) {
            continue;
        }
        let node = &flow.nodes[at];
        if at == blend {
            continue;
        }
        if node.uses.contains(gain) {
            return false;
        }
        if !node.defines.contains(gain) {
            pending.extend(node.successors.iter().copied());
        }
    }
    true
}

struct Site {
    key: Key,
    /// the two literal writes (capture groups: 1 var, 2 literal)
    pair: Vec<Caps>,
    hit: Caps,
    segment: Text,
}

#[allow(clippy::too_many_arguments)]
fn blend_sites(
    part: &super::integer_repair_support::View, flow: &Flow, declarations: &[(Text, Decl)], macros: &BTreeSet<Text>, desired: &BTreeSet<Key>,
    parents: &[Vec<usize>],
) -> Option<Vec<Site>> {
    let c = &part.clean;
    let write_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({LITERAL})\s*;"));
    let all_writes: Vec<Caps> = finditer(&write_re, c, part.opening + 1, part.end);
    let source_re = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*(\*[^;={{}}\n]+)\s*;\s*{IDENT}\s*=\s*\(\(\s*{IDENT}\s*-\s*\1\s*\)\s*\*\s*({IDENT})\s*\)\s*\+\s*\1\s*;"
    ));
    let prefix = &c[..part.opening];
    let mut sites = vec![];
    for hit in finditer(&source_re, c, part.opening + 1, part.end) {
        let gain = group(c, &hit, 3).to_vec();
        let fld = field(group(c, &hit, 2), prefix)?;
        let gain_start = span(&hit, 3).0;
        let blend = node_index(flow, gain_start);
        let Some(blend_i) = blend else { continue };
        let Some(fld) = fld else { continue };
        if !flow.names.contains(&gain) || flow.nodes[blend_i].successors.iter().any(|&n| flow.nodes[n].live.contains(&gain)) {
            continue;
        }
        let Some((_, gdecl)) = declarations.iter().find(|(k, _)| *k == gain) else { continue };
        if !in_scope(part, gdecl.start, gain_start) {
            continue;
        }
        let writes: Vec<(usize, Caps)> = all_writes.iter().filter(|w| group(c, w, 1) == gain.as_slice()).cloned().enumerate().collect();
        let Some(pair_idx) = reaching_literal_writes(flow, parents, blend_i, &gain, &writes, c) else { continue };
        let pair: Vec<Caps> = pair_idx.iter().map(|&i| writes[i].1.clone()).collect();
        if pair.iter().any(|m| m[1].unwrap() > hit[0].unwrap()) {
            continue;
        }
        let definitions: Vec<Option<usize>> = pair.iter().map(|m| node_index(flow, span(m, 1).0)).collect();
        if definitions.iter().any(|d| d.is_none()) {
            continue;
        }
        let defs: Vec<usize> = definitions.into_iter().map(|d| d.unwrap()).collect();
        if !feeds_only_blend(flow, &defs, blend_i, &gain) {
            continue;
        }
        let segment = slice(c, pair[0][0].unwrap(), hit[1].unwrap()).to_vec();
        if re_m(r"\b(?:goto|case|default)\b|^[ \t]*[A-Za-z_]\w*\s*:").search(&segment, 0).is_some() {
            continue;
        }
        let mut gains: BTreeSet<Option<i128>> = BTreeSet::new();
        for m in &pair {
            gains.insert(bits(group(c, m, 2))?);
        }
        let key: Key = (fld.1, gains);
        let words: BTreeSet<Text> = re(IDENT).find_all(&segment).iter().map(|m| group(&segment, m, 0).to_vec()).collect();
        let n = re(&format!(r"\b{}\b", esc(&gain))).find_all(&segment).len();
        if desired.contains(&key) && macros.is_disjoint(&words) && n == 3 {
            sites.push(Site { key, pair, hit: hit.clone(), segment });
        }
    }
    Some(sites)
}

fn only_capture_reaches(flow: &Flow, parents: &[Vec<usize>], entry: usize, origin: usize, old: &[char], holder: &[char]) -> bool {
    let mut pending: Vec<usize> = parents[entry].clone();
    let mut visited: BTreeSet<usize> = BTreeSet::new();
    while let Some(at) = pending.pop() {
        if !visited.insert(at) {
            continue;
        }
        if at == origin {
            continue;
        }
        let node = &flow.nodes[at];
        if node.defines.contains(old) || node.defines.contains(holder) || parents[at].is_empty() || Some(at) == flow.entry {
            return false;
        }
        pending.extend(parents[at].iter().copied());
    }
    visited.contains(&origin)
}

type Change = (usize, usize, Text);

/// `_capture_companions(...)`: the two edits, or none; `None` where Python raises.
#[allow(clippy::too_many_arguments)]
fn capture_companions(
    part: &super::integer_repair_support::View, flow: &Flow, declarations: &[(Text, Decl)], macros: &BTreeSet<Text>, parents: &[Vec<usize>], old: &[char],
    gain: &[char], position: usize, register: &[char], witnesses: &BTreeSet<(Text, Text, i128)>,
) -> Option<Vec<Change>> {
    let c = &part.clean;
    let prefix = &c[..part.opening];
    let capture_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({IDENT})\(\s*{IDENT}\s*\)\s*;"));
    let scaled_re = re_m(&format!(r"^[ \t]*{IDENT}\s*=\s*({IDENT})\s*\*\s*{LITERAL}\s*;"));
    let snapshot_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*(\*[^;={{}}\n]+)\s*;"));
    let restore_re = re_m(&format!(r"^[ \t]*(\*[^;={{}}\n]+)\s*=\s*({IDENT})\s*;"));
    let mut choices: Vec<Vec<Change>> = vec![];
    for capture in finditer(&capture_re, c, part.opening + 1, position) {
        if group(c, &capture, 1) != old {
            continue;
        }
        let ce = capture[1].unwrap();
        let hit = finditer(&scaled_re, c, ce, position).into_iter().find(|m| group(c, m, 1) == old);
        let Some(hit) = hit else { continue };
        if hit[0].unwrap() - ce > 2200 {
            continue;
        }
        let span_text = slice(c, capture[0].unwrap(), hit[1].unwrap());
        let words: BTreeSet<Text> = re(IDENT).find_all(span_text).iter().map(|m| group(span_text, m, 0).to_vec()).collect();
        if re(&format!(r"\b{}\b", esc(old))).find_all(span_text).len() != 2 || !macros.is_disjoint(&words) {
            continue;
        }
        let (cl, hl) = (span(&capture, 1).0, span(&hit, 1).0);
        let (definition, scaled) = (node_index(flow, cl), node_index(flow, hl));
        let (Some(definition), Some(scaled)) = (definition, scaled) else { continue };
        if !flow.nodes[definition].defines.contains(old)
            || !flow.nodes[scaled].uses.contains(old)
            || flow.nodes[scaled].successors.iter().any(|&n| flow.nodes[n].live.contains(old))
            || !feeds_only_blend(flow, &[definition], scaled, old)
        {
            continue;
        }
        let mut restores: BTreeSet<(Text, Option<(Text, i128)>)> = BTreeSet::new();
        for m in finditer(&restore_re, c, ce, hit[0].unwrap()) {
            restores.insert((group(c, &m, 2).to_vec(), field(group(c, &m, 1), prefix)?));
        }
        for snapshot in finditer(&snapshot_re, c, ce, hit[0].unwrap()) {
            let holder = group(c, &snapshot, 1).to_vec();
            let fld = field(group(c, &snapshot, 2), prefix)?;
            let Some(fld) = fld else { continue };
            if !restores.contains(&(holder.clone(), Some(fld.clone()))) || holder == old || holder == gain {
                continue;
            }
            let callee = group(c, &capture, 2).to_vec();
            if !witnesses.contains(&(callee, register.to_vec(), fld.1)) || !flow.names.contains(&holder) || macros.contains(&holder) {
                continue;
            }
            let Some((_, hdecl)) = declarations.iter().find(|(k, _)| *k == holder) else { continue };
            if !in_scope(part, hdecl.start, cl) || !in_scope(part, hdecl.start, hl) || !flow.dead(&holder, cl) {
                continue;
            }
            if !only_capture_reaches(flow, parents, scaled, definition, old, &holder) {
                continue;
            }
            choices.push(vec![(span(&capture, 1).0, span(&capture, 1).1, holder.clone()), (span(&hit, 1).0, span(&hit, 1).1, holder.clone())]);
        }
    }
    let mut distinct: Vec<Vec<Change>> = vec![];
    for ch in choices {
        if !distinct.contains(&ch) {
            distinct.push(ch);
        }
    }
    Some(if distinct.len() == 1 { distinct.remove(0) } else { vec![] })
}

fn combinations(n: usize, size: usize) -> Vec<Vec<usize>> {
    let mut out = vec![];
    if size > n {
        return out;
    }
    let mut idx: Vec<usize> = (0..size).collect();
    loop {
        out.push(idx.clone());
        let mut i = size;
        loop {
            if i == 0 {
                return out;
            }
            i -= 1;
            if idx[i] != i + n - size {
                break;
            }
            if i == 0 {
                return out;
            }
        }
        idx[i] += 1;
        for j in i + 1..size {
            idx[j] = idx[j - 1] + 1;
        }
    }
}

/// `variants(source, name, rows, *, header='')`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Option<Vec<(String, Text)>> {
    let measured = site_counts(rows)?;
    let total: usize = measured.values().sum();
    let vis = if (1..=4).contains(&total) { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if aliased(&context) {
        return Some(vec![]);
    }
    let (_, donors, _) = witnesses(rows)?;
    if donors.is_empty() {
        return Some(vec![]);
    }
    let available = typed_locals(&part, r"(?:f32|float)");
    let Some((declarations, flow)) = prepare(&part, &available)? else { return Some(vec![]) };
    let macros = macros_of(&context);
    let parents = parents_of(&flow);
    let wanted_keys: BTreeSet<Key> = measured.keys().map(|k| (k.0, k.1.iter().map(|b| Some(*b)).collect())).collect();
    let sites = blend_sites(&part, &flow, &declarations, &macros, &wanted_keys, &parents)?;
    let snapshots = if sites.is_empty() { BTreeSet::new() } else { snapshot_witnesses(rows)? };
    let c = &part.clean;
    let mut proposals: Vec<(String, Text)> = vec![];
    let donor_re = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*({IDENT})\(\s*{IDENT}\s*,\s*({NUMBER})\s*,\s*({NUMBER})\s*\)\s*\*\s*({LITERAL})\s*;"
    ));
    for donor in finditer(&donor_re, c, part.opening + 1, part.end) {
        let holder = group(c, &donor, 1).to_vec();
        let whole = slice(c, donor[0].unwrap(), donor[1].unwrap());
        let words: BTreeSet<Text> = re(IDENT).find_all(whole).iter().map(|m| group(whole, m, 0).to_vec()).collect();
        if !flow.names.contains(&holder) {
            continue;
        }
        let held_type = local(&available, &holder)?.0.clone();
        if macros.contains(&held_type) || !macros.is_disjoint(&words) {
            continue;
        }
        let mine = call_of(c, &donor, 2)?;
        let gain_bits = bits(group(c, &donor, 5))?;
        let mut registers: BTreeSet<Text> = BTreeSet::new();
        for d in &donors {
            if (d.0.clone(), d.1, d.2) == mine && gain_bits == Some(d.3) {
                registers.insert(d.4.clone());
            }
        }
        for register in &registers {
            let wanted: BTreeMap<Key, usize> =
                measured.iter().filter(|(k, _)| k.2 == *register).map(|(k, v)| ((k.0, k.1.iter().map(|b| Some(*b)).collect::<BTreeSet<_>>()), *v)).collect();
            if wanted.is_empty() {
                continue;
            }
            let holder_start = declarations.iter().find(|(k, _)| *k == holder)?.1.start;
            let mut eligible: Vec<(Key, Vec<(usize, usize)>)> = vec![];
            for site in &sites {
                let gain = group(c, &site.hit, 3);
                let gtype = local(&available, gain)?.0.clone();
                let hs = span(&site.hit, 3).0;
                if !wanted.contains_key(&site.key)
                    || macros.contains(&gtype)
                    || re(&format!(r"\b{}\b", esc(&holder))).search(&site.segment, 0).is_some()
                    || !in_scope(&part, holder_start, hs)
                    || site.pair.iter().any(|m| !in_scope(&part, holder_start, span(m, 1).0) || !flow.dead(&holder, span(m, 1).0))
                {
                    continue;
                }
                let mut changes: Vec<(usize, usize)> = site.pair.iter().map(|m| span(m, 1)).collect();
                changes.push(span(&site.hit, 3));
                eligible.push((site.key.clone(), changes.clone()));
                if !snapshots.is_empty() {
                    let capture = capture_companions(&part, &flow, &declarations, &macros, &parents, gain, &holder, span(&site.pair[0], 1).0, register, &snapshots)?;
                    if !capture.is_empty() {
                        let mut edits: Vec<Edit> = capture;
                        edits.extend(changes.iter().map(|&(a, b)| (a, b, holder.clone())));
                        let entry = (PAIRED_FAMILY.to_string(), edit(source, &edits));
                        if !proposals.contains(&entry) {
                            proposals.push(entry);
                            if proposals.len() == 4 {
                                return Some(proposals);
                            }
                        }
                    }
                }
            }
            let count: usize = wanted.values().sum();
            if eligible.len() > count + 2 {
                continue;
            }
            let mut size = count;
            let floor = std::cmp::max(1, count.saturating_sub(1));
            while size >= floor && size > 0 {
                for group_idx in combinations(eligible.len(), size) {
                    let group_items: Vec<&(Key, Vec<(usize, usize)>)> = group_idx.iter().map(|&i| &eligible[i]).collect();
                    let mut totals: BTreeMap<&Key, usize> = BTreeMap::new();
                    for (k, _) in &group_items {
                        *totals.entry(k).or_insert(0) += 1;
                    }
                    if totals.iter().any(|(k, &total)| total > wanted[*k]) {
                        continue;
                    }
                    let mut ranges: Vec<(usize, usize)> =
                        group_items.iter().map(|(_, items)| (items.iter().map(|x| x.0).min().unwrap(), items.iter().map(|x| x.1).max().unwrap())).collect();
                    ranges.sort();
                    if ranges.windows(2).any(|w| w[0].1 > w[1].0) {
                        continue;
                    }
                    let edits: Vec<Edit> = group_items.iter().flat_map(|(_, items)| items.iter().map(|&(a, b)| (a, b, holder.clone()))).collect();
                    let entry = (FAMILY.to_string(), edit(source, &edits));
                    if !proposals.contains(&entry) {
                        proposals.push(entry);
                    }
                    if proposals.len() == 4 {
                        return Some(proposals);
                    }
                }
                size -= 1;
            }
        }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::balanced_sign_field_clamp::rows_of;
    use super::fmt::{list, s as fs, text, tuple};
    if name != "conditional_smoothing_gain.variants" {
        return None;
    }
    if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    let Some(rows) = rows_of(a[2]) else { return Some("ni".into()) };
    let header = if a.len() == 4 { text(a[3]) } else { vec![] };
    Some(match variants(&text(a[0]), &text(a[1]), &rows, &header) {
        None => "ni".into(),
        Some(v) => list(&v, |(f, x)| tuple(&[fs(&f.chars().collect::<Vec<_>>()), fs(x)])),
    })
}
