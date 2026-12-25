//! Rust-only repair: a float local the target keeps in the frame although nothing forces it there (one `swc1` to a
//! frame slot, later `lwc1` from it, no call between and the slot's address never taken), written as a member of a
//! small record local.
//!
//! ```text
//!     f32 h;                                            struct { f32 x; f32 y; f32 z; } h;
//!     ...                                               ...
//!     h = a->z - b * 20.0f;                     ->      h.z = a->z - b * 20.0f;
//!     if (h > 0.0f) { c = -(k * h * h); }               if (h.z > 0.0f) { c = -(k * h.z * h.z); }
//!     ...                                               ...
//!     c += n * h;                                       c += n * h.z;
//! ```
//!
//! GCC 2.7.2 at -O2 keeps a scalar float in a register (and over a call in a saved one), so a draft's `f32 h;` has no
//! frame slot: the frame is short and every stack row is off. A record local is BLKmode and lives in memory: within a
//! block the stored value is still known in its register, and after a join it is loaded again, which is the target's
//! `swc1 $ft0, 0x40($sp)` ... `lwc1 $fv0, 0x40($sp)`. Case: a 351-instruction car force update (KMC GCC 2.7.2 -O2):
//! 2513 -> 2195 with the frame's size exact; the first or second member, or a five-float array, scored 2205 to 2223.
//!
//! Which local: one named for the slot (`sp40`, as m2c names it) when the function has it; otherwise each float local
//! (at most four) that is declared at the head of the function, set by exactly one plain assignment, read at least
//! twice and never address-taken, one child each. Which member: records are aligned to 8 bytes in the frame, so the
//! slot is the third float of a record that starts 8 bytes below it, or the second of one that starts 4 below.
//!
//! Faithfulness: the member is a float like the local was and every mention is rewritten, so the child computes what
//! the draft did. The library only proposes; the judge decides.
//!
//! Why not a rule: the evidence is in the listing's order (the one store, the loads after it, no `jal` between, no
//! `addiu` taking the slot's address, the slot below the saved registers), which `asm_matches` cannot count, and the
//! member follows from the slot's offset.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_held_float_record_member",
    families: &["frame_held_float_record_member"],
    needs: &["source", "name", "asm"],
    order: 161,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "frame_held_float_record_member";
const MOST: usize = 4;

type Text = Vec<char>;

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

fn width(ty: &str) -> Option<i64> {
    match ty {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "f32" | "int" | "long" | "float" => Some(4),
        "s64" | "u64" | "f64" | "double" => Some(8),
        _ => None,
    }
}

fn frame_place(place: &str) -> Option<i64> {
    let inner = place.trim().strip_suffix("($sp)")?;
    if inner.is_empty() { Some(0) } else { number(inner) }
}

