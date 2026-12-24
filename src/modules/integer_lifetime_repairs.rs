//! integer_lifetime_repairs.py: bounded integer lifetime splits and non-overlapping merges for old register allocators.
//!
//! Public API (Python names kept): [`depth`], [`loop_ranges`], [`jump_crosses`], [`counter_reuse_variants`],
//! [`parameter_split_variants`], [`masked_phase_reuse`], [`variants`], plus [`strip_number_suffix`] (`re.sub(r'_\d+$', '', n)`).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`Err(TooDeep)`, answered `ni`).
//! Imports `phase_lifetime_repairs` (a cycle): `reaching` and `python_set_order` come from there.
use super::allocator_call_guards::dominators;
use super::guard_temp_sink_repairs;
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View, IDENT, INTEGER};
use super::local_flow::{analyze_checked, disjoint, TooDeep};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, slice_from, Edit};
use super::phase_lifetime_repairs::{python_set_order, reaching};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::{BTreeSet, HashMap};

type Text = Vec<char>;
type Variants = Vec<(&'static str, Text)>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn in_ranges(ranges: &[(usize, usize)], pos: usize) -> bool {
    ranges.iter().any(|&(a, b)| a <= pos && pos < b)
}

/// `re.sub(r'_\d+$', '', name)`: drop one trailing `_<digits>`.
pub fn strip_number_suffix(name: &[char]) -> &[char] {
    let mut end = name.len();
    while end > 0 && name[end - 1].is_ascii_digit() {
        end -= 1;
    }
    if end < name.len() && end > 0 && name[end - 1] == '_' {
        &name[..end - 1]
    } else {
        name
    }
}

/// `depth(text, end)`: `{` minus `}` in `text[:end]`.
pub fn depth(text: &[char], end: usize) -> i64 {
    let t = &text[..end.min(text.len())];
    t.iter().filter(|&&c| c == '{').count() as i64 - t.iter().filter(|&&c| c == '}').count() as i64
}

fn find_from(t: &[char], c: char, from: usize) -> Option<usize> {
    if from >= t.len() {
        return None;
    }
    t[from..].iter().position(|&x| x == c).map(|p| p + from)
}

/// `loop_ranges(part)`: `(start, end)` of each `for`/`while`/`do` statement.
pub fn loop_ranges(part: &View) -> Vec<(usize, usize)> {
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let mut ranges = vec![];
    for m in re(r"\b(for|while|do)\b").find_all(region) {
        let start = part.opening + m[0].unwrap();
        let after = part.opening + m[1].unwrap();
        let mut pos = if group(region, &m, 1) != ['d', 'o'] {
            match find_from(clean, '(', after) {
                Some(o) => close(clean, o, '(', ')'),
                None => None,
            }
        } else {
            Some(after)
        };
        let Some(p) = pos.as_mut() else { continue };
        while *p < part.end && *p < clean.len() && py_isspace(clean[*p]) {
            *p += 1;
        }
        let pos = *p;
        let end = if clean.get(pos) == Some(&'{') {
            close(clean, pos, '{', '}')
        } else {
            Some(find_from(clean, ';', pos).map_or(0, |i| i + 1))
        };
        if let Some(e) = end {
            if e > 0 && e > pos {
                ranges.push((start, e));
            }
        }
    }
    ranges
}

/// `(start, end)` of each loop a backward `goto` makes: from its label to the jump. A local mentioned in one may be read on
/// the next pass, so no textual order proves it dead there.
pub fn goto_loops(clean: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let region = slice(clean, from, to);
    let mut labels: HashMap<Text, usize> = HashMap::new();
    for m in re(&format!(r"(?<=[;{{}}:])\s*({IDENT})\s*:(?!:)")).find_all(region) {
        labels.insert(group(region, &m, 1).to_vec(), from + m[2].unwrap());
    }
    re(&format!(r"\bgoto\s+({IDENT})\s*;"))
        .find_all(region)
        .iter()
        .filter_map(|jump| labels.get(group(region, jump, 1)).filter(|&&at| at < from + jump[0].unwrap()).map(|&at| (at, from + jump[1].unwrap())))
        .collect()
}

