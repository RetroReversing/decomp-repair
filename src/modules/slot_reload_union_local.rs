//! Rust-only repair: a word local the target stores and reloads at once, declared as a `u32`/`s32` union.
//!
//! ```text
//! u32 sp18;                          union { u32 u; s32 s; } sp18;
//! sp18 = v / 10;                     sp18.u = v / 10;
//! sp18 = sp18 % 10;              ->  sp18.u = sp18.u % 10;
//! if (sp18 != 0) { g(T[sp18]); }     if (sp18.s != 0) { g(T[sp18.s]); }
//! ```
//!
//! The target has `mfhi $t8; sw $t8, 0x18($sp); lw $t0, 0x18($sp)` in one block: the value is stored to the local's
//! home and read back at once, where plain C forwards the register. IDO's -O1 register cache keys a stored value by
//! its data type, so a read through the union's other member reloads the slot, and only there. `volatile` reloads at
//! every read and `*(s32 *)&x` takes the address; neither matched the case (an N64 digit drawer, IDO 7.1 -g3 -O1,
//! 905 -> 0 with two such locals).
//!
//! Which stores are read back is read from the target: the local is m2c's `spNN`, its slot is `0xNN($sp)`, and the
//! function must assign it as many times as the target stores a word there, so the n-th assignment is the n-th `sw`.
//! After an assignment whose `sw` is followed at once by an `lw` of the same slot (no label between), the reads up
//! to the next assignment go through the other member; everything else goes through the member of the declared type.
//! One child with every such local, and a second (`slot_reload_union_local_line`) where the other union locals read on
//! a line with such a read go through their other member too (the case's `sp1C.s | sp18.s`).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "slot_reload_union_local",
    families: &["slot_reload_union_local", "slot_reload_union_local_line"],
    needs: &["source", "name", "asm"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "slot_reload_union_local";
const FAMILY_LINE: &str = "slot_reload_union_local_line";

/// For each `$sp` slot the target stores words to: whether each `sw`, in order, is followed at once by an `lw` of
/// the same slot in the same block.
fn slot_stores(asm: &str) -> Vec<(u32, Vec<bool>)> {
    // one entry per instruction: (mnemonic, slot), or None for a label (a block's start)
    let mut items: Vec<Option<(String, Option<u32>)>> = vec![];
    for raw in asm.lines() {
        let mut line = raw.to_string();
        while let (Some(a), Some(b)) = (line.find("/*"), line.find("*/")) {
            if b < a {
                break;
            }
            line.replace_range(a..b + 2, " ");
        }
        let line = line.trim();
        if line.is_empty() || line.starts_with("glabel") || line.starts_with("nonmatching") || line.starts_with("endlabel") || line.starts_with(".size") {
            continue;
        }
        if line.ends_with(':') {
            items.push(None);
            continue;
        }
        let mut words = line.split_whitespace();
        let op = words.next().unwrap_or("").to_string();
        let rest: String = words.collect::<Vec<_>>().join("");
        let slot = rest.strip_suffix("($sp)").and_then(|r| r.rsplit(',').next()).and_then(|k| {
            let k = k.trim();
            k.strip_prefix("0x").or_else(|| k.strip_prefix("0X")).map_or_else(|| k.parse::<u32>().ok(), |h| u32::from_str_radix(h, 16).ok())
        });
        items.push(Some((op, slot)));
    }
    let mut out: Vec<(u32, Vec<bool>)> = vec![];
    for (i, item) in items.iter().enumerate() {
        let Some((op, Some(slot))) = item else { continue };
        if op != "sw" {
            continue;
        }
        let reloaded = matches!(items.get(i + 1), Some(Some((next, Some(s)))) if next == "lw" && s == slot);
        match out.iter_mut().find(|(s, _)| s == slot) {
            Some((_, v)) => v.push(reloaded),
            None => out.push((*slot, vec![reloaded])),
        }
    }
    out
}

/// Where `word` stands as a whole name (not a member) in `text[from..to]`.
fn hits(text: &str, word: &str, from: usize, to: usize) -> Vec<usize> {
    let b = text.as_bytes();
    let part = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    text[from..to]
        .match_indices(word)
        .map(|(p, _)| from + p)
        .filter(|&p| {
            let end = p + word.len();
            (p == 0 || !(part(b[p - 1]) || b[p - 1] == b'.' || text[..p].ends_with("->"))) && (end >= b.len() || !part(b[end]))
        })
        .collect()
}

struct Local {
    name: String,
    /// the declaration's type word, to replace
    type_span: (usize, usize),
    /// member of the declared type, and the other
    members: (&'static str, &'static str),
    /// every mention outside the declaration, with whether it reads a store the target reloads
    mentions: Vec<(usize, bool)>,
}

fn locals(text: &str, clean: &[char], open: usize, end: usize, asm: &str) -> Vec<Local> {
    let slots = slot_stores(asm);
    let mut out = vec![];
    for m in finditer(&re(r"(?m)^[ \t]*(u32|s32)[ \t]+(sp([0-9A-Fa-f]+))[ \t]*;"), clean, open, end) {
        let (Some(ta), Some(tb), Some(na), Some(nb), Some(ha), Some(hb), Some(stop)) = (m[2], m[3], m[4], m[5], m[6], m[7], m[1]) else { continue };
        let name = &text[na..nb];
        let Ok(slot) = u32::from_str_radix(&text[ha..hb], 16) else { continue };
        let Some((_, stores)) = slots.iter().find(|(s, _)| *s == slot) else { continue };
        if !stores.iter().any(|&r| r) {
            continue;
        }
        let all = hits(text, name, stop, end);
        // its assignments: the name at the head of a statement, then a plain `=`
        let mut sets: Vec<(usize, usize)> = vec![];
        let mut plain = true;
        for &p in &all {
            let after = text[p + name.len()..end].trim_start();
            let before = text[open..p].trim_end();
            let head = before.ends_with(';') || before.ends_with('{') || before.ends_with('}') || before.ends_with(':');
            if after.starts_with('=') && !after.starts_with("==") {
                let Some(semi) = text[p..end].find(';') else { continue };
                if !head {
                    plain = false;
                }
                sets.push((p, p + semi));
            } else if ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=", "++", "--"].iter().any(|op| after.starts_with(op))
                || before.ends_with("++")
                || before.ends_with("--")
                || (before.ends_with('&') && !before.ends_with("&&") && !before[..before.len() - 1].trim_end().ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == ')' || c == ']'))
            {
                plain = false;
            }
        }
        if !plain || sets.len() != stores.len() {
            continue;
        }
        let mentions = all
            .iter()
            .map(|&p| {
                // the last assignment that ended before this mention
                let flipped = sets.iter().rposition(|&(_, semi)| semi < p).is_some_and(|k| stores[k] && sets.get(k + 1).is_none_or(|&(next, _)| p < next));
                (p, flipped)
            })
            .collect();
        let members = if &text[ta..tb] == "u32" { ("u", "s") } else { ("s", "u") };
        out.push(Local { name: name.to_string(), type_span: (ta, tb), members, mentions });
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (open, end) = (part.opening, part.end.min(source.len()));
    let text: String = part.clean.iter().collect();
    let asm: String = asm.iter().collect();
    if !text.is_ascii() || !asm.contains("($sp)") {
        return vec![];
    }
    let found = locals(&text, &part.clean, open, end, &asm);
    if found.iter().all(|l| l.mentions.iter().all(|&(_, f)| !f)) {
        return vec![];
    }
    let line_of = |p: usize| (text[..p].rfind('\n').map_or(0, |a| a + 1), text[p..].find('\n').map_or(text.len(), |b| p + b));
    // the lines that hold a read the target reloads
    let lines: Vec<(usize, usize)> = found.iter().flat_map(|l| l.mentions.iter().filter(|m| m.1).map(|m| line_of(m.0))).collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (family, whole_line) in [(FAMILY, false), (FAMILY_LINE, true)] {
        let mut edits = vec![];
        for l in &found {
            edits.push((l.type_span.0, l.type_span.1, cs("union { u32 u; s32 s; }")));
            for &(p, flipped) in &l.mentions {
                // an assignment's own target never moves to the other member
                let target = {
                    let after = text[p + l.name.len()..end].trim_start();
                    after.starts_with('=') && !after.starts_with("==")
                };
                let other = flipped || (whole_line && !target && lines.iter().any(|&(a, b)| a <= p && p < b));
                let member = if other { l.members.1 } else { l.members.0 };
                edits.push((p + l.name.len(), p + l.name.len(), cs(&format!(".{member}"))));
            }
        }
        edits.sort_by_key(|e| e.0);
        let child = edit(source, &edits);
        if child != source && !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(family), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "slot_reload_union_local.variants" => {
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

    const SRC: &str = "void f(s32 v) {\n    u32 sp1C;\n    u32 sp18;\n\n    sp1C = v / 100;\n    if (sp1C >= 10) {\n        sp1C = 9;\n    }\n    sp18 = v / 10;\n    sp18 = sp18 % 10;\n    if ((sp1C | sp18) != 0) {\n        g(T[sp18]);\n    }\n    sp1C = v % 10;\n    g(T[sp1C]);\n}\n";
    // the listing as the project keeps it: two stores to 0x18 (the second read back), three to 0x1C (the third)
    const ASM: &str = "glabel f\n    /* 0 80000000 AFA9001C */  sw         $t1, 0x1C($sp)\n    /* 4 80000004 2D410010 */  sltiu      $at, $t1, 0xA\n    /* 8 80000008 AFAA001C */  sw         $t2, 0x1C($sp)\n  .L8000000C:\n    /* C 8000000C AFAF0018 */  sw         $t7, 0x18($sp)\n    /* 10 80000010 8FB9001C */  lw         $t9, 0x1C($sp)\n    /* 14 80000014 0000C010 */  mfhi       $t8\n    /* 18 80000018 AFB80018 */  sw         $t8, 0x18($sp)\n    /* 1C 8000001C 8FA80018 */  lw         $t0, 0x18($sp)\n    /* 20 80000020 00000000 */  nop\n    /* 24 80000024 AFB8001C */  sw         $t8, 0x1C($sp)\n    /* 28 80000028 8FB9001C */  lw         $t9, 0x1C($sp)\n";

    fn run(src: &str, asm: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(f, t)| (f.into_iter().collect(), t.into_iter().collect())).collect()
    }

    #[test]
    fn reads_after_a_reloaded_store_take_the_other_member() {
        let r = run(SRC, ASM);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].0, FAMILY);
        assert!(r[0].1.contains("    union { u32 u; s32 s; } sp1C;\n    union { u32 u; s32 s; } sp18;\n"), "{}", r[0].1);
        assert!(r[0].1.contains("    sp1C.u = v / 100;\n    if (sp1C.u >= 10) {\n        sp1C.u = 9;\n    }\n    sp18.u = v / 10;\n    sp18.u = sp18.u % 10;\n    if ((sp1C.u | sp18.s) != 0) {\n        g(T[sp18.s]);\n    }\n    sp1C.u = v % 10;\n    g(T[sp1C.s]);\n"), "{}", r[0].1);
        assert_eq!(r[1].0, FAMILY_LINE);
        assert!(r[1].1.contains("    if ((sp1C.s | sp18.s) != 0) {\n"), "{}", r[1].1);
    }

    #[test]
    fn the_plain_instruction_listing_reads_the_same() {
        let asm = "sw $t1, 0x1c($sp)\nsw $t2, 0x1c($sp)\nsw $t7, 0x18($sp)\nmfhi $t8\nsw $t8, 0x18($sp)\nlw $t0, 0x18($sp)\nsw $t8, 0x1c($sp)\nlw $t9, 0x1c($sp)\n";
        assert_eq!(run(SRC, asm), run(SRC, ASM));
    }

    #[test]
    fn declines_without_a_store_read_back_or_with_other_store_counts() {
        // no reload at all
        assert!(run(SRC, "sw $t1, 0x1C($sp)\nsw $t2, 0x1C($sp)\nsw $t7, 0x18($sp)\nsw $t8, 0x18($sp)\nsw $t8, 0x1C($sp)\n").is_empty());
        // a label between the store and the load: another block
        assert!(run(SRC, "sw $t7, 0x18($sp)\nsw $t8, 0x18($sp)\n.L1:\nlw $t0, 0x18($sp)\n").is_empty());
        // the target stores the slot once, the function assigns the local twice: the stores can't be told apart
        assert!(run(SRC, "sw $t8, 0x18($sp)\nlw $t0, 0x18($sp)\n").is_empty());
        // a local whose address is taken stays as it is; the other one is still offered
        let taken = SRC.replace("g(T[sp18]);", "h(&sp18);");
        let r = run(&taken, ASM);
        assert_eq!(r.len(), 1);
        assert!(r[0].1.contains("    u32 sp18;\n") && r[0].1.contains("h(&sp18);") && r[0].1.contains("g(T[sp1C.s]);"), "{}", r[0].1);
    }
}
