//! Rust-only repair: lay a local record out at the stack offsets the target stores its members to.
//!
//! m2c and agents often write a reply or request record passed by address (`f(&s, 0x10, 1)`) as a packed guess,
//! `struct { u8 a; u16 b; u32 c; } s;`, when the target's members sit further apart: the target passes
//! `addiu $a0, $sp, 0x10` and stores `sb 0x14($sp)`, `sh 0x16($sp)`, `sw 0x1C($sp)`, so the record has a 4-byte header
//! before `a` and a word before `c`, and its 16 bytes make a frame 8 bytes larger than the guess's (a libultra rmon
//! reply, SN 2.8.1: 406 -> 0 with a store-order swap; no other family moves the members, since every
//! frame-size family only adds unused padding outside the record). This reads the record's base from the
//! `addiu $aN, $sp, K` that passes its address, the stack stores at or above K, assigns them to the members by width in
//! declaration order, and writes the record with `u8 padN[k]` members so each member lands at its target offset,
//! plus a tail pad up to the call's length argument when one is a literal.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "local_record_target_offsets",
    families: &["local_record_target_offsets"],
    needs: &["source", "name", "asm"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "local_record_target_offsets";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn num(t: &str) -> Option<i64> {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

fn type_size(ty: &str) -> Option<i64> {
    let ty = ty.trim();
    if ty.ends_with('*') {
        return Some(4);
    }
    let base = ty.trim_start_matches("volatile ").trim_start_matches("unsigned ").trim_start_matches("signed ").trim();
    Some(match base {
        "u8" | "s8" | "char" => 1,
        "u16" | "s16" | "short" => 2,
        "u32" | "s32" | "int" | "f32" | "float" | "long" => 4,
        "u64" | "s64" | "f64" | "double" => 8,
        _ => return None,
    })
}

/// Stack stores of the target (offset, width), excluding saved registers.
fn stack_stores(asm: &str) -> Vec<(i64, i64)> {
    let mut out = vec![];
    for line in asm.lines() {
        let l = line.trim();
        let mut parts = l.splitn(2, char::is_whitespace);
        let op = parts.next().unwrap_or("");
        let width = match op {
            "sb" => 1,
            "sh" => 2,
            "sw" | "swc1" => 4,
            "sd" | "sdc1" => 8,
            _ => continue,
        };
        let rest: String = parts.next().unwrap_or("").chars().filter(|c| !c.is_whitespace()).collect();
        let Some((reg, addr)) = rest.split_once(',') else { continue };
        let reg = reg.to_ascii_lowercase();
        if reg == "$ra" || reg == "$fp" || (reg.starts_with("$s") && reg != "$sp") {
            continue;
        }
        let addr = addr.to_ascii_lowercase();
        let Some(off) = addr.strip_suffix("($sp)") else { continue };
        let off = if off.is_empty() { Some(0) } else { num(off) };
        if let Some(off) = off {
            out.push((off, width));
        }
    }
    out
}

/// `addiu $aN, $sp, K` bases: (argument index, K).
fn frame_bases(asm: &str) -> Vec<(usize, i64)> {
    let mut out = vec![];
    for line in asm.lines() {
        let l: String = line.trim().to_ascii_lowercase();
        let Some(rest) = l.strip_prefix("addiu") else { continue };
        let rest: String = rest.chars().filter(|c| !c.is_whitespace()).collect();
        let f: Vec<&str> = rest.split(',').collect();
        if f.len() == 3 && f[1] == "$sp" && f[0].starts_with("$a") {
            if let (Ok(a), Some(k)) = (f[0][2..].parse::<usize>(), num(f[2])) {
                out.push((a, k));
            }
        }
    }
    out
}

/// The record's new body, or None when the stores do not fit the members.
fn layout(members: &[(String, String, i64)], stores: &[(i64, i64)], base: i64, length: Option<i64>) -> Option<(String, Vec<usize>)> {
    let mut offsets = vec![];
    let mut chosen = vec![];
    let mut used = vec![false; stores.len()];
    let mut floor = base;
    for (_, _, size) in members {
        // the next unused store of this width at or above the previous member's end
        let mut best: Option<usize> = None;
        for (i, &(off, w)) in stores.iter().enumerate() {
            if used[i] || w != *size || off < floor {
                continue;
            }
            if best.map_or(true, |b| off < stores[b].0) {
                best = Some(i);
            }
        }
        let i = best?;
        used[i] = true;
        chosen.push(i);
        offsets.push(stores[i].0 - base);
        floor = stores[i].0 + size;
    }
    let mut body = String::new();
    let mut cur = 0i64;
    let mut pads = 0;
    let mut changed = false;
    for ((ty, name, size), rel) in members.iter().zip(&offsets) {
        let aligned = (cur + size - 1) / size * size;
        if *rel < cur || rel % size != 0 {
            return None;
        }
        if aligned != *rel {
            body.push_str(&format!(" u8 pad{pads}[{}];", rel - cur));
            pads += 1;
            changed = true;
        }
        body.push_str(&format!(" {ty} {name};"));
        cur = rel + size;
    }
    let max_align = members.iter().map(|m| m.2).max().unwrap_or(1);
    let natural_end = (cur + max_align - 1) / max_align * max_align;
    if let Some(len) = length {
        if len > natural_end && len - cur <= 0x100 {
            body.push_str(&format!(" u8 pad{pads}[{}];", len - cur));
            changed = true;
        }
    }
    if changed {
        Some((format!("{body} "), chosen))
    } else {
        None
    }
}

/// The first run of two or more adjacent `var.m = <literal>;` statements, rewritten in the order the target stores
/// those members (`rank`: member and its store's index in the target), or None when it is already in that order.
fn literal_run_order(source: &[char], from: usize, end: usize, var: &str, rank: &[(String, usize)]) -> Option<(usize, usize, Vec<char>)> {
    let stmt = re(&format!(r"\b{var}\s*\.\s*(\w+)\s*=\s*(?:0x[0-9A-Fa-f]+|-?\d+)[uUlL]*\s*;"));
    let mut runs: Vec<Vec<(usize, usize, String)>> = vec![];
    let mut at = from;
    while let Some(m) = stmt.search(source, at) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        if b > end {
            break;
        }
        let member = st(&source[m[2].unwrap()..m[3].unwrap()]);
        let joins = runs.last().and_then(|r| r.last()).map_or(false, |l| source[l.1..a].iter().all(|c| c.is_whitespace()));
        if joins {
            runs.last_mut().unwrap().push((a, b, member));
        } else {
            runs.push(vec![(a, b, member)]);
        }
        at = b;
    }
    for run in runs.into_iter().filter(|r| r.len() >= 2) {
        let key = |m: &str| rank.iter().find(|r| r.0 == m).map(|r| r.1);
        if run.iter().any(|r| key(&r.2).is_none()) {
            continue;
        }
        let mut sorted = run.clone();
        sorted.sort_by_key(|r| key(&r.2));
        if sorted.iter().map(|r| r.0).eq(run.iter().map(|r| r.0)) {
            continue;
        }
        // keep the separators, swap the statements
        let (start, stop) = (run[0].0, run.last().unwrap().1);
        let mut text: Vec<char> = vec![];
        for (k, slot) in run.iter().enumerate() {
            text.extend_from_slice(&source[sorted[k].0..sorted[k].1]);
            if k + 1 < run.len() {
                text.extend_from_slice(&source[slot.1..run[k + 1].0]);
            }
        }
        return Some((start, stop, text));
    }
    None
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let asm = st(asm);
    if asm.is_empty() {
        return vec![];
    }
    let stores = stack_stores(&asm);
    let bases = frame_bases(&asm);
    if stores.is_empty() || bases.is_empty() {
        return vec![];
    }
    let end = part.end.min(source.len());
    let body = st(&source[part.opening..end]);
    let decl = re(r"struct\s*\{([^{}]*)\}\s*([A-Za-z_]\w*)\s*;");
    let mut out = vec![];
    let mut at = part.opening;
    while let Some(m) = decl.search(source, at) {
        let (s0, s1) = (m[0].unwrap(), m[1].unwrap());
        if s0 >= end {
            break;
        }
        at = s1;
        let (b0, b1) = (m[2].unwrap(), m[3].unwrap());
        let var = st(&source[m[4].unwrap()..m[5].unwrap()]);
        let mut members = vec![];
        let mut ok = true;
        for field in st(&source[b0..b1]).split(';') {
            let f = field.trim();
            if f.is_empty() {
                continue;
            }
            let Some(idx) = f.rfind(|c: char| !(c.is_alphanumeric() || c == '_')) else { ok = false; break };
            let (ty, nm) = (f[..=idx].trim().to_string(), f[idx + 1..].to_string());
            if nm.is_empty() || ty.contains('[') || ty.contains(',') || ty.contains(':') {
                ok = false;
                break;
            }
            let Some(size) = type_size(&ty) else { ok = false; break };
            members.push((ty, nm, size));
        }
        if !ok || members.is_empty() {
            continue;
        }
        // the call that takes `&var`: its argument index and a literal length after it
        let call = re(&format!(r"\b\w+\s*\(([^;]*?)&\s*{var}\b\s*(?:,\s*(0x[0-9A-Fa-f]+|\d+))?"));
        let Some(c) = call.search(&cs(&body), 0) else { continue };
        let bc = cs(&body);
        let before = st(&bc[c[2].unwrap()..c[3].unwrap()]);
        let arg = before.matches(',').count();
        let length = c[4].and_then(|x| num(&st(&bc[x..c[5].unwrap()])));
        for &(a, base) in &bases {
            if a != arg {
                continue;
            }
            let span = length.unwrap_or(0x100);
            let mine: Vec<(i64, i64)> = stores.iter().copied().filter(|&(o, _)| o >= base && o < base + span).collect();
            if let Some((new_body, chosen)) = layout(&members, &mine, base, length) {
                let relaid = (b0, b1, cs(&new_body));
                out.push((cs(FAMILY), edit(source, &[relaid.clone()])));
                // with it, adjacent literal stores to the record in the target's store order (they only pay off together)
                let rank: Vec<(String, usize)> =
                    members.iter().zip(&chosen).map(|(m, &i)| (m.1.clone(), i)).collect();
                if let Some(order) = literal_run_order(source, s1, end, &var, &rank) {
                    let mut edits = vec![relaid];
                    edits.push(order);
                    out.push((cs(FAMILY), edit(source, &edits)));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_record_target_offsets.variants" => {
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

    const ASM: &str = "addiu      $sp, $sp, -0x28\nsw         $ra, 0x20($sp)\nlbu        $v0, 0x4($a0)\n\
        addiu      $a0, $sp, 0x10\naddiu      $a1, $zero, 0x10\naddiu      $a2, $zero, 0x1\n\
        sw         $zero, 0x1C($sp)\nsh         $zero, 0x16($sp)\njal        __rmonSendReply\n\
        sb         $v0, 0x14($sp)\nlw         $ra, 0x20($sp)\naddu       $v0, $zero, $zero\njr         $ra\n\
        addiu      $sp, $sp, 0x28\n";

    #[test]
    fn pads_members_to_target_offsets() {
        let src = cs("u32 f(u8 *arg0) {\n    struct { u8 a; u16 b; u32 c; } s;\n    s.a = arg0[4];\n    s.c = 0;\n    s.b = 0;\n    __rmonSendReply(&s, 0x10, 1);\n    return 0;\n}\n");
        let v = variants(&src, &cs("f"), &cs(ASM));
        assert_eq!(v.len(), 1, "already in the target's store order: no combined child");
        let t = st(&v[0].1);
        assert!(t.contains("struct { u8 pad0[4]; u8 a; u16 b; u8 pad1[4]; u32 c; } s;"), "{t}");
    }

    #[test]
    fn combined_child_puts_literal_stores_in_target_order() {
        let src = cs("u32 f(u8 *arg0) {\n    struct { u8 a; u16 b; u32 c; } s;\n    s.a = arg0[4];\n    s.b = 0;\n    s.c = 0;\n    __rmonSendReply(&s, 0x10, 1);\n    return 0;\n}\n");
        let v = variants(&src, &cs("f"), &cs(ASM));
        assert_eq!(v.len(), 2);
        let t = st(&v[1].1);
        assert!(t.contains("u8 pad1[4]; u32 c; } s;"), "{t}");
        assert!(t.contains("s.a = arg0[4];\n    s.c = 0;\n    s.b = 0;"), "{t}");
    }

    #[test]
    fn leaves_a_record_already_at_its_offsets() {
        let src = cs("u32 f(u8 *arg0) {\n    struct { u8 pad0[4]; u8 a; u16 b; u8 pad1[4]; u32 c; } s;\n    __rmonSendReply(&s, 0x10, 1);\n    return 0;\n}\n");
        assert!(variants(&src, &cs("f"), &cs(ASM)).is_empty());
    }
}
