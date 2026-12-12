//! The type of a raw cast access taken from the width and signedness of the target's own load or store at that
//! offset: `*(s16 *)(p + 0x10)` becomes `*(u16 *)(p + 0x10)` when the target reads `lhu $v0, 0x10($a0)`, and
//! `((s8 *) p)[3]` becomes `((u8 *) p)[3]` for an `lbu ..., 3($a0)`.
//!
//! Why: in an N64 game built with SN64 GCC 2.8.1, about ninety open functions differed only in `lh`/`lhu` or
//! `lb`/`lbu` (or a halfword read as a byte) on accesses an agent had written as raw pointer casts, often through a
//! `u8 *` or `void *` cursor. `field_width_repairs` retypes `M2C_FIELD(p, T *, off)` and globals; nothing retyped
//! the plain cast spellings, so each one was a hand edit. The offset is read from the cast's operand: a trailing
//! `+ N` (after an optional `(u8 *)`, `(s8 *)`, `(char *)` or `(void *)` byte view), none for a bare pointer, or
//! `K * sizeof(T)` for a constant subscript. Only an offset whose target accesses (stack excluded, loads winning
//! over stores) all agree on one type is used, so a reused offset never guesses.
//!
//! Children: every site at once, then each of the first five sites alone (callers compile and judge each).

use super::pattern_repairs::{close_paren, finditer, group, re, span, splice, Edit};
use super::wave3_m_util::int0;
use super::{cs, RustRepairMeta};
use crate::modules::csource::{blank, find};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cast_deref_width",
    families: &["cast_deref_width"],
    needs: &["source", "name", "asm"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "cast_deref_width";
const NUM: &str = r"-?(?:0x[0-9a-fA-F]+|\d+)";
const TYPE: &str = r"(?:[su](?:8|16|32)|(?:(?:unsigned|signed)\s+)?(?:char|short|int))";
const SINGLES: usize = 5;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn op_type(op: &str) -> &'static str {
    match op {
        "lb" => "s8",
        "lbu" | "sb" => "u8",
        "lh" => "s16",
        "lhu" | "sh" => "u16",
        _ => "s32",
    }
}

/// Width and signedness of a C integer type name; stores carry no sign, so `sb`/`sh` only fix the width.
fn shape(t: &str) -> Option<(u8, bool)> {
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(match t.as_str() {
        "s8" | "signed char" | "char" => (1, true),
        "u8" | "unsigned char" => (1, false),
        "s16" | "short" | "signed short" => (2, true),
        "u16" | "unsigned short" => (2, false),
        "s32" | "int" | "signed int" => (4, true),
        "u32" | "unsigned int" => (4, false),
        _ => return None,
    })
}

fn int_of(t: &[char]) -> Option<i128> {
    let (neg, digits) = match t.first() {
        Some('-') => (true, &t[1..]),
        _ => (false, t),
    };
    let v = i128::try_from(int0(digits).ok()??).ok()?;
    Some(if neg { -v } else { v })
}

/// Offset -> (types, from stores only). Loads decide the sign; a store-only offset decides only the width.
fn offsets(asm: &[char]) -> Vec<(i128, BTreeSet<&'static str>, bool)> {
    let access = re(&format!(r"\b(lbu|lb|lhu|lh|lw|sb|sh|sw)\s+\$\w+\s*,\s*({NUM})?\(\s*\$(\w+)\s*\)"));
    let (mut loads, mut stores): (Vec<(i128, BTreeSet<&str>)>, Vec<(i128, BTreeSet<&str>)>) = (vec![], vec![]);
    for m in finditer(&access, asm, 0, asm.len()) {
        if matches!(st(group(asm, &m, 3)).as_str(), "sp" | "fp" | "s8" | "gp") {
            continue;
        }
        let at = if m[4].is_some() {
            match int_of(group(asm, &m, 2)) {
                Some(v) => v,
                None => continue,
            }
        } else {
            0
        };
        let op = st(group(asm, &m, 1));
        let d = if op.starts_with('s') { &mut stores } else { &mut loads };
        match d.iter_mut().find(|(k, _)| *k == at) {
            Some(e) => {
                e.1.insert(op_type(&op));
            }
            None => d.push((at, BTreeSet::from([op_type(&op)]))),
        }
    }
    let mut out: Vec<(i128, BTreeSet<&str>, bool)> = loads.into_iter().map(|(k, v)| (k, v, false)).collect();
    for (k, v) in stores {
        if !out.iter().any(|(o, _, _)| *o == k) {
            out.push((k, v, true));
        }
    }
    out
}

