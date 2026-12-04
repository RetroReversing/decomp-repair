//! reused_temp_split_repairs.py: one temporary the draft reuses for unrelated values, the later use renamed to a local of its own.
//! Public Python-named functions: `variants(source, name)`, `guarded_scope_variants(source, name)`; `Err(TooDeep)` where Python's
//! flow analysis nests past `local_flow::MAX_DEPTH` (answered `ni`).
use super::allocator_call_guards::dominators;
use super::integer_repair_support::{locals_for, view, Decl, View};
use super::line_scan::{apply, lines, mentions};
use super::local_flow::{analyze_checked, TooDeep};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, Edit};
use super::phase_lifetime_repairs::reaching;
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

pub const FAMILY: &str = "reused_temp_split";
pub const RESTORE_FAMILY: &str = "switch_temporary_restore";
pub const LIMIT: usize = 8;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn blank_text(t: &[char]) -> bool {
    t.iter().all(|&c| crate::scan::py_isspace(c))
}

fn rfind_nl(t: &[char], lo: usize, end: usize) -> isize {
    let (lo, end) = (lo.min(t.len()), end.min(t.len()));
    if lo >= end {
        return -1;
    }
    t[lo..end].iter().rposition(|&c| c == '\n').map_or(-1, |i| (i + lo) as isize)
}

/// `re.fullmatch(r'([A-Za-z_]\w*)_b[1-9]\d*_*', name)`: the original name when `name` is a generated split.
fn split_name(name: &[char]) -> Option<Text> {
    re(r"(?:([A-Za-z_]\w*)_b[1-9]\d*_*)\Z").match_at(name, 0).map(|m| group(name, &m, 1).to_vec())
}