/// `jump_crosses(part, start, end)`: a `goto` and its label are on different sides of `[start, end)`, or a target is missing.
pub fn jump_crosses(part: &View, start: usize, end: usize) -> bool {
    let clean = &part.clean;
    let mut labels: HashMap<Text, usize> = HashMap::new();
    for m in re(&format!(r"\b({IDENT})\s*:(?!:)")).find_all(clean) {
        labels.insert(group(clean, &m, 1).to_vec(), m[0].unwrap());
    }
    for jump in re(&format!(r"\bgoto\s+({IDENT})\s*;")).find_all(clean) {
        let Some(&target) = labels.get(group(clean, &jump, 1)) else { return true };
        let at = jump[0].unwrap();
        if (start <= at && at < end) != (start <= target && target < end) {
            return true;
        }
    }
    false
}

fn active_locals(part: &View) -> Vec<(Decl, Vec<(usize, usize)>)> {
    let level = depth(&part.clean, part.opening) + 1;
    locals_for(part)
        .into_iter()
        .filter(|d| depth(&part.clean, d.start) == level)
        .map(|d| {
            let r = refs(part, &d);
            (d, r)
        })
        .filter(|(_, r)| !r.is_empty())
        .collect()
}

/// `counter_reuse_variants(source, name)`: a temporary dead before a loop starts, renamed to the loop's own counter.
pub fn counter_reuse_variants(source: &[char], name: &[char]) -> Variants {
    let Some(part) = view(source, name) else { return vec![] };
    let loops = loop_ranges(&part);
    if loops.is_empty() {
        return vec![];
    }
    let active = active_locals(&part);
    let clean = &part.clean;
    let eq = re(r"\s*=(?!=)");
    let mut result: Variants = vec![];
    let repeated = goto_loops(clean, part.opening, part.end);
    for (ci, (counter, counter_refs)) in active.iter().enumerate() {
        let first = counter_refs[0];
        if eq.match_at(clean, first.1).is_none() || !in_ranges(&loops, first.0) {
            continue;
        }
        for (ti, (temp, temp_refs)) in active.iter().enumerate() {
            if ti == ci
                || temp.type_(&part) != counter.type_(&part)
                || temp_refs.last().unwrap().1 > first.0
                || temp_refs.iter().any(|&(s, _)| in_ranges(&loops, s) || in_ranges(&repeated, s))
                || jump_crosses(&part, temp_refs[0].0, first.0)
            {
                continue;
            }
            let edits: Vec<Edit> = temp_refs.iter().map(|&(s, e)| (s, e, counter.name(&part).to_vec())).collect();
            result.push(("merge_integer_lifetimes", edit(source, &edits)));
            if result.len() >= 4 {
                return result;
            }
        }
    }
    result
}

fn ends_member(text: &[char]) -> bool {
    let t = rstrip(text);
    t.ends_with(&['.']) || t.ends_with(&['-', '>'])
}

