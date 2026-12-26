//! Rust-only repair: a run of stores through one typed record pointer, written in the order the target stores them.
//!
//! ```text
//! r->x = 1;                 sw $v0, 0xC($s0)          r->y = v + 1;
//! r->in.a = v;              sw $a1, 0x4($s0)          r->in.a = v;
//! r->in.b = 2;              sw $v1, 0x0($s0)    ->    r->x = 1;
//! r->y = v + 1;             sw $v0, 0x8($s0)          r->in.b = 2;
//! ```
//!
//! A set-up function fills a record member by member, and GCC emits the stores close to the order of the statements,
//! so a typed rewrite that lists the members in the record's order is far from a target that stored them in another.
//! The statement slides do not move these lines: their effects refuse a member of a nested struct through a pointer
//! (`r->in.a`). Here each store's place in the record comes from the struct layout (`field_offsets::Layouts`, one level
//! of nesting), and the order from the target's own stores off one base register. One child, and none unless every
//! store of the run is found in the target once: the target's order is a starting point for the slides, not always
//! the source's (the scheduler moves stores too). Case: an N64 task set-up of 21 stores (SN GCC 2.8.1 -O2), typed
//! rewrite 2630 -> 1255.
//!
//! A rule cannot carry it: the run's length varies, and a store's place needs the record's layout.
use super::field_offsets::Layouts;
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};
use std::collections::HashMap;

type Text = Vec<char>;

const FAMILY: &str = "typed_store_run_target_order";
const MIN_RUN: usize = 3;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// Whether `rhs` calls something (`sizeof` and casts aside).
fn calls(rhs: &str) -> bool {
    let chars: Vec<char> = rhs.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c != '(' {
            continue;
        }
        let word: String = chars[..i].iter().rev().take_while(|c| c.is_ascii_alphanumeric() || **c == '_').collect::<Vec<_>>().into_iter().rev().collect();
        if !word.is_empty() && word != "sizeof" {
            return true;
        }
    }
    false
}

/// `p->a = rhs;` or `p->a.b = rhs;` alone on its line: the pointer, the member path and the value.
fn store(line: &str) -> Option<(String, Vec<String>, String)> {
    let t = line.trim();
    if !t.ends_with(';') || t.contains('{') || t.contains('}') {
        return None;
    }
    let at = t.find(" = ")?;
    let (lhs, rhs) = (&t[..at], &t[at + 3..t.len() - 1]);
    if rhs.contains(';') || rhs.contains(" = ") || rhs.contains("++") || rhs.contains("--") {
        return None;
    }
    let (p, path) = lhs.split_once("->")?;
    let parts: Vec<String> = path.split('.').map(String::from).collect();
    if !ident(p) || parts.len() > 2 || !parts.iter().all(|m| ident(m)) {
        return None;
    }
    Some((p.to_string(), parts, rhs.to_string()))
}

/// The offsets the target stores to off each base register, in the listing's order (the stack pointer aside).
fn target_stores(asm: &str) -> Vec<(String, Vec<i128>)> {
    let mut bases: Vec<(String, Vec<i128>)> = vec![];
    for line in asm.lines() {
        let line = line.rsplit("*/").next().unwrap_or(line).trim();
        let mut words = line.split_whitespace();
        let Some(op) = words.next() else { continue };
        if !["sb", "sh", "sw", "sd", "swc1", "sdc1"].contains(&op) {
            continue;
        }
        let Some(operand) = line.rsplit(',').next().map(str::trim) else { continue };
        let Some((number, rest)) = operand.split_once("($") else { continue };
        let Some(base) = rest.strip_suffix(')') else { continue };
        if base == "sp" || base == "fp" {
            continue;
        }
        let number = number.trim();
        let offset = if number.is_empty() {
            Some(0)
        } else if let Some(hex) = number.strip_prefix("0x").or_else(|| number.strip_prefix("0X")) {
            i128::from_str_radix(hex, 16).ok()
        } else {
            number.parse::<i128>().ok()
        };
        let Some(offset) = offset else { continue };
        match bases.iter_mut().find(|(b, _)| b == base) {
            Some((_, list)) => list.push(offset),
            None => bases.push((base.to_string(), vec![offset])),
        }
    }
    bases
}

