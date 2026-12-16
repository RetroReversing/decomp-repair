//! Rust-only repair: the address of a record inside a structure's array member, `base + (i * N) + K` passed on as a
//! pointer (never read through), written as that member's element: `&((struct { char pad[K]; struct { char b[N]; }
//! a[1]; } *)(base))->a[i]`.
//!
//! IDO 5.3 `-O1` (an N64 puzzle game's 94-instruction setup routine, `-mips1 -G 0`): the game passed
//! `&state->players[order[n]]` (records of 0x78 bytes at offset 4) to a call. m2c writes it as the byte sum
//! `arg0 + (D_800D3200[n] * 0x78) + 4`, and IDO evaluates that product first: the loaded index takes the first
//! temporary and the sum is `addu $a2, product, base` (65: thirteen register rows, the loop's and the epilogue's
//! temporaries one round apart). An ARRAY_REF of a structure member loads the base first and adds the scaled index
//! to it (`addu $a2, base, product`), and the epilogue's temporaries follow (65 -> 0). No other spelling did it:
//! the sum in every association, `(arg0 + 4) + ...`, `&arg0[i * 0x78 + 4]`, and a record array reached through a cast
//! pointer (`&((R *)(arg0 + 4))[i]`, `(u8 *)&((R *)arg0)[i] + 4`) all stayed at 65. Only a member array does this, as
//! `base_offset_member_index` found for loads on agbcc.
//!
//! A site is a whole operand (a call argument, a parenthesised group or the right side of an assignment) that is a
//! plain sum of one byte-addressed base (a `u8`/`s8`/`char`/`void` pointer or a 32-bit integer), one index scaled by a
//! constant stride of at least 2 (`i * N`, `N * i`, `i << k`) and any constant offsets, and that is not dereferenced
//! (`*(T *)(sum)` is `base_offset_member_index`'s). The child keeps the sum's type with a cast. Every site together,
//! then each alone.

use std::collections::HashSet;

