//! adjacent_store_swap.py: two adjacent final stores of locals to unrelated globals or fields, written in the other
//! order. Complete; `variants` answers `ni` where Python raises (an offset `int()` that overflows 128 bits, or the
//! statement scanner refusing its range).
use super::arm_block_support::statements;
use super::hand_found_support::{fields, instructions, memory, simple, store_target, Field, STORES};
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re};
use super::wave3_m_util::{fullmatch, strip};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "adjacent_store_swap";
const LIMIT: usize = 4;

#[derive(Clone, PartialEq, Eq, Debug)]
enum Key {
    Sym(Text),
    Off(i128),
}

fn fm(p: &str, t: &[char]) -> bool {
    fullmatch(&[&cs(p)], 0, t).is_some()
}

/// `evidence(asm)`: the last store of a register to each global symbol or field offset in the target.
fn evidence(asm: &[char]) -> Result<Vec<(Key, (usize, Text))>, ()> {
    let mut found: Vec<(Key, (usize, Text))> = vec![];
    let reloc = re(&format!(
        r"%lo\(\s*({IDENT})\s*(?:\+\s*({NUMBER}))?[^)]*\)\((\$\w+)\)"
    ));
    let mut put = |k: Key, v: (usize, Text)| {
        if let Some(e) = found.iter_mut().find(|e| e.0 == k) { e.1 = v } else { found.push((k, v)) }
    };
    for (index, (op, args)) in instructions(asm).into_iter().enumerate() {
        let op: String = op.iter().collect();
        if !STORES.contains(&op.as_str()) || args.len() != 2 { continue; }
        let a0: String = args[0].iter().collect();
        if a0 == "$zero" || a0 == "$at" || fm(r"\$f(?:[vats]?\d+)", &args[0]) { continue; }
        if let Some(m) = reloc.search(&args[1], 0) {
            put(Key::Sym(group(&args[1], &m, 1).to_vec()), (index, args[0].clone()));
        } else if let Some((off, base)) = memory(&args[1])? {
            if base != cs("$sp") {
                put(Key::Off(off), (index, args[0].clone()));
            }
        }
    }
    Ok(found)
}

fn key_of(lvalue: &[char]) -> Result<Option<(Key, Option<Field>)>, ()> {
    let lvalue = strip(lvalue);
    if fm(IDENT, lvalue) {
        return Ok(Some((Key::Sym(lvalue.to_vec()), None)));
    }
    let found = fields(lvalue, 0, None)?;
    if let Some(f) = found.first() {
        if f.start == 0 && f.end == lvalue.len() {
            return Ok(Some((Key::Off(f.offset), Some(f.clone()))));
        }
    }
    Ok(None)
}

fn number(register: &[char]) -> i64 {
    if register == cs("$fp").as_slice() { 30 } else { register[2..].iter().collect::<String>().parse().unwrap() }
}

/// `variants(source, name, header='', arch='mips', asm='')`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], _header: &[char], arch: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    if arch != cs("mips").as_slice() { return Some(vec![]); }
    let seen = evidence(asm).ok()?;
    let part = if seen.len() >= 2 { view(source, name) } else { None };
    let Some(part) = part else { return Some(vec![]) };
    let clean = &part.clean;
    let mut spans = statements(clean, part.opening as isize + 1, part.end as isize - 1)?;
    let ret = re(r"\s*return\b");
    while let Some(&(a, b)) = spans.last() {
        if ret.match_at(&clean[a..b], 0).is_some() { spans.pop(); } else { break; }
    }
    let mut run: Vec<(usize, usize, Key, Option<Field>, Text)> = vec![];
    for &(a, b) in spans.iter().rev() {
        let text = &clean[a..b];
        let stored = if simple(text) { store_target(text) } else { None };
        let keyed = match &stored { Some(s) => key_of(&s.0).ok()?, None => None };
        let Some((key, field)) = keyed else { break };
        let value = strip(&stored.as_ref().unwrap().1).to_vec();
        if !fm(IDENT, &value) { break; }
        run.push((a, b, key, field, value));
    }
    run.reverse();
    let mut children: Vec<Text> = vec![];
    let _ = finditer; // (shared helper import kept for parity with the Python's `re` use)
    for pair in run.windows(2) {
        let (left, right) = (&pair[0], &pair[1]);
        if left.2 == right.2 || left.4 == right.4 { continue; }
        if let (Some(lf), Some(rf)) = (&left.3, &right.3) {
            if lf.base != rf.base || lf.overlaps(rf) { continue; }
        }
        if left.3.is_some() != right.3.is_some() { continue; }
        let (Some(l), Some(r)) = (seen.iter().find(|e| e.0 == left.2), seen.iter().find(|e| e.0 == right.2)) else { continue };
        let ((first, a), (second, b)) = (&l.1, &r.1);
        if a == b { continue; }
        let reordered = first > second;
        let saved = |x: &Text| fm(r"\$(?:s[0-7]|fp)", x);
        let exchanged = saved(a) && saved(b) && number(a) > number(b);
        if !(reordered || exchanged) { continue; }
        let text_a = &source[left.0..left.1];
        let text_b = &source[right.0..right.1];
        let gap = &source[left.1..right.0];
        let mut rep = text_b.to_vec();
        rep.extend_from_slice(gap);
        rep.extend_from_slice(text_a);
        let t = edit(source, &[(left.0, right.1, rep)]);
        if !children.contains(&t) { children.push(t); }
    }
    Some(children.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "adjacent_store_swap.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &text(a[4])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