/// `[0x68 - 0x58]` as `[16]`: a pad's dimension written as the difference or sum of two offsets, which the layout
/// reader leaves undecided (and with it every member of the record).
fn folded_dimensions(text: &[char]) -> Text {
    let number = |t: &str| -> Option<i128> {
        let t = t.trim();
        match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
            Some(hex) => i128::from_str_radix(hex, 16).ok(),
            None => t.parse::<i128>().ok(),
        }
    };
    let mut out: Text = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        out.push(text[at]);
        if text[at] == '[' {
            if let Some(close) = text[at + 1..].iter().take(40).position(|&c| c == ']') {
                let inside: String = text[at + 1..at + 1 + close].iter().collect();
                let value = [" - ", " + "].iter().find_map(|op| {
                    let (a, b) = inside.split_once(op)?;
                    let (a, b) = (number(a)?, number(b)?);
                    Some(if *op == " - " { a - b } else { a + b })
                });
                if let Some(value) = value.filter(|v| *v > 0) {
                    out.extend(value.to_string().chars());
                    at += 1 + close;
                    continue;
                }
            }
        }
        at += 1;
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if asm.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len()).min(source.len());
    if part.opening >= end {
        return vec![];
    }
    // the function's own text, from the line its definition starts on
    let from = part.clean[..part.opening].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let (file, shared) = (folded_dimensions(source), folded_dimensions(header));
    let mut both = shared.clone();
    both.push('\n');
    both.extend_from_slice(&file);
    let own = folded_dimensions(&source[from..end]);
    let mut layouts = Layouts::new(&file, &shared);
    let mut outer: HashMap<String, Vec<(String, i128)>> = HashMap::new();
    let mut kinds: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for text in [&both[..], &own[..]] {
        // `None` is a declaration the layout reader does not decide: that text lends nothing
        for (var, members) in layouts.pointer_records(text).unwrap_or_default() {
            outer.insert(var.iter().collect(), members.iter().map(|m| (m.name.iter().collect(), m.offset)).collect());
        }
        for (var, members) in layouts.pointers(text).unwrap_or_default() {
            kinds.insert(var.iter().collect(), members.iter().filter(|m| m.stars == 0 && !m.has_dims).map(|m| (m.name.iter().collect(), m.ctype.iter().collect())).collect());
        }
    }
    let mut place = |p: &str, path: &[String]| -> Option<i128> {
        let first = outer.get(p)?.iter().find(|(m, _)| *m == path[0])?.1;
        if path.len() == 1 {
            return Some(first);
        }
        let kind = &kinds.get(p)?.iter().find(|(m, _)| *m == path[0])?.1;
        let inner = match layouts.members(&cs(kind)) {
            Some(Some(found)) => found,
            _ => layouts.members(&layouts.resolve(&cs(kind)))??,
        };
        let second = inner.iter().find(|(m, ..)| m.iter().collect::<String>() == path[1])?.3;
        Some(first + second)
    };
    // the body's lines, with where each starts in the source
    let body: String = part.clean[part.opening..end].iter().collect();
    let mut lines: Vec<(usize, usize, Option<(String, i128, String)>)> = vec![];
    let mut at = part.opening;
    for line in body.split_inclusive('\n') {
        let n = line.chars().count();
        let found = store(line).and_then(|(p, path, rhs)| {
            if calls(&rhs) || rhs.contains(&format!("{p}->")) {
                return None;
            }
            place(&p, &path).map(|o| (p, o, rhs))
        });
        lines.push((at, at + n, if line.ends_with('\n') { found } else { None }));
        at += n;
    }
    let targets = target_stores(&asm.iter().collect::<String>());
    let mut first = 0;
    while first < lines.len() {
        let Some((pointer, ..)) = lines[first].2.clone() else {
            first += 1;
            continue;
        };
        let mut last = first;
        while last + 1 < lines.len() && lines[last + 1].2.as_ref().is_some_and(|(p, ..)| *p == pointer) {
            last += 1;
        }
        let run: Vec<i128> = (first..=last).map(|k| lines[k].2.as_ref().unwrap().1).collect();
        let distinct = run.iter().all(|o| run.iter().filter(|x| *x == o).count() == 1);
        if run.len() >= MIN_RUN && distinct {
            for (_, stored) in &targets {
                // every store of the run once off this register
                if !run.iter().all(|o| stored.iter().filter(|x| *x == o).count() == 1) {
                    continue;
                }
                let mut order: Vec<usize> = (first..=last).collect();
                order.sort_by_key(|&k| stored.iter().position(|x| *x == lines[k].2.as_ref().unwrap().1));
                if order.iter().copied().eq(first..=last) {
                    break;
                }
                let mut child = source[..lines[first].0].to_vec();
                for k in order {
                    child.extend_from_slice(&source[lines[k].0..lines[k].1]);
                }
                child.extend_from_slice(&source[lines[last].1..]);
                return vec![(cs(FAMILY), child)];
            }
        }
        first = last + 1;
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "typed_store_run_target_order.variants" => {
            let get = |i: usize| text(a.get(i).copied().unwrap_or("\"\""));
            Some(list(&variants(&get(0), &get(1), &get(2), &get(3)), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "typedef struct { s32 a; s32 b; } In;\ntypedef struct { s32 x; In in; s32 y; s32 z; char pad[0x20 - 0x14]; } Rec;\nextern Rec recs[];\nvoid g(Rec *);\nvoid f(s32 i, s32 v) {\n    Rec *r = &recs[i];\n\n    r->x = 1;\n    r->in.a = v;\n    r->in.b = 2;\n    r->y = v + 1;\n    g(r);\n}\n";

    fn run(asm: &str) -> Vec<String> {
        variants(&cs(SOURCE), &cs("f"), &cs(""), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn typed_store_run_target_order_follows_the_target() {
        let out = run("/* 0 80000000 AE02000C */  sw $v0, 0xC($s0)\nsw $a1, 0x4($s0)\nsw $v1, 0x0($s0)\nsw $v0, 0x8($s0)\nsw $ra, 0x10($sp)\n");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("    r->y = v + 1;\n    r->in.a = v;\n    r->x = 1;\n    r->in.b = 2;\n    g(r);"), "{}", out[0]);
    }

    #[test]
    fn typed_store_run_target_order_declines() {
        // the target's order already
        assert!(run("sw $v1, 0x0($s0)\nsw $a1, 0x4($s0)\nsw $v0, 0x8($s0)\nsw $v0, 0xC($s0)\n").is_empty());
        // a store the target does not make off that register
        assert!(run("sw $v0, 0xC($s0)\nsw $a1, 0x4($s0)\nsw $v1, 0x0($s0)\n").is_empty());
        // no listing
        assert!(run("").is_empty());
    }
}