/// `parameter_split_variants(source, name, header='')`: separate an incoming scalar from a later, unconditional reassignment.
pub fn parameter_split_variants(source: &[char], name: &[char], header: &[char]) -> Variants {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = part.body();
    if re(r"\b(?:goto|for|while|do|asm|__asm__|setjmp|longjmp)\b").search(body, 0).is_some() {
        return vec![];
    }
    let signature = re(&format!(r"\b{}\s*\(([^()]*)\)\s*$", esc(name))).search(slice(clean, 0, part.opening), 0);
    let Some(signature) = signature else { return vec![] };
    let params: Text = group(clean, &signature, 1).to_vec();
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&both).iter().map(|m| group(&both, m, 1).to_vec()).collect();
    let used: BTreeSet<Text> = re(IDENT).find_all(body).iter().map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    if macros.intersection(&used).next().is_some() {
        return vec![];
    }
    let mut result: Variants = vec![];
    let fullmatch = re(&format!(r"\s*({INTEGER})\s+({IDENT})\s*\Z"));
    let eq = re(r"\s*=(?!=)");
    for parameter in params.split(|&c| c == ',') {
        let Some(m) = fullmatch.match_at(parameter, 0) else { continue };
        let (kind, variable) = (group(parameter, &m, 1).to_vec(), group(parameter, &m, 2).to_vec());
        let escaped = esc(&variable);
        if re(&format!(r"(?&)\s*\(*\s*{escaped}\b")).search(body, 0).is_some()
            || re(&format!(
                r"(?:^|[;{{}}])\s*(?:(?:const|volatile|register|static|struct)\s+)*{IDENT}\s+\**(?:{escaped}|{IDENT}\b[^;{{}}]*\b{escaped})\s*(?=[=;,\[])"
            ))
            .search(body, 0)
            .is_some()
        {
            continue;
        }
        let hits: Vec<(usize, usize)> = finditer(&re(&format!(r"\b{escaped}\b")), clean, part.opening + 1, part.end.saturating_sub(1))
            .iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(s, _)| !ends_member(slice(clean, 0, s)))
            .collect();
        let definitions: Vec<(usize, usize)> = hits.iter().copied().filter(|&(_, e)| eq.match_at(clean, e).is_some()).collect();
        if definitions.len() != 1 {
            continue;
        }
        let definition = definitions[0];
        let before_prefix = rstrip(slice(clean, part.opening + 1, definition.0));
        if !hits.iter().any(|&(s, _)| s < definition.0)
            || depth(clean, definition.0) != depth(clean, part.opening) + 1
            || !matches!(before_prefix.last(), Some(';') | Some('}'))
        {
            continue;
        }
        let assignment = re(r"\s*=(?!=)([^;{}]*);").match_at(clean, definition.1);
        let Some(assignment) = assignment else { continue };
        if re(&format!(r"\b{escaped}\b")).search(group(clean, &assignment, 1), 0).is_some() {
            continue;
        }
        // An unknown function-like macro could inspect the spelling of its argument.
        let after = slice(clean, definition.0, part.end.saturating_sub(1));
        if re(&format!(r"\b{IDENT}\s*\([^;{{}}]*\b{escaped}\b")).search(after, 0).is_some() {
            continue;
        }
        // A nested write or compound update before the split may affect the input phase.
        let before = slice(clean, part.opening + 1, definition.0);
        if re(&format!(r"(?:\+\+|--)\s*{escaped}\b|\b{escaped}\s*(?:[+*/%&|^\-]=|\+\+|--)")).search(before, 0).is_some() {
            continue;
        }
        let mut fresh = cs("__repair_");
        fresh.extend_from_slice(&variable);
        fresh.extend(cs("_local"));
        let mut haystack = header.to_vec();
        haystack.push('\n');
        haystack.extend_from_slice(clean);
        if re(&format!(r"\b{}\b", esc(&fresh))).search(&haystack, 0).is_some() {
            continue;
        }
        let mut insert = cs("\n    ");
        insert.extend_from_slice(&kind);
        insert.push(' ');
        insert.extend_from_slice(&fresh);
        insert.push(';');
        let mut edits: Vec<Edit> = vec![(part.opening + 1, part.opening + 1, insert)];
        edits.extend(hits.iter().filter(|&&(s, _)| s >= definition.0).map(|&(s, e)| (s, e, fresh.clone())));
        result.push(("split_integer_lifetime", edit(source, &edits)));
    }
    result.truncate(4);
    result
}

fn is_one(ty: &[char], names: &[&str]) -> bool {
    names.iter().any(|n| ty.iter().copied().eq(n.chars()))
}

