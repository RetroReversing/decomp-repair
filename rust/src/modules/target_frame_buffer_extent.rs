//! Rust-only repair: a stack object sized as an ARM/Thumb target's own frame says it is.
//!
//! m2c declares an object it only ever sees the address of (`mov r0, sp; bl init`) as one scalar (`M2C_UNK sp0;`) or
//! as an array of a guessed length, so the whole diff is `sub sp, #4` against `sub sp, #0x100` and the matching
//! `add sp`. ARM pushes the saved registers apart from the frame, so the prologue's `add sp, #-N` (or `ldr r4,
//! =-N; add sp, r4` and `movs/lsls/negs` for a large one) is exactly the locals and outgoing arguments: an object at
//! `spXX` runs to the next declared `spYY` or to the end of the frame. A GBA game's 48-instruction screen setup was
//! left at score 2 after 476 automatic trials, because `stack_local_size_adjust` only tries 60 to 68 bytes and the
//! frame readers (`stack_object_size`, `stack_object_extent`) read MIPS `$sp`; `u8 sp0[0x100]` was exact (old_agbcc
//! `-mthumb-interwork -O2`).
//!
//! Children: each address-taken (or array) object resized to its extent, and all of them at once when there are
//! several. A scalar turned array keeps its element type; `&x` becomes `x` and any other read of it `x[0]`.
use std::collections::{HashMap, HashSet};