/// The frame offsets of floats that are stored once and loaded afterwards with no call between, in a slot whose
/// address is never taken and that lies between the outgoing arguments and the saved registers.
fn held_slots(asm: &[char]) -> Vec<i64> {
    let asm = text(asm);
    let mut stores: Vec<(i64, usize)> = vec![];
    let mut loads: Vec<(i64, usize)> = vec![];
    let mut calls: Vec<usize> = vec![];
    let mut addressed: Vec<i64> = vec![];
    let mut other: Vec<i64> = vec![];
    let mut saved: Option<i64> = None;
    let mut kept: Vec<String> = vec![];
    for (at, line) in asm.lines().enumerate() {
        let line = match line.rfind("*/") {
            Some(k) => &line[k + 2..],
            None => line,
        };
        let mut parts = line.split_whitespace();
        let op = parts.next().unwrap_or("");
        let rest: String = parts.collect();
        let args: Vec<&str> = rest.split(',').collect();
        match (op, args.as_slice()) {
            ("jal" | "jalr" | "bal", _) => calls.push(at),
            ("addiu" | "addi" | "daddiu", [_, "$sp", k]) => addressed.extend(number(k)),
            ("swc1", [_, place]) => stores.extend(frame_place(place).map(|n| (n, at))),
            ("lwc1", [_, place]) => loads.extend(frame_place(place).map(|n| (n, at))),
            (_, [reg, place]) => {
                let Some(n) = frame_place(place) else { continue };
                let keeps = matches!(*reg, "$ra" | "$fp" | "$s8") || reg.starts_with("$s") || reg.starts_with("$fs");
                // (a register's first store is its save; later ones pass it as an argument)
                if keeps && matches!(op, "sw" | "sd" | "sdc1") && !kept.iter().any(|k| k == reg) {
                    kept.push(reg.to_string());
                    saved = Some(saved.map_or(n, |s| s.min(n)));
                } else {
                    other.push(n);
                }
            }
            _ => {}
        }
    }
    let Some(saved) = saved else { return vec![] };
    let mut out: Vec<i64> = vec![];
    for &(n, at) in &stores {
        if n < 0x10 || n >= saved || n % 4 != 0 || out.contains(&n) {
            continue;
        }
        if stores.iter().filter(|s| s.0 == n).count() != 1 || other.contains(&n) {
            continue;
        }
        let read: Vec<usize> = loads.iter().filter(|l| l.0 == n).map(|l| l.1).collect();
        let Some(&first) = read.iter().min() else { continue };
        if first < at || calls.iter().any(|&c| at < c && c < first) {
            continue;
        }
        if addressed.iter().any(|&a| a <= n && n - a < 0x100) {
            continue;
        }
        out.push(n);
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    build(source, name, asm).unwrap_or_default()
}

fn build(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let slots = held_slots(asm);
    let &slot = slots.first()?;
    let part = view(source, name)?;
    let (start, end) = (part.opening + 1, part.end);
    let clean = &part.clean;
    let all = |rx: &str| finditer(&re(rx), clean, start, end);
    // The float locals declared at the head of the function, one a line.
    let head = re(r"\A(?:[ \t]*\n|[ \t]*[A-Za-z_][^;{}()=\n]*;[ \t]*\n)*").search(&clean[start..end], 0)?;
    let head_end = start + head[1]?;
    let mut locals: Vec<(String, (usize, usize))> = vec![];
    for m in finditer(&re(&format!(r"(?m)^(?P<lead>[ \t]*)(?:f32|float)[ \t]+(?P<n>{IDENT});")), clean, start, head_end) {
        locals.push((text(group(clean, &m, 2)), (m[0]?, m[1]?)));
    }
    // A record or array local may already be what holds the slot: only one whose name gives its place elsewhere is
    // let through, and a function that declares a record in its body is left alone.
    if re(r"\b(?:struct|union)\b").search(&clean[start..end], 0).is_some() {
        return None;
    }
    let scalar = r"(?:(?:un)?signed[ \t]+)?(?:[suf](?:8|16|32|64)|char|short|int|long|float|double|void|M2C_UNK\w*)";
    let line = re(&format!(
        r"^[ \t]*(?:(?P<s>{scalar})(?P<p>[ \t]*\*+)?|(?P<t>{IDENT})[ \t]*\*+)[ \t]*(?P<n>{IDENT})(?P<d>\[(?P<c>0x[0-9A-Fa-f]+|\d+)\])?;[ \t]*$"
    ));
    for row in text(&clean[start..head_end]).lines() {
        if row.trim().is_empty() {
            continue;
        }
        let row = cs(row);
        let m = line.search(&row, 0)?;
        if m[10].is_none() {
            continue;
        }
        let get = |k: usize| text(group(&row, &m, k));
        let at = get(4).strip_prefix("sp").and_then(|h| i64::from_str_radix(h, 16).ok())?;
        let size = if m[4].is_some() { 4 } else { width(&get(1))? };
        if at <= slot && slot < at + size * number(&get(6))? {
            return None;
        }
    }
    let named = format!("sp{slot:X}");
    if locals.iter().any(|l| l.0 == named) {
        locals.retain(|l| l.0 == named);
    }
    let member = if slot % 8 == 0 { "z" } else { "y" };
    let mut out: Vec<(Text, Text)> = vec![];
    for (n, decl) in &locals {
        if out.len() == MOST {
            break;
        }
        let mentions = all(&format!(r"(?<![\w.>])\b{n}\b(?!\s*(?:\(|\.|->|\[))"));
        let every = all(&format!(r"\b{n}\b"));
        // (the declaration is one of them)
        if every.len() != mentions.len() || mentions.len() < 4 {
            continue;
        }
        let sets = all(&format!(r"(?<![\w.>])\b{n}\s*=(?!=)"));
        let steps = all(&format!(
            r"(?&)\s*{n}\b|\b{n}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)=)|(?:\+\+|--)\s*{n}\b|(?m:^[ \t]*[A-Za-z_][\w \t*]*[ \t*]{n}\s*=)"
        ));
        if sets.len() != 1 || !steps.is_empty() {
            continue;
        }
        // (a plain statement of its own, not part of a condition or a chain)
        let set_at = sets[0][0]?;
        let before = clean[start..set_at].iter().rev().find(|c| !matches!(c, ' ' | '\t')).copied();
        if !matches!(before, Some('\n' | '{' | '}' | ';')) {
            continue;
        }
        let lead: String = clean[decl.0..decl.1].iter().take_while(|c| matches!(c, ' ' | '\t')).collect();
        let mut edits: Vec<(usize, usize, Text)> =
            vec![(decl.0, decl.1, cs(&format!("{lead}struct {{ f32 x; f32 y; f32 z; }} {n};")))];
        for m in &mentions {
            let (s, e) = (m[0]?, m[1]?);
            if s >= decl.0 && e <= decl.1 {
                continue;
            }
            edits.push((s, e, cs(&format!("{n}.{member}"))));
        }
        let child = edit(source, &edits);
        if child != source {
            out.push((cs(FAMILY), child));
        }
    }
    (!out.is_empty()).then_some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function, asm] = a else {
        return None;
    };
    if name != "frame_held_float_record_member.variants" {
        return None;
    }
    Some(list(&variants(&arg(source), &arg(function), &arg(asm)), |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "addiu $sp, $sp, -0x58\nsw $ra, 0x50($sp)\nsw $s0, 0x48($sp)\nsw $s0, 0x14($sp)\njal g\nswc1 $fv0, 0x10($sp)\nsub.s $ft0, $ft0, $fv0\nswc1 $ft0, 0x40($sp)\nbeqz $v0, .L1\nnop\nlwc1 $fv0, 0x40($sp)\njr $ra\naddiu $sp, $sp, 0x58\n";
    const SRC: &str = "void f(Car *car) {\n    f32 h;\n    f32 k;\n    s32 i;\n\n    g(car);\n    h = car->z - car->m * 20.0f;\n    if (h > 0.0f) {\n        k = 1.0f;\n    } else {\n        k = 2.0f;\n    }\n    car->f = k * h * h;\n}\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|(_, t)| text(t)).collect()
    }

    #[test]
    fn a_float_held_in_the_frame_becomes_a_record_member() {
        let got = run(SRC, ASM);
        assert_eq!(got.len(), 1, "{got:?}");
        let got = &got[0];
        assert!(got.contains("    struct { f32 x; f32 y; f32 z; } h;\n    f32 k;"), "{got}");
        assert!(got.contains("h.z = car->z - car->m * 20.0f;") && got.contains("if (h.z > 0.0f)"), "{got}");
        assert!(got.contains("car->f = k * h.z * h.z;"), "{got}");
    }

    #[test]
    fn the_local_named_for_the_slot_is_the_one() {
        let src = SRC.replace("f32 k;", "f32 sp44;\n    f32 q;").replace("    g(car);\n", "    g(car);\n    q = car->a;\n    sp44 = car->b;\n    car->c = q * q + sp44 * sp44;\n");
        let asm = ASM.replace("0x40($sp)", "0x44($sp)");
        let got = run(&src, &asm);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains("struct { f32 x; f32 y; f32 z; } sp44;") && got[0].contains("sp44.y = car->b;"), "{}", got[0]);
        assert!(got[0].contains("car->c = q * q + sp44.y * sp44.y;") && got[0].contains("    f32 h;"), "{}", got[0]);
    }

    #[test]
    fn nothing_without_the_store_and_reload() {
        // a call between the store and the load: a value kept over the call
        assert!(run(SRC, &ASM.replace("beqz $v0, .L1", "jal g")).is_empty());
        // never loaded: an outgoing argument
        assert!(run(SRC, &ASM.replace("lwc1 $fv0, 0x40($sp)\n", "")).is_empty());
        // the slot's address is taken: a local that is already in memory
        assert!(run(SRC, &ASM.replace("sub.s $ft0, $ft0, $fv0", "addiu $a0, $sp, 0x38")).is_empty());
        // stored twice
        assert!(run(SRC, &ASM.replace("sub.s $ft0, $ft0, $fv0", "swc1 $ft1, 0x40($sp)")).is_empty());
    }

    #[test]
    fn leaves_a_function_whose_records_or_arrays_may_hold_the_slot() {
        assert!(run(&SRC.replace("f32 k;", "f32 k;\n    Vec3 v;"), ASM).is_empty());
        assert!(run(&SRC.replace("f32 k;", "f32 k;\n    f32 sp38[3];"), ASM).is_empty());
        assert!(run(&SRC.replace("f32 k;", "f32 k;\n    f32 pts[3];"), ASM).is_empty());
        assert_eq!(run(&SRC.replace("f32 k;", "f32 k;\n    f32 sp20[3];\n    Car *other;"), ASM).len(), 1);
        // its own child
        let child = run(SRC, ASM).remove(0);
        assert!(run(&child, ASM).is_empty());
    }

    #[test]
    fn leaves_locals_it_cannot_follow() {
        // address-taken, set twice, or read once
        let src = "void f(Car *car) {\n    f32 a;\n    f32 b;\n    f32 c;\n\n    a = car->z;\n    g(&a);\n    b = a * a;\n    b = b + a;\n    c = b * b;\n    car->f = c + b;\n}\n";
        assert!(run(src, ASM).is_empty());
    }
}
