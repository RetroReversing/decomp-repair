//! scalar_off_held_symbol: a global the target never names, read as the member of the record it lies in.
//!
//! ```text
//! lui   $v0, %hi(match)              extern s32 gRound;         typedef struct { char pad0[0x44]; s32 m44; } HeldRecord0;
//! addiu $a0, $v0, %lo(match)         ..                         ..
//! lw    $t0, 0x44($a0)               round = gRound;      ->    round = ((HeldRecord0 *) match)->m44;
//! ```
//!
//! m2c resolves `0x44($a0)` to the symbol at that address and writes the symbol; compiled, that is a load by name, `%lo(gRound)`. The
//! listing gives both sides away: the source reads a global the listing never mentions, and the listing reads the same width at a
//! constant offset off the held address of another symbol, where the source reads nothing of that symbol's. A load through a plain cast
//! folds into the symbol again, so the read is a record's member. `offset_record_globals` finds a scalar's place from its name or from
//! the instruction words that name it; a renamed one the listing never names has neither.
//!
//! Only when as many such reads as such globals are there, taken in the order they come, each global of the size of its read.
//!
//! Why no rule: the offset, the base and the pairing come from following registers through the listing.
use super::c_tree::{cast, each_expr, id, map_body, map_kids, un, Ty, E};
use super::draft_tree::{load_plain, render};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "scalar_off_held_symbol";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 192,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn size(op: &str) -> Option<i64> {
    Some(match op {
        "lb" | "lbu" | "sb" => 1,
        "lh" | "lhu" | "sh" => 2,
        "lw" | "sw" | "lwc1" | "swc1" => 4,
        "ld" | "sd" | "ldc1" | "sdc1" => 8,
        _ => return None,
    })
}

fn number(t: &str) -> Option<i64> {
    let (minus, t) = t.strip_prefix('-').map_or((false, t), |t| (true, t));
    let v = t.strip_prefix("0x").map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok())?;
    Some(if minus { -v } else { v })
}

/// The reads and stores at an offset off a register that holds a symbol's address: the symbol, the offset, the width.
fn held_reads(asm: &str) -> Vec<(String, i64, i64)> {
    let mut held: BTreeMap<String, String> = BTreeMap::new();
    let mut out: Vec<(String, i64, i64)> = vec![];
    // a call's delay slot still sees the registers the call may change
    let mut calls = 0;
    for line in asm.lines() {
        let code = line.rsplit_once("*/").map_or(line, |x| x.1).trim();
        if code.is_empty() || code.starts_with("glabel") || code.starts_with("endlabel") {
            continue;
        }
        if code.ends_with(':') {
            held.clear();
            continue;
        }
        let (op, rest) = code.split_once(char::is_whitespace).unwrap_or((code, ""));
        let args: Vec<&str> = rest.split(',').map(str::trim).collect();
        if let (Some(w), [_, place]) = (size(op), &args[..]) {
            if let Some((k, base)) = place.strip_suffix(')').and_then(|p| p.split_once('(')) {
                if let (Some(s), Some(k)) = (held.get(base), number(k)) {
                    if k > 0 && !out.iter().any(|x| x.0 == *s && x.1 == k) {
                        out.push((s.clone(), k, w));
                    }
                }
            }
        }
        let stores = op.starts_with('s') && size(op).is_some();
        let branches = op.starts_with('b') || op.starts_with('j');
        if let (false, false, Some(to)) = (stores, branches, args.first()) {
            let symbol = match (op, &args[..]) {
                ("addiu", [_, _, low]) => low.strip_prefix("%lo(").and_then(|l| l.strip_suffix(')')).filter(|l| !l.contains(['+', '-', ' '])).map(str::to_string),
                ("addu" | "move" | "or", [_, from]) => held.get(*from).cloned(),
                ("addu" | "or", [_, from, "$zero"]) => held.get(*from).cloned(),
                _ => None,
            };
            match symbol {
                Some(s) => held.insert(to.to_string(), s),
                None => held.remove(*to),
            };
        }
        if calls == 1 {
            held.retain(|r, _| r.starts_with("$s") || r == "$fp" || r == "$gp");
        }
        calls = if op.starts_with("jal") { 1 } else { 0 };
    }
    out
}