/// `masked_phase_reuse(source, name)`: reuse a disjoint unsigned local for a signed phase read only through a small mask.
pub fn masked_phase_reuse(source: &[char], name: &[char]) -> Result<Variants, TooDeep> {
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let part = &flow.part;
    let clean = &part.clean;
    // `reachable` is a Python set: its iteration order is the order of the results.
    let (order, _) = flow.reachability();
    let order: Vec<usize> = if flow.entry.is_none() { vec![] } else { order };
    let reachable: BTreeSet<usize> = order.iter().copied().collect();
    let visiting = python_set_order(&order);
    let level = depth(clean, part.opening) + 1;
    let unsigned: Vec<&Decl> = flow.locals.iter().filter(|d| is_one(d.type_(part), &["u32", "unsigned int"]) && depth(clean, d.start) == level).collect();
    let signed: Vec<&Decl> = flow.locals.iter().filter(|d| is_one(d.type_(part), &["s32", "int", "signed int"]) && depth(clean, d.start) == level).collect();
    let mut out: Variants = vec![];
    for later in &signed {
        let variable = later.name(part).to_vec();
        let var_re = esc(&variable);
        let incoming = reaching(&flow, &variable, &reachable);
        let assign = re(&format!(r"\s*{var_re}\s*=(?!=)\s*{IDENT}\s*;\s*\Z"));
        let word = re(&format!(r"\b{var_re}\b"));
        let hit_re = re(&format!(r"(?<![\w.>]){var_re}\b"));
        let mask_re = re(r"\s*&\s*(0[xX][fF][fF]|255)\b");
        let close_re = re(r"\s*\)");
        for &index in &visiting {
            let node = &flow.nodes[index];
            let node_text = slice(clean, node.start, node.end);
            if assign.match_at(node_text, 0).is_none() || !node.defines.contains(&variable) || node.uses.contains(&variable) {
                continue;
            }
            let uses: Vec<usize> = visiting.iter().copied().filter(|&i| flow.nodes[i].uses.contains(&variable) && incoming[&i].contains(&(index as i64))).collect();
            let only = BTreeSet::from([index as i64]);
            if uses.is_empty() || uses.iter().any(|i| incoming[i] != only) {
                continue;
            }
            // (start, end, mask text or None)
            let mut edits: Vec<(usize, usize, Option<Text>)> =
                word.find_all(node_text).iter().map(|m| (node.start + m[0].unwrap(), node.start + m[1].unwrap(), None)).collect();
            let mut valid = true;
            for &i in &uses {
                let use_node = &flow.nodes[i];
                let text = slice(clean, use_node.start, use_node.end);
                let hits = hit_re.find_all(text);
                for hit in &hits {
                    let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
                    let mask = mask_re.match_at(text, he);
                    let ok = match &mask {
                        Some(m) => rstrip(slice(text, 0, hs)).ends_with(&['(']) && close_re.match_at(text, m[1].unwrap()).is_some(),
                        None => false,
                    };
                    if !ok {
                        valid = false;
                        break;
                    }
                    let m = mask.unwrap();
                    edits.push((use_node.start + hs, use_node.start + m[1].unwrap(), Some(group(text, &m, 1).to_vec())));
                }
                if hits.is_empty() {
                    valid = false;
                }
            }
            if !valid {
                continue;
            }
            for earlier in &unsigned {
                let hits = refs(part, earlier);
                if hits.is_empty() || hits.last().unwrap().1 >= node.start || !disjoint(&flow, earlier, later) {
                    continue;
                }
                let replacement = earlier.name(part);
                let changes: Vec<Edit> = edits
                    .iter()
                    .map(|(s, e, mask)| {
                        let text = match mask {
                            None => replacement.to_vec(),
                            Some(m) => {
                                let mut t = cs("(int)(");
                                t.extend_from_slice(replacement);
                                t.extend(cs(" & "));
                                t.extend_from_slice(m);
                                t.push(')');
                                t
                            }
                        };
                        (*s, *e, text)
                    })
                    .collect();
                out.push(("merge_integer_lifetimes", edit(source, &changes)));
            }
        }
    }
    // The phase merge may score worse alone: also offer its guarded sink as one child.
    let mut combined: Variants = vec![];
    for (_, parent) in &out {
        for (_, candidate) in guard_temp_sink_repairs::variants(parent, name) {
            combined.push(("merge_integer_lifetimes", candidate));
        }
    }
    let mut unique: Variants = vec![];
    for item in combined.into_iter().chain(out) {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique.truncate(16);
    Ok(unique)
}

fn dedupe(list: Variants) -> Variants {
    let mut unique: Variants = vec![];
    for item in list {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique
}

/// `variants(source, name, header='')`: `(family, new_source)` pairs.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Variants, TooDeep> {
    let mut result = lifetime_variants(source, name, header)?;
    result.extend(plain_shift_merges(source, name, header)?);
    Ok(dedupe(result))
}

/// A merged-away local whose last mention is an in-place shift or scale used as a value, `(v <<= k)`: the two lifetimes
/// only come apart cleanly with it written plain, `(v << k)`, so both edits are offered as one child.
fn plain_shift_merges(source: &[char], name: &[char], header: &[char]) -> Result<Variants, TooDeep> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let loops = loop_ranges(&part);
    let step = re(r"\(\s*([A-Za-z_]\w*)\s*(<<|\*)=(?=\s*[^;()=]+\))");
    let mut out: Variants = vec![];
    for m in finditer(&step, &part.clean, part.opening, part.end).iter().take(3) {
        let (at, stop) = (m[0].unwrap(), m[1].unwrap());
        let variable = group(&part.clean, m, 1).to_vec();
        let word = re(&format!(r"(?<![\w.>])\b{}\b", esc(&variable)));
        if in_ranges(&loops, at) || word.search(&part.clean[..part.end], stop).is_some() {
            continue;
        }
        let mut plain = source.to_vec();
        plain.remove(stop - 1);
        // the merge is this local's when it is renamed away, or takes over another's mentions
        let before = word.find_all(&part.clean[part.opening..part.end]).len();
        out.extend(lifetime_variants(&plain, name, header)?.into_iter().filter(|(family, child)| {
            *family == "merge_integer_lifetimes"
                && view(child, name).is_some_and(|p| {
                    let after = word.find_all(&p.clean[p.opening..p.end]).len();
                    after == 0 || after > before
                })
        }));
    }
    Ok(out)
}