use super::base_offset_member_index::{
    base_is_bytes, closing, declared, leaves, number, operand, squeeze, text, top_level, unwrap_parens, word,
};
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "base_offset_record_address",
    families: &["base_offset_record_address"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "base_offset_record_address";
const LIMIT: usize = 12;

struct Site {
    start: usize,
    end: usize,
    /// The type the sum had, kept by a cast on the element's address.
    kind: String,
    base: String,
    index: String,
    stride: u64,
    offset: u64,
}

/// `X * N`, `N * X` or `X << k` with a constant stride of at least 2: the index and the stride.
fn scaled(leaf: &str) -> Option<(String, u64)> {
    let leaf = unwrap_parens(leaf);
    let index = |s: &str| operand(s) && number(unwrap_parens(s)).is_none();
    for at in top_level(leaf, '*') {
        let (left, right) = (leaf[..at].trim(), leaf[at + 1..].trim());
        if let Some(n) = number(right).filter(|&n| n >= 2 && index(left)) {
            return Some((unwrap_parens(left).to_string(), n));
        }
        if let Some(n) = number(left).filter(|&n| n >= 2 && index(right)) {
            return Some((unwrap_parens(right).to_string(), n));
        }
    }
    if let Some(at) = leaf.rfind("<<") {
        let (left, right) = (leaf[..at].trim(), leaf[at + 2..].trim());
        if let Some(k) = number(right).filter(|&k| (1..16).contains(&k) && index(left)) {
            return Some((unwrap_parens(left).to_string(), 1 << k));
        }
    }
    None
}

/// The base, its type, the index, the stride and the offset of a record address.
fn analyse(function: &str, expr: &str) -> Option<(String, String, String, u64, u64)> {
    let mut found = vec![];
    leaves(expr, None, &mut found)?;
    if found.len() < 2 {
        return None;
    }
    let (mut base, mut index, mut offset) = (None, None, 0u64);
    for (leaf, cast) in found {
        if let Some(value) = number(unwrap_parens(&leaf)) {
            offset = offset.checked_add(value)?;
        } else if let Some(x) = scaled(&leaf) {
            if index.replace(x).is_some() {
                return None;
            }
        } else if operand(&leaf) && base_is_bytes(function, &leaf, &cast) {
            let name = unwrap_parens(&leaf).to_string();
            let kind = match cast {
                Some(kind) => kind,
                None if name.chars().all(word) => declared(function, &name)?,
                None => return None,
            };
            if base.replace((name, kind)).is_some() {
                return None;
            }
        } else {
            return None;
        }
    }
    let ((base, kind), (index, stride)) = (base?, index?);
    if offset > 0x10_0000 || stride > 0x10_0000 {
        return None;
    }
    Some((base, squeeze(&kind), index, stride, offset))
}

/// Whether the group opening at `open` is read through: `*(T *)(...)`.
fn dereferenced(clean: &[char], opening: usize, open: usize) -> bool {
    let mut at = open;
    while at > opening && clean[at - 1].is_whitespace() {
        at -= 1;
    }
    if at <= opening || clean[at - 1] != ')' {
        return false;
    }
    // Back over the cast to the `(` that opens it.
    let mut depth = 0i32;
    let mut i = at;
    while i > opening {
        i -= 1;
        match clean[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    while i > opening && clean[i - 1].is_whitespace() {
        i -= 1;
    }
    i > opening && clean[i - 1] == '*'
}

/// The whole operands of the body: each comma-separated part of a parenthesised group, and each assignment's value.
fn operands(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut i = opening + 1;
    while i < end {
        let c = clean[i];
        if c == '(' {
            if let Some(stop) = closing(clean, i) {
                if !dereferenced(clean, opening, i) {
                    let mut from = i + 1;
                    let mut depth = 0i32;
                    for at in i + 1..stop - 1 {
                        match clean[at] {
                            '(' | '[' => depth += 1,
                            ')' | ']' => depth -= 1,
                            ',' if depth == 0 => {
                                out.push((from, at));
                                from = at + 1;
                            }
                            _ => {}
                        }
                    }
                    out.push((from, stop - 1));
                }
            }
        } else if c == '='
            && !matches!(clean[i - 1], '=' | '!' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^')
            && clean.get(i + 1) != Some(&'=')
        {
            let mut stop = i + 1;
            let mut depth = 0i32;
            while stop < end {
                match clean[stop] {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    ';' | ',' if depth == 0 => break,
                    _ => {}
                }
                if depth < 0 {
                    break;
                }
                stop += 1;
            }
            out.push((i + 1, stop));
        }
        i += 1;
    }
    out
}

fn sites(clean: &[char], opening: usize, end: usize, function: &str) -> Vec<Site> {
    let mut found: Vec<Site> = vec![];
    for (from, to) in operands(clean, opening, end) {
        let expr = text(&clean[from..to]);
        if expr.trim().is_empty() || expr.contains('"') || expr.contains('\'') {
            continue;
        }
        let Some((base, kind, index, stride, offset)) = analyse(function, &expr) else { continue };
        let mut start = from;
        while start < to && clean[start].is_whitespace() {
            start += 1;
        }
        let mut stop = to;
        while stop > start && clean[stop - 1].is_whitespace() {
            stop -= 1;
        }
        found.push(Site { start, end: stop, kind, base, index, stride, offset });
    }
    // The innermost operand of nested candidates (a cast's group, not the cast), one site per span.
    found.sort_by_key(|s| (s.end - s.start, s.start));
    let mut out: Vec<Site> = vec![];
    for site in found {
        if out.iter().any(|kept| site.start < kept.end && kept.start < site.end) {
            continue;
        }
        out.push(site);
    }
    out.sort_by_key(|s| s.start);
    out
}

fn record(site: &Site) -> (String, String) {
    let name = format!("__record_{:X}_{:X}", site.offset, site.stride);
    let pad = if site.offset > 0 { format!("char pad[0x{:X}]; ", site.offset) } else { String::new() };
    let declaration = format!("struct {name} {{ {pad}struct {{ char b[0x{:X}]; }} a[1]; }};\n", site.stride);
    (name, declaration)
}

fn apply(source: &[char], from: usize, chosen: &[&Site]) -> String {
    let existing = text(source);
    let mut declarations: Vec<String> = vec![];
    let mut out = source.to_vec();
    let mut ordered: Vec<&&Site> = chosen.iter().collect();
    ordered.sort_by_key(|s| std::cmp::Reverse(s.start));
    for site in ordered {
        let (name, declaration) = record(site);
        if !existing.contains(&format!("struct {name} {{")) && !declarations.contains(&declaration) {
            declarations.push(declaration);
        }
        let element = format!("({})&((struct {name} *)({}))->a[{}]", site.kind, site.base, site.index);
        out.splice(site.start..site.end, element.chars());
    }
    declarations.reverse();
    let mut line = from;
    while line > 0 && source[line - 1] != '\n' {
        line -= 1;
    }
    out.splice(line..line, declarations.concat().chars());
    text(&out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((from, _)) = super::csource::find(source, name) else {
        return vec![];
    };
    let function = text(&part.clean[from..part.end]);
    let found = sites(&part.clean, part.opening, part.end, &function);
    let mut choices: Vec<Vec<&Site>> = vec![];
    if found.len() > 1 {
        choices.push(found.iter().collect());
    }
    choices.extend(found.iter().map(|s| vec![s]));
    let mut seen = HashSet::new();
    choices
        .into_iter()
        .map(|chosen| apply(source, from, &chosen))
        .filter(|candidate| seen.insert(candidate.clone()))
        .take(LIMIT)
        .map(|candidate| (cs(FAMILY), cs(&candidate)))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "base_offset_record_address.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| text(t)).collect()
    }

    #[test]
    fn a_record_address_passed_to_a_call_becomes_the_member_element() {
        // The 94-instruction setup routine's loop call (65 -> 0 under IDO 5.3 -O1).
        let out = children(
            "extern u8 D_800D3200[];\nvoid g(s32 a, u8 *b, u8 *c);\nvoid f(u8 *arg0, u8 *arg1)\n{\n  s32 sp2C;\n  register s32 var_s1;\n  g(var_s1, arg1, arg0 + (D_800D3200[sp2C] * 0x78) + 4);\n  *(s32 *)(arg0 + 0xFC) = 0;\n}\n",
        );
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0],
            "extern u8 D_800D3200[];\nvoid g(s32 a, u8 *b, u8 *c);\nstruct __record_4_78 { char pad[0x4]; struct { char b[0x78]; } a[1]; };\nvoid f(u8 *arg0, u8 *arg1)\n{\n  s32 sp2C;\n  register s32 var_s1;\n  g(var_s1, arg1, (u8 *)&((struct __record_4_78 *)(arg0))->a[D_800D3200[sp2C]]);\n  *(s32 *)(arg0 + 0xFC) = 0;\n}\n"
        );
    }

    #[test]
    fn assignments_shifts_and_every_site_together() {
        let out = children(
            "void f(s32 base, s32 i, s32 j) {\n    void *p;\n    s32 q;\n    p = (void *)(base + 0x10 + (i << 5));\n    q = base + j * 0xC;\n    h(p, q);\n}\n",
        );
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("p = (void *)((s32)&((struct __record_10_20 *)(base))->a[i]);"));
        assert!(out[0].contains("q = (s32)&((struct __record_0_C *)(base))->a[j];"));
        assert!(out[0].contains("struct __record_10_20 { char pad[0x10]; struct { char b[0x20]; } a[1]; };\n"));
        assert!(out[0].contains("struct __record_0_C { struct { char b[0xC]; } a[1]; };\n"));
        assert!(out[1].contains("->a[i]);") && out[1].contains("q = base + j * 0xC;"));
        assert!(out[2].contains("->a[j];") && !out[2].contains("__record_10_20"));
    }

    #[test]
    fn leaves_reads_element_pointers_and_side_effects_alone() {
        // Read through: base_offset_member_index's shape.
        assert!(children("s32 f(u8 *b, s32 i) {\n    return *(s32 *)(b + 4 + (i * 8));\n}\n").is_empty());
        // `words + 4` counts in words, not bytes.
        assert!(children("s32 *f(s32 *words, s32 i) {\n    return words + 4 + (i * 8);\n}\n").is_empty());
        // A call or an increment in the index would move or repeat.
        assert!(children("void f(u8 *b) {\n    h(b + 4 + (g() * 8));\n}\n").is_empty());
        assert!(children("void f(u8 *b, s32 i) {\n    h(b + 4 + (i++ * 8));\n}\n").is_empty());
        // No base, or no scaled index.
        assert!(children("void f(s32 i) {\n    h(4 + (i * 8));\n}\n").is_empty());
        assert!(children("void f(u8 *b, s32 i) {\n    h(b + i + 4);\n}\n").is_empty());
        // A comparison is not an assignment.
        assert!(children("s32 f(u8 *b, s32 i) {\n    return b == 0;\n}\n").is_empty());
    }
}
