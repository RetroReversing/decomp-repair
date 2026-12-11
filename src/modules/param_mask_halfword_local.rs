//! A word parameter whose low halfword (or byte) is read through `& 0xFFFF` (`& 0xFF`) at several places, held once in a
//! narrow local copied from the parameter: `u16 frac = time;` and `(next[0] - cur[0]) * frac` for
//! `(next[0] - cur[0]) * (time & 0xFFFF)`.
//!
//! An N64 animation sampler (SN GCC 2.7.2, `-G0 -mips3 -O2`) took a fixed-point time `s32 time` whose high half is the
//! frame (`time >> 16`) and whose low half is the fraction, masked as `time & 0xFFFF` in a dozen interpolations. Its
//! saved best, after the unused parameter was dropped, sat at 200: the target copies the parameter into a register of
//! its own early (`move $a3,$a1`) and keeps the frame in the parameter's register (`sra $a1,$a1,16`), so the frame and
//! the pointer swap registers in ours. Every spelling of a copy as a word local (`s32 t = time;`) was 200 as well; the
//! original reads the fraction through a `u16` local set from the parameter (200 -> 0). The local gives the masked
//! value (and the parameter's own copy) pseudos the mask expression alone never made, so global.c numbers and orders
//! them like the target. Hypothesis from the register diff, not checked against every pass.
//!
//! Faithful: a `u16` local assigned from a word holds `x & 0xFFFF` and reads back as that unsigned value, exactly what
//! the mask expression is. Only when the parameter is never assigned, incremented or address-taken in the function (the
//! reads all see the entry value), and the same mask is read at least twice.
//!
//! Two children per parameter and mask: the declaration alone on top of the declarations (first in the function), and
//! the declaration with its initializer after the last declaration of the leading block.

use super::pattern_repairs::Edit;
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "param_mask_halfword_local",
    families: &["param_mask_halfword_local"],
    needs: &["source", "name"],
    order: 1509,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "param_mask_halfword_local";
const LIMIT: usize = 6;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn back_ws(t: &[char], mut i: usize) -> usize {
    while i > 0 && t[i - 1].is_whitespace() {
        i -= 1;
    }
    i
}

fn starts(t: &[char], i: usize, s: &str) -> bool {
    let w: Vec<char> = s.chars().collect();
    i + w.len() <= t.len() && t[i..i + w.len()] == w[..]
}

