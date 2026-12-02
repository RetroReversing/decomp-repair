//! loop_edge_repairs.py: small source repairs at proven loop entry, retry, and back edges.
//! Public Python-named functions: `sink_entry_initializer`, `reset_retry_counter`, `ordinary_backedge_read`,
//! `shared_remask`, `null_guard_constant`. Each answers `None` ("keep the Python") where Python's `integer` raises or a
//! literal does not fit an `i128`.
use super::compiler_phase_repairs::fresh;
use super::csource::sub;
use super::integer_repair_support::{edit, integer, IDENT, INTEGER, NUMBER};
use super::measured_control_repairs::automatic_integers;
use super::operand_lifetime_repairs::{escaped, in_scope, local, typed_locals, visible};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, slice_from, span};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;

const SINK: &str = "loop_guard_sink_initializer";
const RETRY: &str = "retry_edge_counter_reset";
const ORDINARY: &str = "ordinary_backedge_byte_read";
const CLAMP: &str = "shared_remask_clamp";
const GUARD_CONSTANT: &str = "null_guard_store_constant";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn t_of(s: &str) -> Text {
    s.chars().collect()
}

/// `_statement(part, pos)`.
fn statement(part: &super::integer_repair_support::View, pos: usize) -> bool {
    matches!(rstrip(slice(&part.clean, part.opening + 1, pos)).last(), None | Some(';') | Some('{') | Some('}'))
}

fn word_in(var: &[char], text: &[char]) -> bool {
    re(&format!(r"\b{}\b", st(var))).search(text, 0).is_some()
}

/// `sink_entry_initializer(source, name, header, steps)`.
pub fn sink_entry_initializer(source: &[char], name: &[char], header: &[char], steps: &BTreeSet<i128>) -> Option<Out> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    let init = re(&format!(r"(?:({INTEGER})\s+)?({IDENT})\s*=\s*0(?:[uU])?\s*;"));
    let declared = typed_locals(&part, INTEGER);
    let mut out = vec![];
    for hit in finditer(&init, clean, part.opening + 1, part.end - 1) {
        let var = group(clean, &hit, 2).to_vec();
        let vs = st(&var);
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let typ = hit[2].map(|_| group(clean, &hit, 1).to_vec());
        if !statement(&part, hs) || escaped(part.body(), &var) {
            continue;
        }
        if re(&format!(r"#\s*define\s+[^\n]*\b{vs}\b")).search(&context, 0).is_some() {
            continue;
        }
        if typ.is_none() {
            match local(&declared, &var) {
                Some((_, at)) if in_scope(&part, *at, hs) => {}
                _ => continue,
            }
        }
        if re(&format!(r"\b{INTEGER}\s+{vs}\b")).find_all(part.body()).len() > 1 {
            continue;
        }
        let guard_re = re(&format!(r"\s*(?:(?:{INTEGER})\s+{IDENT}\s*=\s*{IDENT}\s*;\s*)*if\s*\("));
        let guard = guard_re.match_at(slice(clean, he, part.end - 1), 0);
        let test_end = match &guard {
            Some(g) => close_paren(clean, he + g[1].unwrap() - 1),
            None => None,
        };
        let Some(test_end) = test_end else { continue };
        if word_in(&var, slice(clean, he, test_end)) {
            continue;
        }
        let brace = re(r"\s*\{").match_at(slice(clean, test_end, part.end), 0);
        let enter = brace.map(|b| test_end + b[1].unwrap() - 1);
        let end = enter.and_then(|e| close(clean, e, '{', '}'));
        let (Some(enter), Some(end)) = (enter, end) else { continue };
        if word_in(&var, slice(clean, end, part.end)) {
            continue;
        }
        let loop_re = re(&format!(r"((?:\s*{IDENT}\s*=\s*&?{IDENT}\s*;)*)\s*(do|for|while)\b"));
        let Some(lp) = loop_re.match_at(slice(clean, enter + 1, end - 1), 0) else { continue };
        let inner = slice(clean, enter + 1, end - 1);
        if word_in(&var, group(inner, &lp, 1)) {
            continue;
        }
        let loop_start = lp[4].unwrap();
        let inside = slice(clean, enter + 1 + loop_start, end - 1);
        let mut changes: BTreeSet<i128> = BTreeSet::new();
        for m in re(&format!(r"\b{vs}\s*\+=\s*({NUMBER})\s*;")).find_all(inside) {
            changes.insert(integer(group(inside, &m, 1))?);
        }
        if changes.intersection(steps).next().is_none()
            && !(steps.contains(&1) && re(&format!(r"\b{vs}\+\+")).search(inside, 0).is_some())
        {
            continue;
        }
        if re(r"\bgoto\b|[;{}]\s*\w+\s*:").search(inside, 0).is_some() {
            continue;
        }
        let at = enter + 1 + loop_start;
        let declaration = match &typ {
            Some(t) => t_of(&format!("{} {vs};", st(t))),
            None => vec![],
        };
        out.push((SINK.to_string(), edit(source, &[(hs, he, declaration), (at, at, t_of(&format!("{vs} = 0; ")))])));
        if out.len() == 2 {
            break;
        }
    }
    Some(out)
}