/// The type the target asks for, given the source's: `None` when it already agrees or the target is ambiguous.
fn wanted(was: &str, offs: &[(i128, BTreeSet<&'static str>, bool)], at: i128) -> Option<&'static str> {
    let (_, kinds, store_only) = offs.iter().find(|(k, _, _)| *k == at)?;
    if kinds.len() != 1 {
        return None;
    }
    let kind = *kinds.iter().next().unwrap();
    let (w, signed) = shape(was)?;
    let (kw, ks) = shape(kind)?;
    if kw == w && (ks == signed || *store_only) {
        return None;
    }
    if *store_only {
        // A store fixes only the width: keep the source's sign.
        return Some(match (kw, signed) {
            (1, true) => "s8",
            (1, false) => "u8",
            (2, true) => "s16",
            (2, false) => "u16",
            (_, true) => "s32",
            _ => "u32",
        });
    }
    Some(kind)
}

/// The byte offset of a cast's operand: `X + N`, `(u8 *) X + N`, a bare `X` (0); `None` for anything else.
fn operand_offset(inner: &[char]) -> Option<i128> {
    let s = st(inner);
    let t = s.trim();
    let byte_view = re(r"^\(\s*(?:[su]8|(?:unsigned\s+|signed\s+)?char|void)\s*\*\s*\)\s*");
    let tail = re(&format!(r"^(.*?)\s*([+-])\s*({NUM})$"));
    let tc: Text = t.chars().collect();
    let plain = re(r"^\(?\s*[A-Za-z_][\w.>-]*\s*\)?$");
    let strip = |x: &[char]| -> Text {
        match byte_view.search(x, 0) {
            Some(m) => x[m[1].unwrap()..].to_vec(),
            None => x.to_vec(),
        }
    };
    if let Some(m) = tail.search(&tc, 0) {
        let base = strip(group(&tc, &m, 1));
        if plain.search(&base, 0).is_none() {
            return None;
        }
        let n = int_of(group(&tc, &m, 3))?;
        return Some(if group(&tc, &m, 2) == ['-'] { -n } else { n });
    }
    plain.search(&strip(&tc), 0).map(|_| 0)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let offs = offsets(asm);
    if offs.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let hi = s1.min(clean.len());
    let mut sites: Vec<Vec<Edit>> = vec![];
    // `*(T *)(operand)`
    let deref = re(&format!(r"\*\s*\(\s*({TYPE})\s*\*\s*\)\s*\("));
    for m in finditer(&deref, &clean, s0, hi) {
        let open = m[1].unwrap() - 1;
        let Some(stop) = close_paren(&clean, open) else { continue };
        let Some(at) = operand_offset(&clean[open + 1..stop - 1]) else { continue };
        let was = st(group(&clean, &m, 1));
        if let Some(kind) = wanted(&was, &offs, at) {
            let (a, b) = span(&m, 1);
            sites.push(vec![(a, b, cs(kind))]);
        }
    }
    // `((T *) X)[K]`
    let sub = re(&format!(r"\(\s*\(\s*({TYPE})\s*\*\s*\)\s*[A-Za-z_][\w.>-]*\s*\)\s*\[\s*({NUM})\s*\]"));
    for m in finditer(&sub, &clean, s0, hi) {
        let was = st(group(&clean, &m, 1));
        let Some((w, _)) = shape(&was) else { continue };
        let Some(k) = int_of(group(&clean, &m, 2)) else { continue };
        let Some(kind) = wanted(&was, &offs, k * w as i128) else { continue };
        // A new width moves the element: keep the subscript only when the byte offset still divides.
        let (nw, _) = shape(kind).unwrap();
        if (k * w as i128) % nw as i128 != 0 {
            continue;
        }
        let (a, b) = span(&m, 1);
        let mut site = vec![(a, b, cs(kind))];
        if nw != w {
            let (c, d) = span(&m, 2);
            site.push((c, d, cs(&((k * w as i128) / nw as i128).to_string())));
        }
        sites.push(site);
    }
    if sites.is_empty() {
        return vec![];
    }
    sites.sort_by_key(|s| s[0].0);
    let edits: Vec<Edit> = sites.iter().flatten().cloned().collect();
    let apply = |chosen: &[Edit]| -> Text {
        let mut c = chosen.to_vec();
        c.sort();
        c.reverse();
        splice(source.to_vec(), &c)
    };
    let mut out = vec![(FAMILY.to_string(), apply(&edits))];
    if sites.len() > 1 {
        for s in sites.iter().take(SINGLES) {
            let t = apply(s);
            if !out.iter().any(|(_, o)| *o == t) {
                out.push((FAMILY.to_string(), t));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cast_deref_width.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn halfword_sign_follows_the_target_load() {
        let src = "s32 f(u8 *p) {\n    return *(s16 *)(p + 0x10) + *(u8 *)(p + 3);\n}\n";
        let asm = "lhu $v0, 0x10($a0)\nlbu $v1, 3($a0)\naddu $v0, $v0, $v1\n";
        let out = run(src, asm);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("*(u16 *)(p + 0x10) + *(u8 *)(p + 3)"), "{}", out[0]);
    }

    #[test]
    fn void_cursor_and_bare_pointer() {
        let src = "s32 f(void *p, s8 *q) {\n    return *(u8 *)((void *)p + 5) + *(u8 *)(q);\n}\n";
        let asm = "lb $v0, 5($a0)\nlb $v1, 0($a1)\n";
        let out = run(src, asm);
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("*(s8 *)((void *)p + 5) + *(s8 *)(q)"), "{}", out[0]);
        assert!(out[1].contains("*(s8 *)((void *)p + 5) + *(u8 *)(q)"), "{}", out[1]);
        assert!(out[2].contains("*(u8 *)((void *)p + 5) + *(s8 *)(q)"), "{}", out[2]);
    }

    #[test]
    fn subscript_width_moves_the_index() {
        let src = "s32 f(void *p) {\n    return ((s16 *) p)[3];\n}\n";
        let asm = "lbu $v0, 6($a0)\n";
        let out = run(src, asm);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("((u8 *) p)[6]"), "{}", out[0]);
    }

    #[test]
    fn store_keeps_the_sign_and_fixes_the_width() {
        let src = "void f(u8 *p, s32 v) {\n    *(s32 *)(p + 8) = v;\n}\n";
        let out = run(src, "sh $a1, 8($a0)\n");
        assert_eq!(out, vec!["void f(u8 *p, s32 v) {\n    *(s16 *)(p + 8) = v;\n}\n".to_string()]);
    }

    #[test]
    fn ambiguous_or_agreeing_offsets_are_left_alone() {
        let src = "s32 f(u8 *p) {\n    return *(s16 *)(p + 4) + *(s16 *)(p + 2) + *(s32 *)(p + 0x20);\n}\n";
        // 4: both signs read; 2: already lh; 0x20 is a stack slot only.
        let asm = "lh $v0, 4($a0)\nlhu $v1, 4($a1)\nlh $t0, 2($a0)\nlh $t1, 0x20($sp)\n";
        assert!(run(src, asm).is_empty());
    }

    #[test]
    fn complex_operands_are_not_guessed() {
        let src = "s32 f(u8 *p, s32 i) {\n    return *(s16 *)(p + i * 4 + 2);\n}\n";
        assert!(run(src, "lhu $v0, 2($v1)\n").is_empty());
    }
}
