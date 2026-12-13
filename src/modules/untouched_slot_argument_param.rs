//! Rust-only repair: a call argument whose register the target never touches from the entry to that call is the
//! caller's own parameter in that slot, even where the C passes another parameter there.
//!
//! A draft (or a search) that saw `$a1` unwritten before `jal g` but still passed something in it wrote the nearest
//! value it knew, typically `arg0` (`g(p, arg0)` in `void f(s32 arg0)`). The compiler must then copy `arg0` into `$a1`
//! and allocates `arg0`'s copy elsewhere, so every register row around it differs. The target's `$a1` is the incoming
//! `arg1`, passed on untouched: `void f(s32 arg0, s32 arg1) { ... g(p, arg1); }`. `untouched_slot_passthrough` adds a
//! slot the C call lacks; this replaces one the C call fills with the wrong parameter.
//!
//! Where another call repeats that parameter as its last two arguments (`h(fmt, arg0, arg0)`, a register that only
//! happened to hold a copy of `arg0` at the call), the combined child drops the repeat too, and trims a fixed-arity
//! prototype of `h` in the source to match: with the repeat kept, the replacement alone scored worse (30 -> 130), with
//! both 30 -> 10.
//!
//! Children: each replacement on its own, then (when a call repeats a replaced parameter) all of them with the repeats
//! dropped. Proved on the target's rows: nothing before the call writes the register or calls, and no branch loops back
//! (`untouched`). MIPS only.
//!
//! Measured with an N64 game's IDO 7.1 `-O2 -mips2 -G 0`: a 26-instruction bounds-checked record call went 30 -> 10
//! with the combined child (`kseg0_address_symbol` took it on to 0).

use super::csource::strip;
use super::integer_repair_support::{calls, edit, split_args, view};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice, Edit};
use super::untouched_argument_parameter::{param_name, params};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "untouched_slot_argument_param",
    families: &["untouched_slot_argument_param"],
    needs: &["source", "name", "asm"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "untouched_slot_argument_param";
const LIMIT: usize = 6;
type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// The `jal` count of each callee, in the order the target first calls them.
fn jals(asm: &[char]) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = vec![];
    for line in st(asm).lines() {
        let line = match line.find("*/") {
            Some(i) => &line[i + 2..],
            None => line,
        };
        let mut words = line.split_whitespace();
        if words.next() != Some("jal") {
            continue;
        }
        let Some(callee) = words.next() else { continue };
        match out.iter_mut().find(|(c, _)| c == callee) {
            Some(entry) => entry.1 += 1,
            None => out.push((callee.to_string(), 1)),
        }
    }
    out
}