use super::csource::splitlines;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, group, py_int, re, re_m};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "target_frame_buffer_extent",
    families: &["target_frame_buffer_extent"],
    needs: &["source", "name", "asm"],
    order: 40,
    lanes: &["draft", "beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "target_frame_buffer_extent";
type Text = Vec<char>;

fn t(x: &[char]) -> String {
    x.iter().collect()
}

/// A decimal or `0x` literal, possibly negative.
fn number(text: &str) -> Option<i64> {
    let (neg, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let chars: Text = digits.chars().collect();
    let value = if digits.starts_with("0x") || digits.starts_with("0X") {
        py_int(&chars[2..], 16)?
    } else {
        py_int(&chars, 10)?
    };
    let value = i64::try_from(value).ok()?;
    Some(if neg { -value } else { value })
}

/// The bytes the function's prologue takes off `sp`: every immediate or constant-register adjustment before the
/// first branch or call. `None` when there is none.
pub fn frame_size(asm: &[char]) -> Option<i64> {
    let imm = re(r"^\s*(add|sub)s?\s+sp\s*,\s*(?:sp\s*,\s*)?#(-?(?:0x[0-9a-fA-F]+|\d+))\b");
    let reg = re(r"^\s*(add|sub)s?\s+sp\s*,\s*(?:sp\s*,\s*)?(r\d+|ip)\b");
    let literal = re(r"^\s*ldr\s+(r\d+|ip)\s*,.*=\s*(-?(?:0x[0-9a-fA-F]+|\d+))\b");
    let mov = re(r"^\s*movs?\s+(r\d+|ip)\s*,\s*#(-?(?:0x[0-9a-fA-F]+|\d+))\b");
    let shift = re(r"^\s*lsls?\s+(r\d+)\s*,\s*(r\d+)\s*,\s*#(0x[0-9a-fA-F]+|\d+)\b");
    let negate = re(r"^\s*(?:negs?|rsbs?)\s+(r\d+)\s*,\s*(r\d+)\b");
    let leave = re(r"^\s*(?:b|bl|blx|bx|b(?:eq|ne|cs|cc|hs|lo|mi|pl|vs|vc|hi|ls|ge|lt|gt|le))(?:\.n|\.w)?\s");
    let mut known: HashMap<String, i64> = HashMap::new();
    let mut taken = 0i64;
    for line in splitlines(asm) {
        if leave.search(line, 0).is_some() {
            break;
        }
        if let Some(m) = imm.search(line, 0) {
            let value = number(&t(group(line, &m, 2)))?;
            let change = if t(group(line, &m, 1)) == "sub" { -value } else { value };
            if change > 0 {
                break; // the epilogue of a function with no call or branch
            }
            taken -= change;
        } else if let Some(m) = reg.search(line, 0) {
            let value = *known.get(&t(group(line, &m, 2)))?;
            let change = if t(group(line, &m, 1)) == "sub" { -value } else { value };
            // a literal pool value is the 32-bit pattern of a negative number
            let change = if change > i64::from(i32::MAX) { change - (1i64 << 32) } else { change };
            if change > 0 {
                break;
            }
            taken -= change;
        } else if let Some(m) = literal.search(line, 0).or_else(|| mov.search(line, 0)) {
            known.insert(t(group(line, &m, 1)), number(&t(group(line, &m, 2)))?);
        } else if let Some(m) = shift.search(line, 0) {
            let by = number(&t(group(line, &m, 3)))?;
            match known.get(&t(group(line, &m, 2))).copied() {
                Some(v) if by < 32 && v.abs() < (1 << 31) => known.insert(t(group(line, &m, 1)), v << by),
                _ => known.remove(&t(group(line, &m, 1))),
            };
        } else if let Some(m) = negate.search(line, 0) {
            match known.get(&t(group(line, &m, 2))).copied() {
                Some(v) => known.insert(t(group(line, &m, 1)), -v),
                None => known.remove(&t(group(line, &m, 1))),
            };
        }
    }
    (taken > 0 && taken < 0x10000).then_some(taken)
}

fn element(kind: &str) -> i64 {
    match kind {
        "s8" | "u8" | "char" | "M2C_UNK8" | "?" => 1,
        "s16" | "u16" | "M2C_UNK16" => 2,
        "s64" | "u64" | "f64" => 8,
        _ => 4,
    }
}

struct Object {
    name: String,
    kind: String,
    /// The declaration's span, from the type to the `;`.
    span: (usize, usize),
    offset: i64,
    length: Option<i64>,
}

/// The function's stack objects with their new byte sizes.
fn objects(part: &View, frame: i64, stored: bool) -> Vec<(Object, i64)> {
    let clean = &part.clean;
    let body = t(&clean[part.opening..part.end]);
    let declaration = re_m(
        r"^[ \t]*(M2C_UNK8|M2C_UNK16|M2C_UNK32|M2C_UNK|s8|u8|char|s16|u16|s32|u32|int|f32|s64|u64|f64|\?)[ \t]+([A-Za-z_]\w*)[ \t]*(?:\[[ \t]*(0x[0-9a-fA-F]+|\d+)[ \t]*\])?[ \t]*;",
    );
    let slot = re(r"^sp([0-9A-F]+)$");
    let mut offsets: Vec<i64> = vec![];
    let mut found: Vec<Object> = vec![];
    for m in finditer(&declaration, clean, part.opening, part.end) {
        let name = t(group(clean, &m, 2));
        let chars: Text = name.chars().collect();
        let offset = slot.search(&chars, 0).and_then(|s| i64::from_str_radix(&t(group(&chars, &s, 1)), 16).ok());
        if let Some(o) = offset {
            offsets.push(o);
        }
        let length = m[6].map(|_| number(&t(group(clean, &m, 3))).unwrap_or(0));
        // `(void)&x;` only forces a value onto the stack: nobody reads through that address
        let taken = re(&format!(r"(?<![&\w])(?<!\(void\))&\s*{}\b(?!\s*(?:\[|\.|->))", t(&escape(&chars))));
        if length.is_none() && taken.search(&clean[part.opening..part.end], 0).is_none() {
            continue;
        }
        let kind = t(group(clean, &m, 1));
        let end = m[1].unwrap();
        found.push(Object { name, kind, span: (m[2].unwrap(), end), offset: offset.unwrap_or(-1), length });
    }
    // a hand-named object can only be placed when it is the one thing on the stack
    // and the target stores nothing at `sp` itself (outgoing arguments and spills share the frame with it)
    let alone = found.len() == 1 && offsets.is_empty() && !stored && !body.contains("struct ");
    let mut out = vec![];
    for mut object in found {
        if object.offset < 0 {
            if !alone {
                continue;
            }
            object.offset = 0;
        }
        let limit = offsets.iter().copied().filter(|&o| o > object.offset).min().unwrap_or(frame).min(frame);
        let size = limit - object.offset;
        let current = object.length.unwrap_or(1) * element(&object.kind);
        // within a word of the extent the frame comes out the same
        if size <= 0 || (current + 3) / 4 * 4 == size {
            continue;
        }
        if object.length.is_none() && size <= current {
            continue;
        }
        out.push((object, size));
    }
    out
}

fn rewrite(source: &[char], part: &View, chosen: &[&(Object, i64)]) -> Text {
    let clean = &part.clean;
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for (object, size) in chosen.iter().copied() {
        let width = element(&object.kind);
        let (kind, count) = if object.kind == "?" || size % width != 0 {
            ("u8".to_string(), *size)
        } else {
            (object.kind.clone(), size / width)
        };
        edits.push((object.span.0, object.span.1, cs(&format!("{kind} {}[0x{count:X}];", object.name))));
        if object.length.is_some() {
            continue;
        }
        let name: Text = object.name.chars().collect();
        let used = re(&format!(r"(?<![\w.])(&\s*)?\b{}\b", t(&escape(&name))));
        for m in finditer(&used, clean, part.opening, part.end) {
            let (start, end) = (m[0].unwrap(), m[1].unwrap());
            if start >= object.span.0 && end <= object.span.1 {
                continue;
            }
            if start >= 2 && clean[start - 1] == '>' && clean[start - 2] == '-' {
                continue;
            }
            // `a & sp0` is a binary and: only a unary `&` is the address
            let unary = m[2].is_some() && {
                let before = clean[..start].iter().rev().find(|c| !c.is_whitespace()).copied();
                !matches!(before, Some(c) if c.is_alphanumeric() || c == '_' || c == ']')
            };
            if unary {
                edits.push((start, end, name.clone()));
            } else {
                let from = end - name.len();
                edits.push((from, end, cs(&format!("{}[0]", object.name))));
            }
        }
    }
    edits.sort_by_key(|e| e.0);
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (Some(part), Some(frame)) = (view(source, name), frame_size(asm)) else {
        return vec![];
    };
    let stored = re(r"\bstr[bh]?\s+\w+\s*,\s*\[\s*sp\b").search(asm, 0).is_some();
    let sized = objects(&part, frame, stored);
    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut push = |candidate: Text| {
        if candidate != source && seen.insert(candidate.clone()) {
            out.push((cs(FAMILY), candidate));
        }
    };
    if sized.len() > 1 {
        push(rewrite(source, &part, &sized.iter().collect::<Vec<_>>()));
    }
    for one in sized.iter().take(8) {
        push(rewrite(source, &part, &[one]));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "target_frame_buffer_extent.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THUMB: &str = "\tpush {r4, r5, lr}\n\tadd sp, #-0x100\n\tmov r0, sp\n\tbl init\n\tadd sp, #0x100\n";

    #[test]
    fn sizes_the_frame() {
        assert_eq!(frame_size(&cs(THUMB)), Some(0x100));
        assert_eq!(frame_size(&cs("push {lr}\nsub sp, sp, #8\nbl f\n")), Some(8));
        assert_eq!(frame_size(&cs("push {lr}\nldr r4, _08008054 @ =0xFFFFFDFC\nadd sp, r4\nbl f\n")), Some(0x204));
        assert_eq!(frame_size(&cs("movs r3, #0x81\nlsls r3, r3, #0x02\nnegs r3, r3\nadd sp, r3\nbl f\n")), Some(0x204));
        assert_eq!(frame_size(&cs("push {lr}\nbl f\nadd sp, #-8\n")), None);
    }

    #[test]
    fn grows_a_scalar_to_the_frame() {
        let src = cs("void f(void) {\n    M2C_UNK sp0;\n\n    init(&sp0, 1);\n    done(&sp0);\n}\n");
        let out = variants(&src, &cs("f"), &cs(THUMB));
        assert_eq!(out.len(), 1);
        assert_eq!(t(&out[0].1), "void f(void) {\n    M2C_UNK sp0[0x40];\n\n    init(sp0, 1);\n    done(sp0);\n}\n");
    }

    #[test]
    fn splits_the_frame_between_objects_and_keeps_reads() {
        let src = cs("void f(s32 a) {\n    u8 sp0;\n    s32 sp10[2];\n\n    init(&sp0, sp10);\n    a = a & sp0;\n    use(a);\n}\n");
        let out = variants(&src, &cs("f"), &cs("add sp, #-0x20\nbl init\n"));
        assert_eq!(out.len(), 3);
        let all = t(&out[0].1);
        assert!(all.contains("u8 sp0[0x10];") && all.contains("s32 sp10[0x4];"), "{all}");
        assert!(all.contains("init(sp0, sp10);") && all.contains("a = a & sp0[0];"), "{all}");
    }

    #[test]
    fn places_a_hand_named_object_only_when_nothing_else_is_stored_on_the_stack() {
        let src = cs("void f(void) {\n    u8 buf[4];\n\n    init(buf);\n}\n");
        let out = variants(&src, &cs("f"), &cs(THUMB));
        assert!(t(&out[0].1).contains("u8 buf[0x100];"));
        assert!(variants(&src, &cs("f"), &cs("add sp, #-8\nstr r0, [sp]\nbl g\n")).is_empty());
        let forced = cs("void f(void) {\n    u8 x;\n\n    (void)&x;\n    g();\n}\n");
        assert!(variants(&forced, &cs("f"), &cs(THUMB)).is_empty());
    }

    #[test]
    fn leaves_a_frame_that_already_fits() {
        let src = cs("void f(void) {\n    u8 sp0[0x100];\n\n    init(sp0);\n}\n");
        assert!(variants(&src, &cs("f"), &cs(THUMB)).is_empty());
        assert!(variants(&src, &cs("f"), &cs("push {lr}\nbl f\n")).is_empty());
    }
}