/// Char offsets of whole-word occurrences of `word` in `t`.
fn words(t: &[char], word: &str) -> Vec<usize> {
    let w: Vec<char> = word.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i + w.len() <= t.len() {
        if t[i..i + w.len()] == w[..] && (i == 0 || !is_ident(t[i - 1])) && (i + w.len() == t.len() || !is_ident(t[i + w.len()])) {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Whether `name` is assigned, updated, incremented or has its address taken in `t`.
fn written(t: &[char], name: &str) -> bool {
    let n = name.chars().count();
    words(t, name).into_iter().any(|at| {
        let k = skip_ws(t, at + n);
        let p = back_ws(t, at);
        let prev = if p > 0 { Some(t[p - 1]) } else { None };
        let prev2 = if p > 1 { Some(t[p - 2]) } else { None };
        let next = t.get(k).copied();
        let after = t.get(k + 1).copied();
        (prev == Some('&') && prev2 != Some('&'))
            || (matches!(prev, Some('+' | '-')) && prev2 == prev)
            || (next == Some('=') && after != Some('='))
            || (matches!(next, Some('+' | '-' | '*' | '/' | '|' | '&' | '^' | '%')) && after == Some('='))
            || (matches!(next, Some('+' | '-')) && after == next)
            || (matches!(next, Some('<' | '>')) && after == next && t.get(k + 2) == Some(&'='))
    })
}

/// `name & MASK` hits as (start, end, mask) with the expression standing alone (an operand of nothing tighter than `&`).
fn masked_reads(body: &[char], name: &str) -> Vec<(usize, usize, &'static str)> {
    let n = name.chars().count();
    let mut out = vec![];
    for at in words(body, name) {
        let mut k = skip_ws(body, at + n);
        if body.get(k) != Some(&'&') || body.get(k + 1) == Some(&'&') {
            continue;
        }
        k = skip_ws(body, k + 1);
        let mask = if starts(body, k, "0xFFFF") || starts(body, k, "0xffff") {
            ("0xFFFF", 6)
        } else if starts(body, k, "0xFF") || starts(body, k, "0xff") {
            ("0xFF", 4)
        } else {
            continue;
        };
        let end = k + mask.1;
        if end < body.len() && (is_ident(body[end])) {
            continue;
        }
        // Before: `(`, `,` or a lone `=`; after: `)`, `;` or `,`.
        let p = back_ws(body, at);
        let ok_before = match p.checked_sub(1).map(|q| body[q]) {
            Some('(' | ',') => true,
            Some('=') => !matches!(p.checked_sub(2).map(|q| body[q]), Some('=' | '!' | '<' | '>' | '+' | '-' | '*' | '/' | '|' | '&' | '^' | '%')),
            _ => false,
        };
        let after = skip_ws(body, end);
        let ok_after = matches!(body.get(after), Some(')' | ';' | ','));
        if ok_before && ok_after {
            out.push((at, end, mask.0));
        }
    }
    out
}

const CONTROL: &[&str] = &["if", "for", "while", "switch", "return", "do", "else", "goto", "break", "continue", "case", "default"];

/// Whether a trimmed body line declares something (`type name`, `type *name`, optionally `= init`, ends in `;`).
fn declaration(line: &str) -> bool {
    let t = line.trim();
    if !t.ends_with(';') || t.contains('{') || t.contains('}') {
        return false;
    }
    let first: String = t.chars().take_while(|&c| is_ident(c)).collect();
    if first.is_empty() || CONTROL.contains(&first.as_str()) {
        return false;
    }
    if !t[first.len()..].starts_with(char::is_whitespace) {
        return false;
    }
    let rest = t[first.len()..].trim_start().trim_start_matches('*').trim_start();
    let name: String = rest.chars().take_while(|&c| is_ident(c)).collect();
    if name.is_empty() {
        return false;
    }
    let after = rest[name.len()..].trim_start();
    after.starts_with(';') || after.starts_with('[') || (after.starts_with('=') && !after.starts_with("=="))
}

/// The parameters of the function as (type words, name), `void` and empty lists giving none.
fn parameters(clean: &[char], opening: usize) -> Vec<(String, String)> {
    let head: String = clean[..opening].iter().collect();
    let Some(close) = head.rfind(')') else { return vec![] };
    let Some(open) = head[..close].rfind('(') else { return vec![] };
    head[open + 1..close]
        .split(',')
        .filter_map(|p| {
            let p = p.trim();
            let name: String = p.chars().rev().take_while(|&c| is_ident(c)).collect::<Vec<_>>().into_iter().rev().collect();
            let ty = p[..p.len() - name.len()].trim();
            (!name.is_empty() && !ty.is_empty()).then(|| (ty.to_string(), name))
        })
        .collect()
}

fn word_type(ty: &str) -> bool {
    matches!(ty, "s32" | "u32" | "int" | "unsigned" | "unsigned int" | "signed int" | "long" | "unsigned long" | "s32 const" | "const s32")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    let base = part.opening + 1;
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (ty, param) in parameters(&part.clean, part.opening) {
        if !word_type(&ty) || written(body, &param) {
            continue;
        }
        let hits = masked_reads(body, &param);
        for (mask, narrow, tag) in [("0xFFFF", "u16", "lo16"), ("0xFF", "u8", "lo8")] {
            let mine: Vec<&(usize, usize, &str)> = hits.iter().filter(|h| h.2 == mask).collect();
            if mine.len() < 2 {
                continue;
            }
            let local = format!("{param}_{tag}");
            if !words(&part.clean, &local).is_empty() {
                continue;
            }
            let mut edits: Vec<Edit> = mine.iter().map(|h| (base + h.0, base + h.1, cs(&local))).collect();
            // Where the declaration goes: first in the function, or after the leading declarations.
            let text: String = body.iter().collect();
            let mut at_decl_end = 0usize;
            let mut offset = 0usize;
            let mut seen_decl = false;
            for line in text.split_inclusive('\n') {
                let len = line.chars().count();
                if line.trim().is_empty() {
                    offset += len;
                    continue;
                }
                if declaration(line) {
                    seen_decl = true;
                    offset += len;
                    at_decl_end = offset;
                } else {
                    break;
                }
            }
            let indent = "    ";
            let top: Edit = (base, base, cs(&format!("\n{indent}{narrow} {local} = {param};")));
            let mut first = edits.clone();
            first.push(top);
            out.push((cs(FAMILY), edit(source, &first)));
            if seen_decl {
                edits.push((base + at_decl_end, base + at_decl_end, cs(&format!("{indent}{narrow} {local} = {param};\n"))));
                out.push((cs(FAMILY), edit(source, &edits)));
            }
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_mask_halfword_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLER: &str = "void f(Anim *anim, s32 time, s16 part)\n{\n    s16 *base;\n    s32 frame;\n    s16 *cur;\n\n    frame = time >> 16;\n    if (time & 0xFFFF) {\n        p->x = cur[0] + (((next[0] - cur[0]) * (time & 0xFFFF)) >> 16);\n        p->y = cur[1] + (((next[1] - cur[1]) * (time & 0xFFFF)) >> 16);\n    } else {\n        p->x = cur[0];\n    }\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn keeps_the_fraction_in_a_halfword_local() {
        let out = texts(SAMPLER);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("{\n    u16 time_lo16 = time;\n    s16 *base;"), "{}", out[0]);
        assert!(out[1].contains("    s16 *cur;\n    u16 time_lo16 = time;\n\n    frame = time >> 16;"), "{}", out[1]);
        for t in &out {
            assert!(t.contains("if (time_lo16) {"), "{t}");
            assert!(t.contains("* (time_lo16)) >> 16);"), "{t}");
            assert!(t.contains("frame = time >> 16;"), "{t}");
            assert!(!t.contains("time & 0xFFFF"), "{t}");
        }
    }

    #[test]
    fn a_byte_mask_gets_a_byte_local() {
        let out = texts(&SAMPLER.replace("0xFFFF", "0xFF"));
        assert_eq!(out.len(), 2);
        assert!(out[1].contains("u8 time_lo8 = time;"), "{}", out[1]);
    }

    #[test]
    fn needs_two_reads() {
        let one = "void f(s32 time)\n{\n    s32 x;\n\n    x = time & 0xFFFF;\n}\n";
        assert!(texts(one).is_empty());
    }

    #[test]
    fn leaves_a_written_parameter_alone() {
        assert!(texts(&SAMPLER.replace("frame = time >> 16;", "time += 1;")).is_empty());
        assert!(texts(&SAMPLER.replace("frame = time >> 16;", "g(&time);")).is_empty());
    }

    #[test]
    fn leaves_a_mask_inside_a_tighter_expression_alone() {
        let src = "void f(s32 time)\n{\n    s32 x;\n\n    x = 2 * time & 0xFFFF;\n    x = a + time & 0xFFFF;\n}\n";
        assert!(texts(src).is_empty());
    }

    #[test]
    fn leaves_a_halfword_parameter_alone() {
        assert!(texts(&SAMPLER.replace("s32 time", "s16 time")).is_empty());
    }
}
