//! Rust-only repair: a frame record (`typedef struct { void *sp18; u32 pad18; ... } stack_locals;`, one field per
//! target stack slot, named by its offset) that is missing the target's dead slot-to-slot copies, and that one arm
//! borrowed as a scratch variable.
//!
//! In an N64 game built with SN GCC 2.8.1 `-G0 -mips3 -O2`, a 38-instruction method stores a pointer into four frame
//! slots, passes the address of a fifth to a call, and after it copies two slots into two others (`lw $v0, 0x28($sp)`
//! ... `sw $v0, 0x20($sp)`, `lw $v1, 0x18($sp)` ... `sw $v1, 0x10($sp)`): iterator copies nobody reads, kept because
//! GCC 2.x has no dead-store pass for locals that live in memory. Its saved draft had the record without the lowest
//! slot (`0x10`) and without the second copy, so the frame came out 8 bytes short; and its other arm wrote its
//! pointer through `frame.sp28`, a store the target never makes. Each fix alone left the other's rows (492 -> 105 with
//! the slot; the scratch store alone moved nothing), so both go in one child (byte-identical, 492 -> 0).
//!
//! Read from the target: a copy is `lw $r, Y($sp)` followed by `sw $r, M($sp)` with nothing writing `$r` in between,
//! where the record has `spY` and lacks `spM`. The child declares `spM` (the type of `spY`, padded like its
//! neighbours) in offset order and writes `frame.spM = frame.spY;` after the statement that assigns the slot the
//! target stored just before. A field assigned more often in the source than the target stores its slot gets its
//! extra assignments moved to a fresh local when the value is only read in the same block and the record's address
//! is not taken there (a scratch use, not a slot). A hypothesis about the original from one function, not a
//! controlled study.

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_record_copy_slots",
    families: &["frame_record_copy_slots"],
    needs: &["source", "name", "asm"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "frame_record_copy_slots";

type Text = Vec<char>;

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Target instructions as (mnemonic, operands without spaces).
fn instructions(asm: &str) -> Vec<(String, Vec<String>)> {
    let mut out = vec![];
    for raw in asm.lines() {
        let line = raw.split('#').next().unwrap_or("").split("//").next().unwrap_or("");
        let line = match (line.find("/*"), line.find("*/")) {
            (Some(a), Some(b)) if a < b => format!("{}{}", &line[..a], &line[b + 2..]),
            _ => line.to_string(),
        };
        let line = line.trim();
        if line.is_empty() || line.ends_with(':') || line.starts_with('.') || line.starts_with("glabel") || line.starts_with("endlabel") {
            continue;
        }
        let mut words = line.splitn(2, char::is_whitespace);
        let op = words.next().unwrap_or("").to_string();
        let ops = words.next().unwrap_or("").split(',').map(|o| o.trim().replace(' ', "")).filter(|o| !o.is_empty()).collect();
        out.push((op, ops));
    }
    out
}

fn number(t: &str) -> Option<i64> {
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let v = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => t.parse::<i64>().ok()?,
    };
    Some(if neg { -v } else { v })
}

/// `off($sp)` as the offset.
fn sp_slot(o: &str) -> Option<i64> {
    let open = o.find('(')?;
    if &o[open..] != "($sp)" && &o[open..] != "(sp)" && &o[open..] != "($29)" {
        return None;
    }
    if open == 0 {
        Some(0)
    } else {
        number(&o[..open])
    }
}

/// Whether instruction `i` writes register `r` (its first operand, for everything but stores and branches).
fn writes(op: &str, ops: &[String], r: &str) -> bool {
    if op.starts_with('s') && (op.len() <= 3) && ops.len() == 2 && ops[1].contains('(') {
        return false; // sw/sh/sb/sd/swc1
    }
    if op.starts_with('b') || op == "j" || op == "jr" || op == "nop" {
        return false;
    }
    if op == "jal" || op == "jalr" {
        return ["$v0", "$v1", "$a0", "$a1", "$a2", "$a3", "$t0", "$t1", "$t2", "$t3", "$t4", "$t5", "$t6", "$t7", "$t8", "$t9", "$at", "$ra"]
            .contains(&r);
    }
    ops.first().map(|o| o == r).unwrap_or(false)
}

struct Record {
    /// Byte span of the struct body between its braces.
    body: (usize, usize),
    /// offset -> (field type, field name), in declaration order of the offsets.
    fields: BTreeMap<i64, (String, String)>,
    /// The padding declaration that follows a field, as written after the first field (`u32 pad18;`).
    pad_type: Option<String>,
}