/// `reset_retry_counter(source, name, header, steps)`.
pub fn reset_retry_counter(source: &[char], name: &[char], header: &[char], steps: &BTreeSet<i128>) -> Option<Out> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    let locals = typed_locals(&part, INTEGER);
    let mut available = automatic_integers(&part, name);
    for (v, _) in &locals {
        if !escaped(part.body(), v) {
            available.insert(v.clone());
        }
    }
    let label = re(&format!(r"({IDENT})\s*:\s*({IDENT})\s*=\s*0\s*;\s*(({IDENT})\s*=\s*0\s*;)\s*do\s*\{{"));
    let mut out = vec![];
    for hit in finditer(&label, clean, part.opening + 1, part.end - 1) {
        let entry = group(clean, &hit, 1).to_vec();
        let offset = group(clean, &hit, 2).to_vec();
        let counter = group(clean, &hit, 4).to_vec();
        let (cs_, os, es) = (st(&counter), st(&offset), st(&entry));
        if counter == offset
            || !(available.contains(&counter) && available.contains(&offset))
            || re(&format!(
                r"\bvolatile\s+[^;{{}}\n]*\b(?:{cs_}|{os})\b|#\s*define\s+[^\n]*\b(?:{cs_}|{os})\b"
            ))
            .search(&context, 0)
            .is_some()
        {
            continue;
        }
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if [&counter, &offset].iter().any(|v| matches!(local(&locals, v), Some((_, at)) if !in_scope(&part, *at, hs))) {
            continue;
        }
        if re(&format!(r"\bgoto\s+{es}\s*;")).find_all(part.body()).len() != 1 {
            continue;
        }
        let Some(body_end) = close(clean, he - 1, '{', '}') else { continue };
        let body = slice(clean, he, body_end - 1);
        let mut loop_steps: BTreeSet<i128> = BTreeSet::new();
        for m in re(&format!(r"\b{os}\s*\+=\s*({NUMBER})\s*;")).find_all(body) {
            loop_steps.insert(integer(group(body, &m, 1))?);
        }
        if loop_steps.intersection(steps).next().is_none()
            || re(&format!(r"\b{cs_}\s*(?:\+\+|\+=\s*1\s*;)")).search(body, 0).is_none()
        {
            continue;
        }
        let tail = slice(clean, body_end, part.end - 1);
        let Some(retry) = re(&format!(r"\bif\s*\(\s*{cs_}\s*!=\s*{IDENT}\s*\)\s*(goto\s+{es}\s*;)")).search(tail, 0) else { continue };
        let (a, b) = span(&retry, 1);
        let (start, stop) = (body_end + a, body_end + b);
        let (rs, re_) = span(&hit, 3);
        out.push((
            RETRY.to_string(),
            edit(
                source,
                &[
                    (hs, hs, t_of(&format!("{cs_} = 0; "))),
                    (rs, re_, vec![]),
                    (start, stop, t_of(&format!("{{ {cs_} = 0; {} }}", st(slice(source, start, stop))))),
                ],
            ),
        ));
        if out.len() == 2 {
            break;
        }
    }
    Some(out)
}

fn read_pattern() -> String {
    // groups: 1 qual, 2 field, 3 type, 4 member
    format!(
        r"\*\(\s*(volatile\s+)(?:u8|unsigned\s+char)\s*\*\s*\)\s*&\s*(\(\(\s*({IDENT})\s*\*\s*\)\s*{IDENT}\s*\)\s*->\s*({IDENT}))"
    )
}

