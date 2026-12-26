//! Rust-only repair: m2c's `unkspNN`, a frame byte or halfword it found no local for, as the part of the local it lies in.
//!
//! m2c names every frame access by its own offset. A byte stored into a label buffer that a call also gets is
//! `unksp19 = c;` beside `f(&sp18)`, with `sp18` a four-byte word; the low byte of a word `sp18` read again is `unksp1B`.
//! Declared as words of their own, the stores are lost and the frame has the wrong locals.
//!
//! * The bytes of a word: every `unkspNN` that lies inside a scalar word and is only read is that word masked,
//!   `(sp18 & 0xFF)` for the last byte, `(u16) sp18` for the last halfword, `((u8 *) &sp18)[k]` for another.
//! * The bytes of a buffer: with a store through it, or past the word's end, the nearest local at or below it whose
//!   address a call takes is a byte buffer up to the next local that is not part of it: `u8 sp18[16]`, `sp18[1] = c;`. A
//!   scalar in between that is only set (the words of a string copied there) is part of it, `*(s32 *) &sp18[4] = v;`.
//!
//! The width of each access is the target's (`sb`, `lbu`, `lb`, `sh`, `lhu`, `lh` at that offset of `$sp`): m2c's name does not say it.
//! Case: an N64 model loader (KMC GCC 2.7.2 -O2 -g) that builds a 12-character name in the frame and patches three of its
//! characters.
//!
//! Rule capability considered: `{=hex(..)}` can subtract two offsets, but a rule cannot find which declared local
//! holds an offset, where the buffer ends, or which scalars between are only written.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_unknown_frame_bytes",
    families: &["m2c_unknown_frame_bytes"],
    needs: &["source", "name", "asm"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "m2c_unknown_frame_bytes";

type Text = Vec<char>;

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn hex(t: &str) -> Option<i64> {
    i64::from_str_radix(t, 16).ok()
}

/// What the target does at each frame offset: `(offset, type)`, only offsets of one narrow type.
fn accesses(asm: &[char]) -> BTreeMap<i64, &'static str> {
    let mut out: BTreeMap<i64, &'static str> = BTreeMap::new();
    let mut mixed = BTreeSet::new();
    for line in text(asm).lines() {
        let line = line.rfind("*/").map_or(line, |k| &line[k + 2..]);
        let mut parts = line.split_whitespace();
        let ty = match parts.next().unwrap_or("") {
            "sb" | "lbu" => "u8",
            "lb" => "s8",
            "sh" | "lhu" => "u16",
            "lh" => "s16",
            _ => continue,
        };
        let rest: String = parts.collect();
        let Some(place) = rest.split_once(',').and_then(|(_, p)| p.strip_suffix("($sp)")) else { continue };
        let Some(offset) = (match place.strip_prefix("0x") {
            Some(h) => hex(h),
            None => place.parse().ok(),
        }) else {
            continue;
        };
        if out.insert(offset, ty).is_some_and(|t| t != ty) {
            mixed.insert(offset);
        }
    }
    out.retain(|k, _| !mixed.contains(k));
    out
}

fn size(ty: &str) -> i64 {
    match ty {
        "s8" | "u8" => 1,
        "s16" | "u16" => 2,
        "f64" | "s64" | "u64" => 8,
        _ => 4,
    }
}

struct Local {
    name: String,
    ty: String,
    decl: (usize, usize),
}

struct Buffer {
    end: i64,
    members: BTreeSet<i64>,
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    build(source, name, asm).map(|c| vec![(cs(FAMILY), c)]).unwrap_or_default()
}