fn slot_name(name: &str) -> Option<i64> {
    let h = name.strip_prefix("sp")?;
    if h.is_empty() || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    i64::from_str_radix(h, 16).ok()
}

/// The `typedef struct { ... } NAME;` named `name` in `text`.
fn record(text: &str, name: &str) -> Option<Record> {
    let tail = format!("}} {name};");
    let close = text.find(&tail)?;
    let open = text[..close].rfind('{')?;
    if !text[..open].trim_end().ends_with("typedef struct") {
        return None;
    }
    let mut fields = BTreeMap::new();
    let mut pad_type = None;
    for decl in text[open + 1..close].split(';') {
        let decl = decl.trim();
        if decl.is_empty() {
            continue;
        }
        let at = decl.rfind(|c: char| !ident_char(c))? + 1;
        let (ty, field) = (decl[..at].trim().to_string(), decl[at..].to_string());
        if let Some(o) = slot_name(&field) {
            fields.insert(o, (ty, field));
        } else if field.starts_with("pad") && pad_type.is_none() {
            pad_type = Some(ty);
        }
    }
    if fields.len() < 2 {
        return None;
    }
    Some(Record { body: (open + 1, close), fields, pad_type })
}

/// Occurrences of `VAR.field` as whole tokens in `text[from..to]`.
fn uses(text: &str, var: &str, field: &str, from: usize, to: usize) -> Vec<usize> {
    let pat = format!("{var}.{field}");
    let mut out = vec![];
    let mut at = from;
    while let Some(p) = text[at..to].find(&pat) {
        let s = at + p;
        let e = s + pat.len();
        let before = text[..s].chars().last().map(|c| !ident_char(c) && c != '.').unwrap_or(true);
        let after = text[e..].chars().next().map(|c| !ident_char(c)).unwrap_or(true);
        if before && after {
            out.push(s);
        }
        at = e;
    }
    out
}

/// Whether the use at `s` is an assignment `VAR.field = ...` (not `==`).
fn assigned(text: &str, s: usize, len: usize) -> bool {
    let rest = text[s + len..].trim_start();
    rest.starts_with('=') && !rest.starts_with("==")
}

/// End of the statement containing `at` (just past its `;`).
fn statement_end(text: &str, at: usize) -> Option<usize> {
    text[at..].find(';').map(|p| at + p + 1)
}