fn word_in(text: &str, w: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(w).any(|(k, _)| !text[..k].ends_with(part) && !text[k + w.len()..].starts_with(part))
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (name, asm): (String, String) = (name.iter().collect(), asm.iter().collect());
    let Some(mut d) = load_plain(source, header, &name) else { return vec![] };
    let unit = &d.cx.unit;
    // the scalars the source reads and the listing does not know, as they come
    let mut lost: Vec<(String, Ty, i64)> = vec![];
    let mut taken: Vec<String> = vec![];
    each_expr(&d.body, &mut |e| match e {
        E::Un("&", a) | E::Call(a, _) => {
            if let E::Id(n) = &**a {
                taken.push(n.clone());
            }
        }
        E::Id(n) if !d.cx.is_local(n) && !lost.iter().any(|x| x.0 == *n) && !word_in(&asm, n) => {
            if let Some(t) = unit.globals.get(n).filter(|t| t.dims.is_empty() && t.func.is_none() && unit.record(t).is_none()) {
                if let Some(w) = unit.size(t).filter(|w| *w > 0) {
                    lost.push((n.clone(), t.clone(), w));
                }
            }
        }
        _ => {}
    });
    lost.retain(|x| !taken.contains(&x.0));
    // the held reads the source has nothing for
    let mut own: BTreeSet<(String, i64)> = BTreeSet::new();
    each_expr(&d.body, &mut |e| if let Some((l, _)) = d.cx.address(e) {
        if let [(E::Un("&", g), 1), ..] = &l.t[..] {
            if let E::Id(n) = &**g {
                own.insert((n.clone(), l.c));
            }
        }
    });
    let reads: Vec<(String, i64, i64)> = held_reads(&asm).into_iter().filter(|(s, k, _)| unit.globals.contains_key(s) && !own.contains(&(s.clone(), *k))).collect();
    if lost.is_empty() || lost.len() != reads.len() || lost.iter().zip(&reads).any(|(a, b)| a.2 != b.2) {
        return vec![];
    }
    let mut by: BTreeMap<String, E> = BTreeMap::new();
    for (k, ((n, t, _), (base, at, _))) in lost.iter().zip(&reads).enumerate() {
        let mut record = format!("HeldRecord{k}");
        while word_in(&source.iter().collect::<String>(), &record) {
            record.push('_');
        }
        let array = !unit.globals[base].dims.is_empty();
        let place = if array { id(base) } else { un("&", id(base)) };
        d.above.push(format!("typedef struct {{ char pad0[0x{at:X}]; {}; }} {record};", t.declare(&format!("m{at:X}"))));
        by.insert(n.clone(), E::Mem(Box::new(cast(Ty::of(&record).pointer(), place)), format!("m{at:X}"), true));
    }
    fn put(e: E, by: &BTreeMap<String, E>) -> E {
        match e {
            E::Id(ref n) if by.contains_key(n) => by[n].clone(),
            e => map_kids(e, &mut |x| put(x, by)),
        }
    }
    map_body(&mut d.body, &mut |e| put(e, &by));
    vec![(cs(FAMILY), render(source, &d))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "scalar_off_held_symbol.variants" {
        return None;
    }
    if a.len() < 4 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "extern s32 gRound;\nextern char board[];\nextern s32 gFlag;\ns32 f(void) {\n    s32 r;\n    r = gRound;\n    if (r == 9) {\n        gFlag = 1;\n    }\n    draw(board, *(s16 *) ((s8 *) board + 0x10));\n    return r;\n}\n";
    const ASM: &str = "glabel f\n/* 0 80001000 3C028009 */  lui        $v0, %hi(board)\n/* 4 80001004 2444B3A4 */  addiu      $a0, $v0, %lo(board)\n/* 8 80001008 8C880044 */  lw         $t0, 0x44($a0)\n/* C 8000100C 84850010 */  lh         $a1, 0x10($a0)\n/* 10 80001010 0C000000 */  jal        draw\n/* 14 80001014 00000000 */  nop\n/* 18 80001018 3C028009 */  lui        $v0, %hi(gFlag)\n/* 1C 8000101C AC480000 */  sw         $t0, %lo(gFlag)($v0)\n";

    fn all(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], &cs(asm)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_global_the_listing_never_names_is_read_off_the_held_address() {
        let out = all(DRAFT, ASM);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("typedef struct { char pad0[0x44]; s32 m44; } HeldRecord0;") && out[0].contains("r = ((HeldRecord0 *) board)->m44;") && out[0].contains("gFlag = 1;"), "{}", out[0]);
    }

    #[test]
    fn a_named_global_or_another_width_stays() {
        assert!(all(DRAFT, &ASM.replace("lw         $t0, 0x44($a0)", "lh         $t0, 0x44($a0)")).is_empty());
        assert!(all(DRAFT, &format!("{ASM}/* 20 80001020 3C028009 */  lui        $v0, %hi(gRound)\n")).is_empty());
        // behind the call the register is another's
        let late = ASM.replace("/* 8 80001008 8C880044 */  lw         $t0, 0x44($a0)\n", "") + "/* 20 80001020 8C880044 */  lw         $t0, 0x44($a0)\n";
        assert!(all(DRAFT, &late).is_empty());
    }
}