/// `ordinary_backedge_read(source, name, header)`.
pub fn ordinary_backedge_read(source: &[char], name: &[char], header: &[char]) -> Out {
    let Some((part, context)) = visible(source, name, header) else { return vec![] };
    let clean = &part.clean;
    let read = re(&read_pattern());
    // groups: 1 read, 2 qual, 3 field, 4 type, 5 member
    let tail_re = re(&format!(r"\b{IDENT}\s*=\s*({})\s*;\s*$", read_pattern()));
    let ws = re(r"\s+");
    let mut out = vec![];
    for lp in finditer(&re(r"\b(?:while\s*\([^;{}]*\)|for\s*\(\s*;\s*;\s*\)|do)\s*\{"), clean, part.opening + 1, part.end - 1) {
        let (ls, le) = (lp[0].unwrap(), lp[1].unwrap());
        let Some(end) = close(clean, le - 1, '{', '}') else { continue };
        let region = slice(clean, le, end - 1);
        let Some(tail) = tail_re.search(region, 0) else { continue };
        let want = sub(&ws, group(region, &tail, 3), &[]);
        if !finditer(&read, clean, part.opening + 1, ls).iter().any(|m| sub(&ws, group(clean, m, 2), &[]) == want) {
            continue;
        }
        let (ty, member) = (st(group(region, &tail, 4)), st(group(region, &tail, 5)));
        let mut declared = false;
        for record in re(r"\btypedef\s+struct(?:\s+\w+)?\s*\{").find_all(&context) {
            let rend = record[1].unwrap();
            let Some(close_record) = close(&context, rend - 1, '{', '}') else { continue };
            if re(&format!(r"\s*{ty}\s*;")).match_at(slice_from(&context, close_record), 0).is_some() {
                let fields = slice(&context, rend, close_record - 1);
                declared = re(&format!(r"(?:^|;)\s*(?:u8|unsigned\s+char)\s+{member}\s*;")).search(fields, 0).is_some();
                break;
            }
        }
        if declared {
            let (qs, qe) = span(&tail, 2);
            out.push((ORDINARY.to_string(), edit(source, &[(le + qs, le + qe, vec![])])));
            if out.len() == 2 {
                break;
            }
        }
    }
    out
}

/// `shared_remask(source, name, header, bounds)`; `bounds` is a set of `(low, high)` pairs.
pub fn shared_remask(source: &[char], name: &[char], header: &[char], bounds: &BTreeSet<(i128, i128)>) -> Option<Out> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    // groups: 1 key 2 lo 3 brace1 4 out 5 left 6 op 7 hi 8 brace2 9 right
    let shape = re(&format!(
        r"if\s*\(\s*({IDENT})\s*<\s*({NUMBER})\s*\)\s*(\{{)?\s*({IDENT})\s*=\s*({NUMBER})\s*;\s*(?(3)\}})\s*(?:else\s+)?if\s*\(\s*\1\s*(>=|>)\s*({NUMBER})\s*\)\s*(\{{)?\s*\4\s*=\s*({NUMBER})\s*;\s*(?(8)\}})\s*\1\s*=\s*\(\s*(?:u16|unsigned\s+short)\s*\)\s*\4\s*;"
    ));
    let types = typed_locals(&part, INTEGER);
    let mut out = vec![];
    for hit in finditer(&shape, clean, part.opening + 1, part.end - 1) {
        let g = |k: usize| group(clean, &hit, k);
        let low = integer(g(2))?;
        let high = integer(g(7))? + (g(6) == ['>'] as [char; 1]) as i128;
        let (key, dest) = (g(1).to_vec(), g(4).to_vec());
        if !bounds.contains(&(low, high)) || low >= high {
            continue;
        }
        if integer(g(5))? != low || integer(g(9))? != high - 1 || key == dest || !statement(&part, hit[0].unwrap()) {
            continue;
        }
        let hs = hit[0].unwrap();
        if ![&key, &dest].iter().all(|v| matches!(local(&types, v), Some((_, at)) if in_scope(&part, *at, hs)) && !escaped(part.body(), v)) {
            continue;
        }
        let (ks, ds) = (st(&key), st(&dest));
        if re(&format!(r"#\s*define\s+[^\n]*\b(?:{ks}|{ds})\b|volatile\s+[^;{{}}]*\b(?:{ks}|{ds})\b")).search(&context, 0).is_some() {
            continue;
        }
        let text = format!(
            "{ds} = {ks} < {} ? {} : {ks} {} {} ? {} : {ds}; {ks} = (unsigned short){ds};",
            st(g(2)),
            st(g(5)),
            st(g(6)),
            st(g(7)),
            st(g(9))
        );
        out.push((CLAMP.to_string(), edit(source, &[(hs, hit[1].unwrap(), t_of(&text))])));
        if out.len() == 2 {
            break;
        }
    }
    Some(out)
}