fn build(source: &[char], name: &[char], asm: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let (start, end) = (part.opening + 1, part.end);
    let clean = &part.clean;
    let all = |rx: &str| finditer(&re(rx), clean, start, end);
    let kinds = accesses(asm);
    // The frame's scalars, by offset; an array or record there ends a buffer.
    let mut locals: BTreeMap<i64, Local> = BTreeMap::new();
    let mut others: BTreeSet<i64> = BTreeSet::new();
    let mut unknown: BTreeMap<i64, (usize, usize)> = BTreeMap::new();
    for m in all(&format!(r"(?m)^[ \t]*(?P<t>{IDENT}(?: \**|[ \t]+))(?P<u>unk)?sp(?P<o>[0-9A-F]+)(?P<a>\[[^\];]*\][^;]*)?;[ \t]*\n")) {
        let offset = hex(&text(group(clean, &m, 3)))?;
        let decl = (m[0]?, m[1]?);
        if m[4].is_some() {
            unknown.insert(offset, decl);
        } else if m[8].is_some() {
            others.insert(offset);
        } else {
            let ty = text(group(clean, &m, 1)).trim().to_string();
            locals.insert(offset, Local { name: format!("sp{}", text(group(clean, &m, 3))), ty, decl });
        }
    }
    let uses: Vec<(usize, usize, i64)> = all(r"\bunksp(?P<o>[0-9A-F]+)\b")
        .iter()
        .filter_map(|m| Some((m[0]?, m[1]?, hex(&text(group(clean, m, 1)))?)))
        .filter(|u| !unknown.values().any(|d| d.0 <= u.0 && u.0 < d.1))
        .collect();
    if uses.is_empty() || uses.iter().any(|u| !kinds.contains_key(&u.2)) {
        return None;
    }
    let body = part.body();
    let set_after = re(r"^\s*(?:=(?!=)|\+\+|--|(?:[-+*/%&|^]|<<|>>)=)");
    let is_set = |s: usize, e: usize| {
        set_after.search(slice(clean, e, end), 0).is_some() || (s >= 2 && matches!(text(slice(clean, s - 2, s)).as_str(), "++" | "--"))
    };
    let taken = |n: &str| re(&format!(r"(?&)\s*{n}\b")).search(body, 0).is_some();
    let read = |l: &Local| {
        all(&format!(r"\b{}\b", l.name)).iter().any(|m| {
            let (s, e) = (m[0].unwrap_or(0), m[1].unwrap_or(0));
            !(l.decl.0 <= s && s < l.decl.1) && re(r"^\s*=(?!=)").search(slice(clean, e, end), 0).is_none()
        })
    };
    let mut buffers: BTreeMap<i64, Buffer> = BTreeMap::new();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut pending: Vec<(usize, usize, i64)> = vec![];
    let written: BTreeSet<i64> = uses.iter().filter(|u| is_set(u.0, u.1)).map(|u| u.2).collect();
    for &(s, e, at) in &uses {
        let ty = kinds[&at];
        let below = locals.range(..=at).next_back();
        if let Some((&b, l)) = below {
            // a part of one word, never stored on its own
            if at + size(ty) <= b + 4 && size(&l.ty) == 4 && l.ty != "f32" && !written.iter().any(|w| (b..b + 4).contains(w)) {
                let pointer = l.ty.ends_with('*');
                let value = match (at + size(ty) - b, ty) {
                    (4, "u8") if !pointer => format!("({} & 0xFF)", l.name),
                    (4, _) if !pointer => format!("({ty}) {}", l.name),
                    _ => format!("(({ty} *) &{})[{}]", l.name, (at - b) / size(ty)),
                };
                edits.push((s, e, cs(&value)));
                continue;
            }
        }
        // the buffer it lies in: the nearest local below whose address is taken, over scalars that are only set
        let mut base = None;
        for (&b, l) in locals.range(..=at).rev() {
            if taken(&l.name) {
                base = Some(b);
                break;
            }
            if read(l) {
                return None;
            }
        }
        let base = base?;
        if others.range(base..=at).next().is_some() {
            return None;
        }
        buffers.entry(base).or_insert(Buffer { end: 0, members: BTreeSet::new() });
        pending.push((s, e, at));
    }
    for (&b, buffer) in buffers.iter_mut() {
        let mut stop = others.range(b + 1..).next().copied();
        for (&o, l) in locals.range(b + 1..) {
            if stop.is_some_and(|s| s < o) {
                break;
            }
            if taken(&l.name) || read(l) {
                stop = Some(o);
                break;
            }
            buffer.members.insert(o);
        }
        let last = pending.iter().map(|p| p.2 + size(kinds[&p.2])).chain(buffer.members.iter().map(|m| m + 4)).max()?;
        // with nothing above it, what is known of it; its own frame slot is eight-aligned
        buffer.end = stop.unwrap_or(b + (last - b + 7) / 8 * 8);
        if buffer.end < last || buffer.end - b > 0x400 {
            return None;
        }
    }
    let element = |b: i64, at: i64, ty: &str| match ty {
        "u8" => format!("sp{b:X}[{:#x}]", at - b),
        _ => format!("*({ty} *) &sp{b:X}[{:#x}]", at - b),
    };
    for &(s, e, at) in &pending {
        let b = *buffers.range(..=at).next_back()?.0;
        edits.push((s, e, cs(&element(b, at, kinds[&at]))));
    }
    for (&b, buffer) in &buffers {
        let home = &locals[&b];
        edits.push((home.decl.0, home.decl.1, cs(&format!("    u8 {}[{:#x}];\n", home.name, buffer.end - b))));
        for m in all(&format!(r"(?P<amp>&\s*)?\b{}\b", home.name)) {
            let (s, e) = (m[0]?, m[1]?);
            if home.decl.0 <= s && s < home.decl.1 {
                continue;
            }
            edits.push((s, e, cs(&if m[2].is_some() { home.name.clone() } else { format!("*({} *) {}", home.ty, home.name) })));
        }
        for o in &buffer.members {
            let l = &locals[o];
            edits.push((l.decl.0, l.decl.1, vec![]));
            for m in all(&format!(r"\b{}\b", l.name)) {
                if !(l.decl.0 <= m[0]? && m[0]? < l.decl.1) {
                    edits.push((m[0]?, m[1]?, cs(&element(b, *o, &l.ty))));
                }
            }
        }
    }
    for d in unknown.values() {
        edits.push((d.0, d.1, vec![]));
    }
    edits.sort_by_key(|e| (e.0, e.1));
    if edits.windows(2).any(|w| w[1].0 < w[0].1) {
        return None;
    }
    let out = edit(source, &edits);
    (out != source).then_some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function, asm] = a else {
        return None;
    };
    match name {
        "m2c_unknown_frame_bytes.variants" => Some(list(&variants(&arg(source), &arg(function), &arg(asm)), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(source: &str, asm: &str) -> Option<String> {
        variants(&cs(source), &cs("f"), &cs(asm)).first().map(|c| c.1.iter().collect())
    }

    const LABEL: &str = "void f(s32 n) {
    s32 unksp19;
    s32 unksp22;
    s32 sp18;
    s32 sp1C;
    s32 sp20;
    s32 sp28;
    s32 sp2C;

    make(&sp18, n);
    sp18 = G0;
    sp1C = G1;
    sp20 = G2;
    unksp19 = n;
    unksp22 = 0x30;
    load(&sp18);
    save(&sp2C, sp28);
}
";

    #[test]
    fn bytes_stored_into_a_passed_buffer() {
        let out = child(LABEL, "sb $v0, 0x19($sp)\nsb $s0, 0x22($sp)\nsw $v0, 0x18($sp)\n").unwrap();
        assert!(out.contains("    u8 sp18[0x10];\n    s32 sp28;\n"), "{out}");
        assert!(out.contains("make(sp18, n);") && out.contains("load(sp18);"), "{out}");
        assert!(out.contains("*(s32 *) sp18 = G0;") && out.contains("*(s32 *) &sp18[0x4] = G1;"), "{out}");
        assert!(out.contains("sp18[0x1] = n;") && out.contains("sp18[0xa] = 0x30;") && !out.contains("unksp"), "{out}");
    }

    #[test]
    fn the_last_byte_of_a_word_is_the_word_masked() {
        let source = "s32 f(void) {\n    s32 unksp1B;\n    s32 sp18;\n\n    fill(&sp18);\n    return unksp1B >= 0xC1;\n}\n";
        let out = child(source, "lbu $v0, 0x1B($sp)\n").unwrap();
        assert!(out.contains("return (sp18 & 0xFF) >= 0xC1;") && !out.contains("unksp"), "{out}");
        // Without the target's access the width is not known.
        assert!(child(source, "lw $v0, 0x18($sp)\n").is_none());
    }

    #[test]
    fn nothing_where_a_scalar_between_is_read() {
        assert!(child(&LABEL.replace("save(&sp2C, sp28);", "save(&sp2C, sp1C);"), "sb $v0, 0x19($sp)\nsb $s0, 0x22($sp)\n").is_none());
    }
}