fn lifetime_variants(source: &[char], name: &[char], header: &[char]) -> Result<Variants, TooDeep> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut loops = loop_ranges(&part);
    loops.extend(goto_loops(clean, part.opening, part.end));
    let active = active_locals(&part);
    let mut result: Variants = parameter_split_variants(source, name, header);
    result.extend(masked_phase_reuse(source, name)?);
    let eq = re(r"\s*=(?!=)");
    let definition_re = re(r"\s*=(?!=)([^;{}]*);");
    // Splitting an independent top-level definition preserves every evaluation and update in its segment.
    for (decl, hits) in &active {
        let variable = decl.name(&part);
        let word = re(&format!(r"\b{}\b", esc(variable)));
        let mut definitions: Vec<(usize, usize)> = vec![];
        for &(hs, he) in hits {
            let definition = definition_re.match_at(clean, he);
            let prefix = rstrip(slice(clean, part.opening + 1, hs));
            if let Some(d) = definition {
                if word.search(group(clean, &d, 1), 0).is_none()
                    && matches!(prefix.last(), Some(';') | Some('}'))
                    && depth(clean, hs) == depth(clean, decl.start)
                    && !in_ranges(&loops, hs)
                {
                    definitions.push((hs, he));
                }
            }
        }
        for index in 1..3usize {
            let Some(&definition) = definitions.get(index) else { break };
            let stop = if index + 1 < definitions.len() { definitions[index + 1].0 } else { part.end - 1 };
            if jump_crosses(&part, definition.0, stop) {
                continue;
            }
            let mut fresh = cs("__repair_");
            fresh.extend_from_slice(variable);
            fresh.push('_');
            fresh.extend(cs(&index.to_string()));
            if re(&format!(r"\b{}\b", esc(&fresh))).search(clean, 0).is_some() {
                continue;
            }
            let mut insert = cs("\n    ");
            insert.extend_from_slice(decl.type_(&part));
            insert.push(' ');
            insert.extend_from_slice(&fresh);
            insert.push(';');
            let mut edits: Vec<Edit> = vec![(decl.end, decl.end, insert)];
            edits.extend(hits.iter().filter(|&&(s, _)| definition.0 <= s && s < stop).map(|&(s, e)| (s, e, fresh.clone())));
            result.push(("split_integer_lifetime", edit(source, &edits)));
        }
        if result.len() >= 4 {
            break;
        }
    }
    // (not same_stem, distance, left, right)
    let mut pairs: Vec<(bool, usize, usize, usize)> = vec![];
    let keyword = re(r"\b(?:for|while|do|goto|case|default|break|continue)\b");
    for (li, (left, left_refs)) in active.iter().enumerate() {
        for (ri, (right, right_refs)) in active.iter().enumerate() {
            if left.type_(&part) != right.type_(&part) || left_refs.last().unwrap().1 >= right_refs[0].0 {
                continue;
            }
            let (start, end) = (left_refs[0].0, right_refs.last().unwrap().1);
            if keyword.search(slice(clean, start, end), 0).is_some() {
                continue;
            }
            if in_ranges(&loops, start) || in_ranges(&loops, right_refs[0].0) || jump_crosses(&part, start, end) {
                continue;
            }
            if eq.match_at(clean, right_refs[0].1).is_none() {
                continue;
            }
            // Scope crossings through if arms are fine; a declaration's scope and type stay unchanged.
            let same_stem = strip_number_suffix(left.name(&part)) == strip_number_suffix(right.name(&part));
            pairs.push((!same_stem, right_refs[0].0 - left_refs.last().unwrap().1, li, ri));
        }
    }
    pairs.sort_by_key(|p| (p.0, p.1));
    for &(_, _, li, ri) in pairs.iter().take(6) {
        let (left, _) = &active[li];
        let (right, right_refs) = &active[ri];
        let mut edits: Vec<Edit> = vec![(right.start, right.end, vec![])];
        edits.extend(right_refs.iter().map(|&(s, e)| (s, e, left.name(&part).to_vec())));
        result.push(("merge_integer_lifetimes", edit(source, &edits)));
    }
    result.extend(counter_reuse_variants(source, name));
    // A CFG can prove disjoint lifetimes even when loops/gotos prevent the textual shortcut.
    if let Some(flow) = analyze_checked(source, name, None, false)? {
        let safe: BTreeSet<Text> = flow.locals.iter().map(|d| d.name(&flow.part).to_vec()).collect();
        for (left, _) in &active {
            for (right, right_refs) in &active {
                let (ln, rn) = (left.name(&part), right.name(&part));
                if ln >= rn || !safe.contains(ln) || !safe.contains(rn) || left.type_(&part) != right.type_(&part) || !disjoint(&flow, left, right) {
                    continue;
                }
                let mut edits: Vec<Edit> = vec![(right.start, right.end, vec![])];
                edits.extend(right_refs.iter().map(|&(s, e)| (s, e, ln.to_vec())));
                let candidate = edit(source, &edits);
                if result.iter().all(|(_, t)| *t != candidate) {
                    result.push(("cfg_integer_lifetimes", candidate));
                }
                if result.iter().filter(|(f, _)| *f == "cfg_integer_lifetimes").count() >= 6 {
                    return Ok(dedupe(result));
                }
            }
        }
    }
    let _ = slice_from;
    Ok(dedupe(result))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    let out = |r: Result<Variants, TooDeep>| match r {
        Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        Err(_) => "ni".into(),
    };
    match (name, a.len()) {
        ("integer_lifetime_repairs.variants", 3) => Some(out(variants(&text(a[0]), &text(a[1]), &text(a[2])))),
        ("integer_lifetime_repairs.parameter_split_variants", 3) => {
            Some(out(Ok(parameter_split_variants(&text(a[0]), &text(a[1]), &text(a[2])))))
        }
        ("integer_lifetime_repairs.counter_reuse_variants", 2) => Some(out(Ok(counter_reuse_variants(&text(a[0]), &text(a[1]))))),
        ("integer_lifetime_repairs.masked_phase_reuse", 2) => Some(out(masked_phase_reuse(&text(a[0]), &text(a[1])))),
        ("integer_lifetime_repairs.depth", 2) => Some(i(depth(&text(a[0]), int(a[1]).max(0) as usize))),
        // Test wrappers over `view(source, name)`.
        ("integer_lifetime_repairs.loop_ranges", 2) => Some(match view(&text(a[0]), &text(a[1])) {
            None => "none".into(),
            Some(p) => list(&loop_ranges(&p), |(x, y)| tuple(&[x.to_string(), y.to_string()])),
        }),
        ("integer_lifetime_repairs.jump_crosses", 4) => Some(match view(&text(a[0]), &text(a[1])) {
            None => "none".into(),
            Some(p) => b(jump_crosses(&p, int(a[2]).max(0) as usize, int(a[3]).max(0) as usize)),
        }),
        _ => Some("ni".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locals_live_round_a_goto_loop_are_not_merged() {
        // m2c's loop: `carried` is read on every pass, so `fresh`, first written after it in the text, can't take its place.
        let source = cs("void f(s32 *o) {\n    s32 carried;\n    s32 fresh;\n    carried = o[0];\nloop_1:\n    if (o[1] < 9) {\n        o[1] = carried + 1;\n        fresh = o[2];\n        o[3] = fresh;\n        goto loop_1;\n    }\n}\n");
        let out = variants(&source, &cs("f"), &[]).ok().unwrap();
        assert!(out.iter().all(|(_, t)| t.iter().collect::<String>().contains("fresh = o[2]")), "{out:?}");
        let straight: Text = source.iter().collect::<String>().replace("loop_1:\n", "").replace("        goto loop_1;\n", "").chars().collect();
        let out = variants(&straight, &cs("f"), &[]).ok().unwrap();
        assert!(out.iter().any(|(_, t)| t.iter().collect::<String>().contains("carried = o[2]")), "{out:?}");
    }

    #[test]
    fn a_final_in_place_shift_is_written_plain_with_the_merge() {
        let source = cs("void f(s32 *o) {\n    s32 a;\n    s32 b;\n    a = o[0];\n    o[1] = (a <<= 16);\n    b = o[2];\n    o[3] = b;\n}\n");
        let out = variants(&source, &cs("f"), &[]).ok().unwrap();
        assert!(out.iter().any(|(_, t)| t.iter().collect::<String>().contains("(a << 16);\n    a = o[2];")), "{}", out.len());
    }
}