/// `null_guard_constant(source, name, header, evidence)`; `evidence` is a list of `(value, offsets)`.
pub fn null_guard_constant(source: &[char], name: &[char], header: &[char], evidence: &[(i128, BTreeSet<i128>)]) -> Option<Out> {
    let Some((part, _)) = visible(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut out = vec![];
    let guard_re = re(&format!(r"\bif\s*\(\s*({IDENT})\s*!=\s*(?:NULL|0)\s*\)\s*\{{"));
    let stores = re(&format!(
        r"\*\(\s*(?:s8|u8|signed\s+char|unsigned\s+char)\s*\*\s*\)\s*[^;={{}}]*?\+\s*({NUMBER})\s*\)+\s*=\s*({NUMBER})\s*;"
    ));
    for guard in finditer(&guard_re, clean, part.opening + 1, part.end - 1) {
        let (gs, ge) = (guard[0].unwrap(), guard[1].unwrap());
        if !statement(&part, gs) {
            continue;
        }
        let Some(stop) = close(clean, ge - 1, '{', '}') else { continue };
        if re(r"\s*else\b").match_at(slice_from(clean, stop), 0).is_some() {
            continue;
        }
        let body = slice(clean, ge, stop - 1);
        if re(r"\bgoto\b|(?:^|[;{}])\s*\w+\s*:").search(body, 0).is_some() {
            continue;
        }
        for (value, offsets) in evidence {
            let mut sites = vec![];
            let mut seen: BTreeSet<i128> = BTreeSet::new();
            for m in stores.find_all(body) {
                if integer(group(body, &m, 2))? == *value {
                    let off = integer(group(body, &m, 1))?;
                    if offsets.contains(&off) {
                        seen.insert(off);
                        sites.push(m);
                    }
                }
            }
            if seen.len() < 2 {
                continue;
            }
            let token = fresh(source, header, "repair_guard_byte");
            let ptr = st(group(clean, &guard, 1));
            let mut edits = vec![
                (gs, gs, t_of(&format!("{{ unsigned char {token}; "))),
                (span(&guard, 1).0, span(&guard, 1).1, t_of(&format!("({token} = {value}, {ptr})"))),
                (stop, stop, t_of(" }")),
            ];
            for m in &sites {
                let (a, b) = span(m, 2);
                edits.push((ge + a, ge + b, t_of(&token)));
            }
            out.push((GUARD_CONSTANT.to_string(), edit(source, &edits)));
            if out.len() == 2 {
                return Some(out);
            }
        }
    }
    Some(out)
}

fn set_of(a: &str) -> BTreeSet<i128> {
    super::fmt::items(a).into_iter().map(|x| x.parse().unwrap()).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let o = |v: Option<Out>| match v {
        None => "ni".to_string(),
        Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
    };
    match name {
        "loop_edge_repairs.sink_entry_initializer" => Some(o(sink_entry_initializer(&text(a[0]), &text(a[1]), &text(a[2]), &set_of(a[3])))),
        "loop_edge_repairs.reset_retry_counter" => Some(o(reset_retry_counter(&text(a[0]), &text(a[1]), &text(a[2]), &set_of(a[3])))),
        "loop_edge_repairs.ordinary_backedge_read" => Some(o(Some(ordinary_backedge_read(&text(a[0]), &text(a[1]), &text(a[2]))))),
        "loop_edge_repairs.shared_remask" => {
            let bounds: BTreeSet<(i128, i128)> = items(a[3]).into_iter().map(|p| { let q = items(p); (q[0].parse().unwrap(), q[1].parse().unwrap()) }).collect();
            Some(o(shared_remask(&text(a[0]), &text(a[1]), &text(a[2]), &bounds)))
        }
        "loop_edge_repairs.null_guard_constant" => {
            let ev: Vec<(i128, BTreeSet<i128>)> = items(a[3]).into_iter().map(|p| { let q = items(p); (q[0].parse().unwrap(), set_of(q[1])) }).collect();
            Some(o(null_guard_constant(&text(a[0]), &text(a[1]), &text(a[2]), &ev)))
        }
        _ => None,
    }
}