fn restore_switch_writes(source: &[char], part: &View, decls: &[Decl]) -> Vec<(&'static str, Text)> {
    let clean = &part.clean;
    let mut by_name: Vec<(Text, &Decl)> = vec![];
    for d in decls {
        let n = d.name(part).to_vec();
        match by_name.iter_mut().find(|(k, _)| *k == n) {
            Some(slot) => slot.1 = d,
            None => by_name.push((n, d)),
        }
    }
    let mut switches: Vec<(usize, usize)> = vec![];
    for m in finditer(&re(r"\bswitch\s*\("), clean, part.opening, part.end) {
        let Some(condition_end) = close(clean, m[1].unwrap() - 1, '(', ')').filter(|&c| c != 0) else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice_from(clean, condition_end), 0) else { continue };
        let opening = condition_end + brace[1].unwrap() - 1;
        if let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) {
            switches.push((opening, end));
        }
    }
    let mut result = vec![];
    if switches.is_empty() {
        return result;
    }
    for (name, decl) in &by_name {
        let Some(base) = split_name(name) else { continue };
        let Some((_, original)) = by_name.iter().find(|(k, _)| *k == base) else { continue };
        if original.type_(part) != decl.type_(part) {
            continue;
        }
        let name_text = esc(name);
        let uses = finditer(&re(&format!(r"(?<![\w.>]){name_text}\b")), clean, decl.end, part.end);
        if uses.len() != 1 {
            continue;
        }
        let (us, ue) = (uses[0][0].unwrap(), uses[0][1].unwrap());
        let start = (rfind_nl(clean, 0, us) + 1) as usize;
        if !blank_text(slice(clean, start, us)) || re(r"\s*=(?!=)[^;{}]+;\s*break\s*;").match_at(slice_from(clean, ue), 0).is_none() {
            continue;
        }
        let Some(&(opening, end)) = switches.iter().filter(|&&(s, e)| s < us && us < e).last() else { continue };
        if original.start >= opening || decl.start >= opening {
            continue;
        }
        let base_text = esc(&base);
        let arm_write = re_m(&format!(r"^\s*{base_text}\s*=(?!=)[^;{{}}]+;\s*break\s*;"));
        if !(re(r"\b(?:case\b[^:]+|default)\s*:").search(slice(clean, opening, us), 0).is_some()
            && arm_write.search(slice(clean, opening, end), 0).is_some())
        {
            continue;
        }
        let other = re(&format!(r"(?<![\w.>]){base_text}\b"));
        let limited = &clean[..part.end.min(clean.len())];
        let Some(later) = (if end <= limited.len() { other.search(limited, end) } else { None }) else { continue };
        if re(r"\s*=(?!=)").match_at(slice_from(clean, later[1].unwrap()), 0).is_some() {
            continue;
        }
        let changes: Vec<Edit> = vec![(decl.start, decl.end, vec![]), (us, ue, base.clone())];
        result.push((RESTORE_FAMILY, apply(source, &changes)));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, TooDeep> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let decls = locals_for(&part);
    let body = lines(&part, source);
    let flow = analyze_checked(source, name, None, false)?;
    let reachable: BTreeSet<usize> = flow.as_ref().map_or(BTreeSet::new(), |f| dominators(f).keys().copied().collect());
    let mut out = restore_switch_writes(source, &part, &decls);
    let clean = &part.clean;
    let mut labels: Vec<(Text, usize)> = vec![];
    for l in finditer(&re_m(r"(?:^|[;{}:])\s*([A-Za-z_]\w*)\s*:(?!:)"), clean, part.opening, part.end) {
        let (n, at) = (group(clean, &l, 1).to_vec(), l[2].unwrap());
        match labels.iter_mut().find(|(k, _)| *k == n) {
            Some(slot) => slot.1 = at,
            None => labels.push((n, at)),
        }
    }
    let mut jumps: Vec<(usize, usize)> = vec![];
    for j in finditer(&re(r"\bgoto\s+([A-Za-z_]\w*)\s*;"), clean, part.opening, part.end) {
        if let Some((_, target)) = labels.iter().find(|(k, _)| k == group(clean, &j, 1)) {
            jumps.push((j[0].unwrap(), *target));
        }
    }
    if out.len() >= LIMIT {
        return Ok(out);
    }
    for decl in &decls {
        let local = decl.name(&part).to_vec();
        let local_text = esc(&local);
        let head = re(&format!(r"{local_text} = "));
        let sets: Vec<usize> = body
            .iter()
            .enumerate()
            .filter(|(_, l)| {
                let s = l.stripped();
                head.match_at(s, 0).is_some() && {
                    let eq = s.iter().position(|&c| c == '=').unwrap();
                    !mentions(&s[eq + 1..], &local)
                }
            })
            .map(|(i, _)| i)
            .collect();
        if sets.len() < 2 {
            continue;
        }
        let incoming: BTreeMap<usize, BTreeSet<i64>> = match &flow {
            Some(f) if f.names.contains(&local) => reaching(f, &local, &reachable),
            _ => BTreeMap::new(),
        };
        for k in 1..sets.len() {
            let end = if k + 1 < sets.len() { sets[k + 1] } else { body.len() };
            let mut fresh: Text = local.clone();
            fresh.extend(format!("_b{k}").chars());
            while re(&format!(r"\b{}\b", fresh.iter().collect::<String>())).search(clean, 0).is_some() {
                fresh.push('_');
            }
            let (start, stop) = (body[sets[k]].start, if end > sets[k] { body[end - 1].end } else { body[sets[k]].end });
            // An incoming goto can skip the write that initializes the new local; a jump to a label before the split still runs it.
            if jumps.iter().any(|&(jump, target)| start < target && target < stop && !(start <= jump && jump < stop)) {
                continue;
            }
            let Some(f) = &flow else { continue };
            if incoming.is_empty() {
                continue;
            }
            let split_defs: BTreeSet<i64> = reachable
                .iter()
                .filter(|&&i| f.nodes[i].defines.contains(&local) && start <= f.nodes[i].start && f.nodes[i].start < stop)
                .map(|&i| i as i64)
                .collect();
            if split_defs.is_empty() {
                continue;
            }
            let bad = reachable.iter().any(|&i| {
                let node = &f.nodes[i];
                if !node.uses.contains(&local) {
                    return false;
                }
                let inc = &incoming[&i];
                if start <= node.start && node.start < stop {
                    inc.is_empty() || !inc.is_subset(&split_defs)
                } else {
                    !inc.is_disjoint(&split_defs)
                }
            });
            if bad {
                continue;
            }
            let span = slice(clean, start, stop);
            let mut edits: Vec<Edit> = re(&format!(r"(?<![\w.>]){local_text}\b"))
                .find_all(span)
                .iter()
                .map(|m| (start + m[0].unwrap(), start + m[1].unwrap(), fresh.clone()))
                .collect();
            // A write with no renamed use can still feed a join after another arm.
            if edits.len() < 2 {
                continue;
            }
            let line = (rfind_nl(source, 0, decl.start) + 1) as usize;
            let indent: Text = source[line..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
            let mut text = cs("\n");
            text.extend(if indent.is_empty() { cs("  ") } else { indent });
            text.extend_from_slice(decl.type_(&part));
            text.push(' ');
            text.extend_from_slice(&fresh);
            text.push(';');
            edits.push((decl.end, decl.end, text));
            out.push((FAMILY, apply(source, &edits)));
            if out.len() >= LIMIT {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

/// `guarded_scope_variants(source, name)`: a safe lifetime split combined with a one-shot scope around its enclosing guard.
pub fn guarded_scope_variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, TooDeep> {
    let mut result: Vec<(&'static str, Text)> = vec![];
    for (family, candidate) in variants(source, name)? {
        if family != FAMILY {
            continue;
        }
        let Some(part) = view(&candidate, name) else { continue };
        if re(r"\b(?:goto|volatile|asm|__asm__|setjmp|longjmp)\b").search(part.body(), 0).is_some() {
            continue;
        }
        let clean = &part.clean;
        for decl in locals_for(&part) {
            let dname = decl.name(&part).to_vec();
            let Some(base) = split_name(&dname) else { continue };
            if super::pattern_repairs::find_text(source, &dname, 0).is_some() {
                continue;
            }
            let first = re(&format!(r"\b{}\s*=(?!=)", esc(&base))).search(part.body(), 0);
            let second = re(&format!(r"\b{}\s*=(?!=)", esc(&dname))).search(part.body(), 0);
            let (Some(first), Some(second)) = (first, second) else { continue };
            let first_pos = part.opening + 1 + first[0].unwrap();
            let second_pos = part.opening + 1 + second[0].unwrap();
            let region = slice(clean, part.opening + 1, part.end);
            for guard in re(r"\bif\s*\(").find_all(region) {
                let start = part.opening + 1 + guard[0].unwrap();
                let prefix = slice(clean, part.opening, start);
                let opens = prefix.iter().filter(|&&c| c == '{').count() as i64;
                let closes = prefix.iter().filter(|&&c| c == '}').count() as i64;
                if opens - closes != 1 {
                    continue;
                }
                let line_start = (rfind_nl(clean, part.opening, start) + 1) as usize;
                if !blank_text(slice(clean, line_start, start)) {
                    continue;
                }
                let Some(condition_end) = close(clean, part.opening + guard[1].unwrap(), '(', ')').filter(|&c| c != 0) else { continue };
                let Some(brace) = re(r"\s*\{").match_at(slice_from(clean, condition_end), 0) else { continue };
                let opening = condition_end + brace[1].unwrap() - 1;
                let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
                if !(opening < first_pos && first_pos < second_pos && second_pos < end)
                    || re(r"\s*else\b").match_at(slice_from(clean, end), 0).is_some()
                    || re(r"\b(?:break|continue|return)\b").search(slice(clean, opening, end), 0).is_some()
                {
                    continue;
                }
                // An opaque statement macro could expand to a break or continue; M2C_FIELD is the supported expression macro.
                let inner = slice(clean, opening, end);
                let calls = re(r"\b([A-Z_]\w*)\s*\(").find_all(inner);
                if calls.iter().any(|m| group(inner, m, 1) != cs("M2C_FIELD").as_slice()) {
                    continue;
                }
                let indent = slice(&candidate, line_start, start);
                let mut wrapped = cs("do {\n");
                wrapped.extend_from_slice(slice(&candidate, start, end));
                wrapped.push('\n');
                wrapped.extend_from_slice(indent);
                wrapped.extend(cs("} while (0);"));
                let mut text = slice(&candidate, 0, start).to_vec();
                text.extend(wrapped);
                text.extend_from_slice(slice_from(&candidate, end));
                result.push((FAMILY, text));
                break;
            }
        }
    }
    let mut unique: Vec<(&'static str, Text)> = vec![];
    for item in result {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique.truncate(8);
    Ok(unique)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if a.len() != 2 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    let (source, n) = (text(a[0]), text(a[1]));
    let out = |r: Result<Vec<(&'static str, Text)>, TooDeep>| match r {
        Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        Err(_) => "ni".into(),
    };
    match name {
        "reused_temp_split_repairs.variants" => Some(out(variants(&source, &n))),
        "reused_temp_split_repairs.guarded_scope_variants" => Some(out(guarded_scope_variants(&source, &n))),
        _ => Some("ni".into()),
    }
}