/// Whether `$aK` still holds the entry's value at the `index`-th `jal callee` on every path that reaches it: a walk of
/// the target's rows from the entry (each branch's delay slot run on both ways), where a write of the register or an
/// earlier call spoils it. Its own walk, so a branch into another branch's delay slot (IDO's habit, which the shared
/// control-flow graph refuses) is fine.
fn untouched(asm: &[char], callee: &str, index: usize, k: usize) -> bool {
    let register = format!("$a{k}");
    let mut rows: Vec<(String, Vec<String>)> = vec![];
    let mut labels: Vec<(String, usize)> = vec![];
    for line in st(asm).lines() {
        if let Some(label) = line.trim().strip_suffix(':') {
            labels.push((label.to_string(), rows.len()));
            continue;
        }
        let Some(i) = line.find("*/") else { continue };
        let row = line[i + 2..].split('#').next().unwrap_or("").trim().to_string();
        let mut words = row.splitn(2, char::is_whitespace);
        let op = words.next().unwrap_or("").to_string();
        let args = words.next().unwrap_or("").split(',').map(|a| a.trim().to_string()).collect();
        rows.push((op, args));
    }
    let site = rows.iter().enumerate().filter(|(_, (op, a))| op == "jal" && a.first().map(String::as_str) == Some(callee)).map(|(i, _)| i).nth(index);
    let Some(site) = site else { return false };
    const KEEPS: [&str; 20] = ["nop", "sb", "sh", "sw", "sd", "swl", "swr", "swc1", "sdc1", "mult", "multu", "div", "divu", "mtlo", "mthi", "mtc1", "dmtc1", "ctc1", "teq", "tne"];
    let writes = |row: usize| -> bool {
        let Some((op, args)) = rows.get(row) else { return false };
        !KEEPS.contains(&op.as_str()) && args.first().map(String::as_str) == Some(register.as_str())
    };
    let target = |args: &[String]| args.last().and_then(|t| labels.iter().find(|(l, _)| l == t)).map(|(_, at)| *at);
    let (mut pending, mut seen, mut reached) = (vec![(0usize, false)], std::collections::BTreeSet::new(), false);
    while let Some((row, spoiled)) = pending.pop() {
        if row >= rows.len() || !seen.insert((row, spoiled)) || seen.len() > 4096 {
            if seen.len() > 4096 {
                return false;
            }
            continue;
        }
        let (op, args) = &rows[row];
        let branch = op.starts_with('b') && op != "break";
        if op == "jal" || op == "jalr" || op == "bal" || op == "j" || op == "jr" || branch {
            let after = spoiled || writes(row + 1);
            if op == "jal" || op == "jalr" || op == "bal" {
                if row == site {
                    if after {
                        return false;
                    }
                    reached = true;
                }
                pending.push((row + 2, true));
            } else if op == "jr" {
                continue;
            } else {
                match target(args) {
                    Some(t) => pending.push((t, after)),
                    None => return false,
                }
                if op != "b" && op != "j" {
                    pending.push((row + 2, after));
                }
            }
        } else if op == "syscall" || op == "eret" {
            return false;
        } else {
            pending.push((row + 1, spoiled || writes(row)));
        }
    }
    reached
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let before = rstrip(slice(clean, 0, part.opening)).to_vec();
    let head_re = re(&format!(r"\b{}\s*\(([^()]*)\)\s*$", e(name)));
    let Some(head) = head_re.search(&before, 0) else { return vec![] };
    let (hp0, hp1) = (head[2].unwrap(), head[3].unwrap());
    let head_text = slice(&before, hp0, hp1).to_vec();
    if st(&head_text).contains("...") {
        return vec![];
    }
    let mut names: Vec<String> = vec![];
    for p in params(&head_text) {
        let Some(n) = param_name(&p) else { return vec![] };
        names.push(st(&n));
    }
    let body = slice(clean, part.opening, part.end).to_vec();
    let assigned = |slot: &str| {
        re(&format!(r"(?<![\w.>])\b{slot}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{slot}\b|\b{slot}\s*(?:\+\+|--)|(?&)\s*{slot}\b"))
            .search(&body, 0)
            .is_some()
    };
    // One replacement: (span in the source, the slot's parameter, the parameter it replaces).
    let mut found: Vec<(usize, usize, String, String)> = vec![];
    let mut widest = names.len();
    for (callee, total) in jals(asm) {
        if callee == st(name) {
            continue;
        }
        let sites = calls(&part, &cs(&callee));
        if sites.len() != total {
            continue;
        }
        for (index, &(start, end)) in sites.iter().enumerate() {
            let inner = &clean[start..end];
            if strip(inner).is_empty() {
                continue;
            }
            for (k, &(x, y)) in split_args(inner).iter().enumerate().take(4) {
                let given = st(strip(&part.source[start + x..start + y]));
                if !names.contains(&given) {
                    continue;
                }
                let slot = names.get(k).cloned().unwrap_or_else(|| format!("arg{k}"));
                if given == slot || assigned(&slot) {
                    continue;
                }
                if !untouched(asm, &callee, index, k) {
                    continue;
                }
                let lead = part.source[start + x..start + y].iter().take_while(|c| c.is_whitespace()).count();
                let at = start + x + lead;
                found.push((at, at + given.chars().count(), slot, given));
                widest = widest.max(k + 1);
            }
        }
    }
    if found.is_empty() {
        return vec![];
    }
    // The signature gains `s32 argK` up to the widest slot used.
    let added: Vec<String> = (names.len()..widest).map(|k| format!("s32 arg{k}")).collect();
    let signature: Option<Edit> = if added.is_empty() {
        None
    } else {
        let old = st(strip(&head_text));
        let new = if old.is_empty() || old == "void" { added.join(", ") } else { format!("{old}, {}", added.join(", ")) };
        Some((hp0, hp1, cs(&new)))
    };
    let with_signature = |mut edits: Vec<Edit>| {
        if let Some(s) = &signature {
            edits.push(s.clone());
        }
        edit(source, &edits)
    };
    let mut out: Vec<(Text, Text)> = vec![];
    for (a, b, slot, _) in &found {
        if out.len() >= LIMIT {
            return out;
        }
        out.push((cs(FAMILY), with_signature(vec![(*a, *b, cs(slot))])));
    }
    // The combined child: every replacement, and each call ending in a repeat of a replaced parameter loses the repeat.
    let mut edits: Vec<Edit> = found.iter().map(|(a, b, slot, _)| (*a, *b, cs(slot))).collect();
    let replaced: Vec<&String> = found.iter().map(|f| &f.3).collect();
    let mut trimmed: Vec<(String, usize)> = vec![];
    for (callee, _) in jals(asm) {
        for &(start, end) in &calls(&part, &cs(&callee)) {
            let args = split_args(&clean[start..end]);
            if args.len() < 2 {
                continue;
            }
            let (px, py) = args[args.len() - 2];
            let (lx, ly) = args[args.len() - 1];
            let last = st(strip(&part.source[start + lx..start + ly]));
            if last != st(strip(&part.source[start + px..start + py])) || !replaced.contains(&&last) {
                continue;
            }
            if found.iter().any(|f| f.0 >= start + py && f.0 < start + ly) {
                continue;
            }
            edits.push((start + py, start + ly, vec![]));
            trimmed.push((callee.clone(), args.len()));
        }
    }
    if trimmed.is_empty() {
        return out;
    }
    // A fixed-arity prototype of a trimmed callee before the function loses its last parameter.
    for (callee, count) in &trimmed {
        let decl = re_m(&format!(r"^[^\n;{{}}#]*\b{}\s*\(([^()]*)\)\s*;", e(&cs(callee))));
        for m in finditer(&decl, clean, 0, part.opening) {
            let (g0, g1) = (m[2].unwrap(), m[3].unwrap());
            let list = &clean[g0..g1];
            if st(list).contains("...") {
                continue;
            }
            let ps = split_args(list);
            if ps.len() != *count {
                return out;
            }
            let (_, prev_end) = ps[ps.len() - 2];
            edits.push((g0 + prev_end, g1, vec![]));
        }
    }
    out.push((cs(FAMILY), with_signature(edits)));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "untouched_slot_argument_param.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The target's rows as the app gives them: `/* offset address word */` comments locate the branch labels.
    fn asm() -> String {
        let rows = [
            "addiu $sp, $sp, -0x18", "sw $ra, 0x14($sp)", "bltz $a0, .L1", "move $a2, $a0", "lui $t6, %hi(D_1)",
            "lhu $t6, %lo(D_1)($t6)", "slt $at, $a0, $t6", "bnez $at, .L2", "nop", ".L1:", "lui $a0, %hi(D_2)",
            "addiu $a0, $a0, %lo(D_2)", "jal h", "move $a1, $a2", "b .L3", "lw $ra, 0x14($sp)", ".L2:", "sll $a0, $a2, 4",
            "jal g", "addiu $a0, $a0, 0x30", "lw $ra, 0x14($sp)", ".L3:", "addiu $sp, $sp, 0x18", "jr $ra", "nop",
        ];
        let mut out = String::new();
        let mut at = 0u32;
        for row in rows {
            if row.ends_with(':') {
                out += &format!("{row}\n");
            } else {
                out += &format!("/* {:X} {:08X} 00000000 */ {row}\n", at, 0x8000_0000u32 + at);
                at += 4;
            }
        }
        out
    }

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(&asm())).iter().map(|(_, t)| st(t)).collect()
    }

    #[test]
    fn passes_the_untouched_parameter_and_drops_the_repeat() {
        let src = "s32 g(s32, s32);\ns32 h(s32 *, s32, s32);\nextern s32 D_2;\nvoid f(s32 arg0)\n{\n  if (arg0 < 0) {\n    h(&D_2, arg0, arg0);\n    return;\n  }\n  g((arg0 << 4) + 0x30, arg0);\n}\n";
        let out = children(src);
        assert_eq!(
            out,
            vec![
                "s32 g(s32, s32);\ns32 h(s32 *, s32, s32);\nextern s32 D_2;\nvoid f(s32 arg0, s32 arg1)\n{\n  if (arg0 < 0) {\n    h(&D_2, arg0, arg0);\n    return;\n  }\n  g((arg0 << 4) + 0x30, arg1);\n}\n",
                "s32 g(s32, s32);\ns32 h(s32 *, s32);\nextern s32 D_2;\nvoid f(s32 arg0, s32 arg1)\n{\n  if (arg0 < 0) {\n    h(&D_2, arg0);\n    return;\n  }\n  g((arg0 << 4) + 0x30, arg1);\n}\n",
            ]
        );
    }

    #[test]
    fn leaves_a_slot_the_target_writes_or_the_right_parameter() {
        // h's $a1 is a copy of arg0 (written at the call): nothing to replace there; g already gets arg1.
        assert!(children("void f(s32 arg0, s32 arg1) {\n  if (arg0 < 0) { h(&D_2, arg0); return; }\n  g(arg0 * 16 + 0x30, arg1);\n}\n").is_empty());
        // A slot parameter the body assigns is no longer the entry value.
        assert!(children("void f(s32 arg0, s32 arg1) {\n  arg1 = 3;\n  if (arg0 < 0) { h(&D_2, arg0); return; }\n  g(arg0 * 16 + 0x30, arg0);\n}\n").is_empty());
        // Call counts that differ from the target's are not proved.
        assert!(children("void f(s32 arg0) {\n  g(arg0, arg0);\n  g(arg0, arg0);\n}\n").is_empty());
    }
}