/// End of the innermost block containing `at` (the position of its closing brace).
fn block_end(text: &str, at: usize, limit: usize) -> usize {
    let mut depth = 0i32;
    for (i, c) in text[at..limit].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                if depth == 0 {
                    return at + i;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    limit
}

/// `variants(source, name, asm)`: the record's missing copy slots and its scratch uses, together and apart.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if source.iter().any(|c| !c.is_ascii()) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let text: String = part.clean.iter().collect();
    let raw: String = source.iter().collect();
    let (open, end) = (part.opening + 1, part.end.saturating_sub(1));
    // The record variable: `TYPE VAR;` in the body, TYPE a typedef'd record of spXX fields.
    let body = &text[open..end];
    let mut found = None;
    for line in body.lines() {
        let words: Vec<&str> = line.trim().trim_end_matches(';').split_whitespace().collect();
        if words.len() == 2 && line.trim().ends_with(';') && words.iter().all(|w| w.chars().all(ident_char)) {
            if let Some(r) = record(&text[..part.opening], words[0]) {
                found = Some((r, words[1].to_string(), line.trim().to_string()));
                break;
            }
        }
    }
    let Some((rec, var, decl_line)) = found else { return vec![] };
    let ins = instructions(&asm.iter().collect::<String>());
    // Target slot stores, in order: (index, register, offset).
    let stores: Vec<(usize, String, i64)> = ins
        .iter()
        .enumerate()
        .filter(|(_, (op, ops))| op == "sw" && ops.len() == 2)
        .filter_map(|(i, (_, ops))| sp_slot(&ops[1]).map(|o| (i, ops[0].clone(), o)))
        .collect();
    let mut body_edits: Vec<(usize, usize, String)> = vec![];
    let mut record_edits: Vec<(usize, usize, String)> = vec![];
    let mut copy_edits: Vec<(usize, usize, String)> = vec![];
    // 1. Missing copy slots.
    let mut added = std::collections::BTreeSet::new();
    for (k, (i, r, m)) in stores.iter().enumerate() {
        if rec.fields.contains_key(m) || added.contains(m) || *m < 0x10 || r == "$ra" || r.starts_with("$s") || *m > *rec.fields.keys().last().unwrap() + 8 {
            continue;
        }
        // The value: the latest earlier write of `r` must be a load of a record slot.
        let Some(j) = (0..*i).rev().find(|&j| writes(&ins[j].0, &ins[j].1, r)) else { continue };
        let (op, ops) = &ins[j];
        let Some(y) = (if op == "lw" && ops.len() == 2 { sp_slot(&ops[1]) } else { None }) else { continue };
        let Some((ty, _)) = rec.fields.get(&y) else { continue };
        // Where: after the source statement that assigns the slot the target stored just before.
        let Some(z) = stores[..k].iter().rev().map(|s| s.2).find(|o| rec.fields.contains_key(o)) else { continue };
        let zname = &rec.fields[&z].1;
        let assigns: Vec<usize> =
            uses(&text, &var, zname, open, end).into_iter().filter(|&s| assigned(&text, s, var.len() + 1 + zname.len())).collect();
        if assigns.len() != 1 {
            continue;
        }
        let Some(after) = statement_end(&text, assigns[0]) else { continue };
        let line_start = text[..assigns[0]].rfind('\n').map_or(0, |p| p + 1);
        let indent: String = text[line_start..assigns[0]].chars().take_while(|c| c.is_whitespace()).collect();
        let field = format!("sp{m:X}");
        let yname = &rec.fields[&y].1;
        copy_edits.push((after, after, format!("\n{indent}{var}.{field} = {var}.{yname};")));
        // The declaration, before the first field above it (or at the end).
        let pad = rec.pad_type.as_ref().map(|t| format!(" {t} pad{m:X};")).unwrap_or_default();
        let sep = if ty.ends_with('*') { "" } else { " " };
        let decl = format!("{ty}{sep}{field};{pad} ");
        let pos = match rec.fields.range(m..).next() {
            Some((_, (_, fname))) => {
                let inner = &text[rec.body.0..rec.body.1];
                let Some(q) = inner.find(&format!("{fname};")) else { continue };
                let start = inner[..q].rfind(';').map_or(0, |p| p + 1);
                let lead = inner[start..q].len() - inner[start..q].trim_start().len();
                rec.body.0 + start + lead
            }
            None => rec.body.1,
        };
        record_edits.push((pos, pos, decl));
        added.insert(*m);
    }
    body_edits.extend(copy_edits);
    // 2. Scratch uses: more source assignments of a field than target stores of its slot.
    let mut scratch_edits: Vec<(usize, usize, String)> = vec![];
    let mut locals = vec![];
    for (o, (ty, field)) in &rec.fields {
        let target = stores.iter().filter(|s| s.2 == *o).count();
        let flen = var.len() + 1 + field.len();
        let all = uses(&text, &var, field, open, end);
        let assigns: Vec<usize> = all.iter().copied().filter(|&s| assigned(&text, s, flen)).collect();
        if assigns.len() <= target {
            continue;
        }
        let mut chosen = vec![];
        for &a in &assigns {
            let stop = block_end(&text, a, end);
            let next_assign = assigns.iter().copied().find(|&b| b > a).unwrap_or(end).min(stop);
            let span = &text[a..next_assign];
            if span.contains(&format!("&{var}")) {
                continue;
            }
            // The value must not be read past the block (another arm's slot use).
            if next_assign == stop && uses(&text, &var, field, stop, end).iter().any(|&u| !assigned(&text, u, flen)) {
                continue;
            }
            chosen.push((a, next_assign));
        }
        if chosen.is_empty() || chosen.len() > assigns.len() - target {
            continue;
        }
        let local = format!("{field}_v");
        if text[open..end].contains(&local) {
            continue;
        }
        for (a, b) in chosen {
            for u in uses(&text, &var, field, a, b) {
                scratch_edits.push((u, u + flen, local.clone()));
            }
        }
        let sep = if ty.ends_with('*') { "" } else { " " };
        locals.push(format!("{ty}{sep}{local};"));
    }
    if !locals.is_empty() {
        let at = open + text[open..end].find(&decl_line).unwrap();
        let line_start = text[..at].rfind('\n').map_or(0, |p| p + 1);
        let indent: String = text[line_start..at].chars().take_while(|c| c.is_whitespace()).collect();
        let decls: String = locals.iter().map(|l| format!("{indent}{l}\n")).collect();
        scratch_edits.push((line_start, line_start, decls));
    }
    let apply = |edits: &[(usize, usize, String)]| -> Option<Text> {
        if edits.is_empty() {
            return None;
        }
        let mut e = edits.to_vec();
        e.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        let mut out = raw.clone();
        let mut last = usize::MAX;
        for (s, t, r) in e {
            if t > last {
                return None;
            }
            out.replace_range(s..t, &r);
            last = s;
        }
        Some(cs(&out))
    };
    let mut slots = record_edits.clone();
    slots.extend(body_edits.clone());
    let mut both = slots.clone();
    both.extend(scratch_edits.clone());
    let mut out = vec![];
    for edits in [both, slots, scratch_edits] {
        if let Some(t) = apply(&edits) {
            if t != source && !out.iter().any(|(_, o): &(Text, Text)| *o == t) {
                out.push((cs(FAMILY), t));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_record_copy_slots.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("frame_record_copy_slots.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = concat!(
        "void g(void *, void **);\n",
        "typedef struct { void *sp18; u32 pad18; void *sp20; u32 pad20; void *sp28; u32 pad28; void *sp30; u32 pad30; void *sp38; u32 pad38; } stack_locals;\n",
        "void f(void *arg0, void *arg1) {\n    void *t;\n    stack_locals frame;\n\n",
        "    if (*(void **)((u8 *)arg0 + 0x14) == NULL) {\n        t = *(void **)((u8 *)arg0 + 0x14);\n",
        "        frame.sp38 = (u8 *)arg0 + 8;\n        frame.sp18 = t;\n        frame.sp30 = t;\n        frame.sp28 = t;\n",
        "        g(t, &frame.sp38);\n        frame.sp20 = frame.sp28;\n    } else {\n",
        "        frame.sp28 = *(void **)((u8 *)arg0 + 0x14);\n        g(frame.sp28, NULL);\n    }\n}\n",
    );

    const ASM: &str = "addiu $sp, $sp, -0x48\nsw $s0, 0x40($sp)\nsw $ra, 0x44($sp)\nlw $a0, 0x14($s0)\naddiu $a1, $sp, 0x38\n\
sw $v0, 0x38($sp)\nsw $a0, 0x18($sp)\nsw $a0, 0x30($sp)\njal g\nsw $a0, 0x28($sp)\nlw $v0, 0x28($sp)\nlw $v1, 0x18($sp)\n\
sw $v0, 0x20($sp)\nj .L1\nsw $v1, 0x10($sp)\nlw $a0, 0x14($s0)\njal g\nmove $a1, $zero\n.L1:\nlw $ra, 0x44($sp)\n\
lw $s0, 0x40($sp)\njr $ra\naddiu $sp, $sp, 0x48\n";

    #[test]
    fn adds_the_copy_slot_and_moves_the_scratch_use_to_a_local() {
        let v = variants(&cs(SOURCE), &cs("f"), &cs(ASM));
        assert_eq!(v.len(), 3, "{:?}", v.iter().map(|x| x.1.iter().collect::<String>()).collect::<Vec<_>>());
        let t: String = v[0].1.iter().collect();
        assert!(t.contains("typedef struct { void *sp10; u32 pad10; void *sp18;"), "{t}");
        assert!(t.contains("        frame.sp20 = frame.sp28;\n        frame.sp10 = frame.sp18;\n"), "{t}");
        assert!(t.contains("    void *sp28_v;\n    stack_locals frame;"), "{t}");
        assert!(t.contains("        sp28_v = *(void **)((u8 *)arg0 + 0x14);\n        g(sp28_v, NULL);"), "{t}");
        // The then arm keeps its slot: the record's address is taken there.
        assert!(t.contains("        frame.sp28 = t;\n"), "{t}");
    }

    #[test]
    fn declines_without_a_record_or_a_copy() {
        let plain = SOURCE.replace("stack_locals frame;", "int frame;");
        assert!(variants(&cs(&plain), &cs("f"), &cs(ASM)).is_empty());
        // No copy into a missing slot and one store per assignment: nothing to do.
        let asm = ASM.replace("sw $v1, 0x10($sp)\n", "nop\n").replace("lw $a0, 0x14($s0)\njal g", "sw $a0, 0x28($sp)\njal g");
        assert!(variants(&cs(SOURCE), &cs("f"), &cs(&asm)).is_empty());
    }
}
