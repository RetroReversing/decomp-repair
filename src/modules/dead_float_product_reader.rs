//! A float product the target computes and nothing reads, kept by a test that never holds.
//!
//! ```c
//! for (j = 0; j < 4; j++) { if (max < p[j].v) { max = p[j].v; } }      for (..) { .. }
//! for (j = 0; j < 4; j++) { if (max * 0.5f < p[j].v) { .. } }          { f32 scaled = max * 0.01f;
//!                                                                 ->     if (max > 0.0f) { if (scaled < 0.0f) { j = 1; } } }
//!                                                                      for (..) { .. }
//! ```
//!
//! The target has `lui $at; mtc1 $at, $fv0; mul.s $fv1, $ft1, $fv0` and writes `$fv1` again before it is read. Flow
//! deletes a product nothing reads, so the source read it, in code that went later. A test of the product is such a
//! reader: the assignment under it is to a local set again before it is read, flow drops that, and jump2 deletes the
//! emptied branch with its compare. `delete_computation` would then walk back and take the product too, so the test
//! stands inside another one, whose branch stops the walk (`dead_float_extend_keep`, `dead_load_guard`).
//!
//! What it writes changes nothing: with a positive constant `max > 0.0f` and `max * K < 0.0f` never hold together (a
//! negative one is tested `> 0.0f`). The constant is read from the target. The float is a local the draft multiplies by
//! a literal, and the place is in front of a statement that does, or in front of a loop or `if` around it that does not
//! set the local; each is a child, the nearest first.
//!
//! A JSON rule can't say it: that the product is dead takes the registers followed over every path of the target.
//! Measured on a 599-instruction N64 sound routine (KMC GCC 2.7.2 -O2) with two of them: 1420 -> 925 -> 430.

use super::float_bit_argument_repairs::float_text;
use super::integer_repair_support::{edit, view, written_in, INTEGER};
use super::pattern_repairs::{re, re_m, slice};
use super::{cs, RustRepairMeta};
use std::collections::{HashMap, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dead_float_product_reader",
    families: &["dead_float_product_reader"],
    needs: &["source", "name", "asm"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 24;
/// How many blocks around the statement a place is looked for in.
const LEVELS: usize = 3;

struct Insn {
    op: String,
    args: Vec<String>,
}

/// The listing's instructions, and the index each label stands before.
fn listing(asm: &str) -> (Vec<Insn>, HashMap<String, usize>) {
    let (mut out, mut labels) = (vec![], HashMap::new());
    for line in asm.lines() {
        let line = line.rfind("*/").map_or(line, |i| &line[i + 2..]).trim();
        if let Some(label) = line.strip_suffix(':') {
            labels.insert(label.to_string(), out.len());
        } else if !line.is_empty() && !line.starts_with(['.', '#']) && !line.starts_with("glabel") && !line.starts_with("endlabel") {
            let (op, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            out.push(Insn { op: op.to_string(), args: rest.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect() });
        }
    }
    (out, labels)
}

impl Insn {
    /// The float register the instruction writes.
    fn writes(&self) -> Option<&str> {
        let at = match self.op.as_str() {
            "mtc1" | "dmtc1" => 1,
            "swc1" | "sdc1" | "mfc1" | "dmfc1" => return None,
            op if op.starts_with("c.") => return None,
            "lwc1" | "ldc1" => 0,
            op if op.contains('.') => 0,
            _ => return None,
        };
        self.args.get(at).map(String::as_str)
    }

    fn reads(&self, reg: &str) -> bool {
        let from = usize::from(self.writes().is_some() && !matches!(self.op.as_str(), "mtc1" | "dmtc1"));
        !matches!(self.op.as_str(), "mtc1" | "dmtc1" | "lwc1" | "ldc1") && self.args.iter().skip(from).any(|a| a == reg)
    }

    fn branch(&self) -> bool {
        self.op.starts_with('b') && self.op != "break" || self.op == "j"
    }
}

/// Whether no path from `at` on reads `reg` before it is written again.
fn dead(code: &[Insn], labels: &HashMap<String, usize>, at: usize, reg: &str) -> bool {
    // (index, where to go after it when it is a delay slot)
    let (mut work, mut seen) = (vec![(at, None::<Option<usize>>)], HashSet::new());
    while let Some((i, slot)) = work.pop() {
        if !seen.insert((i, slot)) {
            continue;
        }
        let Some(insn) = code.get(i) else { return false };
        if insn.reads(reg) {
            return false;
        }
        if insn.writes() == Some(reg) {
            continue;
        }
        if let Some(target) = slot {
            work.extend(target.map(|t| (t, None)));
        } else if insn.op == "jr" {
            // a jump table goes anywhere, and `$fv0` may be the result
            if insn.args.first().is_none_or(|a| a != "$ra") || matches!(reg, "$fv0" | "$f0") {
                return false;
            }
        } else if insn.op.starts_with("jal") || insn.op.starts_with("bal") {
            // The delay slot, then the callee, which takes `$fa` and may leave everything but `$fs` changed.
            if code.get(i + 1).is_some_and(|d| d.reads(reg)) || reg.starts_with("$fa") || matches!(reg, "$f12" | "$f14") {
                return false;
            }
            if reg.starts_with("$fs") || matches!(reg, "$f20" | "$f22" | "$f24" | "$f26" | "$f28" | "$f30") {
                work.push((i + 2, None));
            }
        } else if insn.branch() {
            let Some(&to) = insn.args.last().and_then(|l| labels.get(l)) else { return false };
            work.push((i + 1, Some(Some(to))));
            if insn.op != "j" && insn.op != "b" {
                // a likely branch runs its slot only when taken
                work.push(if insn.op.ends_with('l') { (i + 2, None) } else { (i + 1, None) });
            }
        } else {
            work.push((i + 1, None));
        }
    }
    true
}

fn hex(text: &str) -> Option<u32> {
    let m = re(r"0x([0-9A-Fa-f]+)").search(&cs(text), 0)?;
    u32::from_str_radix(&text.chars().skip(m[2]?).take(m[3]? - m[2]?).collect::<String>(), 16).ok()
}

/// The constant `mtc1` puts into `reg` in the code just before `at`: the bits `lui` (and `ori`) built.
fn constant(code: &[Insn], at: usize, reg: &str) -> Option<u32> {
    let from = at.saturating_sub(12);
    let set = (from..at).rev().take_while(|&i| !code[i].branch()).find(|&i| code[i].writes() == Some(reg))?;
    let word = (code[set].op == "mtc1").then(|| code[set].args[0].clone())?;
    let mut low = 0;
    for i in (from..set).rev() {
        let insn = &code[i];
        if insn.args.first() != Some(&word) || insn.op.starts_with('s') && !insn.op.starts_with("sl") {
            continue;
        }
        let value = insn.args.last().and_then(|a| hex(a));
        match insn.op.as_str() {
            "ori" if insn.args.get(1) == Some(&word) => low = value? & 0xFFFF,
            "lui" => {
                let v = value?;
                return Some(if v > 0xFFFF { v & 0xFFFF_0000 } else { v << 16 } | low);
            }
            _ => return None,
        }
    }
    None
}

fn back(clean: &[char], mut at: usize) -> usize {
    while at > 0 && clean[at - 1].is_whitespace() {
        at -= 1;
    }
    at
}

/// The start of the line `at` opens, when it opens one.
fn line_start(clean: &[char], at: usize) -> Option<usize> {
    let start = clean[..at].iter().rposition(|&c| c == '\n')? + 1;
    clean[start..at].iter().all(|c| matches!(c, ' ' | '\t')).then_some(start)
}

/// Where the statement around `at` starts, no higher than `floor`.
fn statement(clean: &[char], at: usize, floor: usize) -> Option<usize> {
    let from = (floor..at).rev().find(|&i| matches!(clean[i], ';' | '{' | '}'))? + 1;
    (from..=at).find(|&i| !clean[i].is_whitespace())
}

/// The `{` of the block around `at`.
fn block(clean: &[char], at: usize, floor: usize) -> Option<usize> {
    let mut depth = 0;
    (floor..at).rev().find(|&i| {
        depth += i32::from(clean[i] == '}') - i32::from(clean[i] == '{');
        depth < 0
    })
}

/// The loop or `if` whose block opens at `open`.
fn header(clean: &[char], open: usize) -> Option<usize> {
    let close = back(clean, open).checked_sub(1).filter(|&i| clean[i] == ')')?;
    let mut depth = 0;
    let paren = (0..=close).rev().find(|&i| {
        depth += i32::from(clean[i] == ')') - i32::from(clean[i] == '(');
        depth == 0
    })?;
    let end = back(clean, paren);
    let from = (0..end).rev().find(|&i| !clean[i].is_alphanumeric())? + 1;
    let word: String = clean[from..end].iter().collect();
    // `} else if (..)` has no place in front of its `if`
    (matches!(word.as_str(), "for" | "while" | "if") && clean[..back(clean, from)].last().is_some_and(|c| matches!(c, ';' | '{' | '}'))).then_some(from)
}

/// An integer local whose next mention after `at` is a plain assignment: one every path from there comes to when there
/// is one, else one in a block opened since (what the test guards never runs, so no value is lost either way).
fn spare(clean: &[char], at: usize, end: usize, names: &[String]) -> Option<String> {
    let next = |n: &String, sure: bool| {
        let word = re(&format!(r"(?<![\w.>]){n}(?!\w)"));
        let Some(m) = word.search(slice(clean, 0, end), at) else { return false };
        let to = m[0].unwrap();
        let mut depth = 0;
        let mut least = 0;
        for &c in &clean[at..to] {
            depth += i32::from(c == '{') - i32::from(c == '}');
            least = least.min(depth);
        }
        // `depth > least`: the assignment is under a block opened since
        (!sure || depth == least) && re(&format!(r"{n}\s*=(?!=)[^;]*;")).match_at(clean, to).is_some_and(|m| word.search(slice(clean, 0, m[1].unwrap()), to + 1).is_none())
            && (!sure || re(r"\b(?:goto|case|default|return|break|continue)\b").search(slice(clean, at, to), 0).is_none())
    };
    names.iter().find(|n| next(n, true)).or_else(|| names.iter().find(|n| next(n, false))).cloned()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = asm.iter().collect();
    if !text.contains("mul.s") {
        return vec![];
    }
    let (code, labels) = listing(&text);
    let mut constants: Vec<u32> = vec![];
    for (i, insn) in code.iter().enumerate().filter(|(_, n)| n.op == "mul.s" && n.args.len() == 3) {
        let bits = [2, 1].into_iter().find_map(|k| constant(&code, i, &insn.args[k]));
        if let Some(bits) = bits.filter(|b| !constants.contains(b)) {
            if dead(&code, &labels, i + 1, &insn.args[0]) {
                constants.push(bits);
            }
        }
    }
    if constants.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, from, end) = (&part.clean, part.opening + 1, part.end);
    let named = |ty: &str| -> Vec<String> {
        let mut out = vec![];
        for m in re_m(&format!(r"^[ \t]*{ty}\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)\s*;")).find_all(slice(clean, from, end)) {
            let list: String = clean[from + m[2].unwrap()..from + m[3].unwrap()].iter().collect();
            out.extend(list.split(',').map(|n| n.trim().to_string()));
        }
        out
    };
    let (floats, words) = (named("(?:f32|float)"), named(INTEGER));
    let mut places: Vec<(usize, usize, String)> = vec![];
    for m in re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\*\s*[0-9]*\.[0-9]*f?").find_all(slice(clean, from, end)) {
        let at = from + m[0].unwrap();
        let local: String = clean[at..from + m[3].unwrap()].iter().collect();
        if !floats.contains(&local) {
            continue;
        }
        let Some(mut start) = statement(clean, at, part.opening) else { continue };
        // a declaration: nothing but declarations may stand in front of it
        if re(r"(?!return\b|else\b)[A-Za-z_]\w*\s+\**\s*[A-Za-z_]").match_at(clean, start).is_some() {
            continue;
        }
        for level in 0..=LEVELS {
            if level > 0 {
                let Some(open) = block(clean, start, from) else { break };
                let Some(outer) = header(clean, open) else { break };
                let mut depth = 0;
                let Some(close) = (open..end).find(|&i| {
                    depth += i32::from(clean[i] == '{') - i32::from(clean[i] == '}');
                    depth == 0
                }) else { break };
                if written_in(clean, &cs(&local), outer, close) {
                    break;
                }
                start = outer;
            }
            if line_start(clean, start).is_some() && !places.iter().any(|p| p.1 == start) {
                places.push((level, start, local.clone()));
            }
        }
    }
    // The constant the draft already multiplies by is not the one it lacks.
    let present: String = slice(clean, from, end).iter().collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for bits in constants {
        let Some(literal) = float_text(u128::from(bits)) else { continue };
        if re(&format!(r"\*\s*{}(?!\w)", literal.replace('.', r"\."))).search(&cs(&present), 0).is_some() {
            continue;
        }
        let scaled = ["scaled", "scaled_1", "scaled_2", "scaled_3"].into_iter().find(|n| !present.contains(&format!("{n} ")));
        let Some(scaled) = scaled else { continue };
        let never = if literal.starts_with('-') { '>' } else { '<' };
        for (_, start, local) in &places {
            let Some(word) = spare(clean, *start, end, &words) else { continue };
            let line = line_start(clean, *start).unwrap();
            let p: String = clean[line..*start].iter().collect();
            let made = format!(
                "{p}{{\n{p}    f32 {scaled} = {local} * {literal};\n{p}    if ({local} > 0.0f) {{\n{p}        if ({scaled} {never} 0.0f) {{\n{p}            {word} = 1;\n{p}        }}\n{p}    }}\n{p}}}\n"
            );
            out.push((cs("dead_float_product_reader"), edit(source, &[(line, line, cs(&made))])));
            if out.len() == LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_float_product_reader.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOUDEST: &str = "\
void f(P *p) {
    s32 j;
    s32 n;
    f32 max;

    max = 0.0f;
    n = 0;
    for (j = 0; j < 4; j++) {
        if (max < p[j].v) {
            max = p[j].v;
        }
    }
    for (j = 0; j < 4; j++) {
        if (max * 0.5f < p[j].v) {
            n++;
        }
    }
    p->n = n;
}
";
    const TARGET: &str = "\
glabel f
/* 0 80000000 3C013C23 */  lui        $at, (0x3C23D70A >> 16)
/* 4 80000004 3421D70A */  ori        $at, $at, (0x3C23D70A & 0xFFFF)
/* 8 80000008 44810000 */  mtc1       $at, $fv0
/* C 8000000C 46003082 */  mul.s      $fv1, $ft1, $fv0
.L80000010:
/* 10 80000010 C4840000 */  lwc1       $fv0, 0x0($a0)
/* 14 80000014 46163082 */  mul.s      $fv1, $ft1, $fs1
/* 18 80000018 4600103C */  c.lt.s     $fv1, $fv0
/* 1C 8000001C 4501FFFC */  bc1t       .L80000010
/* 20 80000020 00000000 */   nop
/* 24 80000024 03E00008 */  jr         $ra
/* 28 80000028 00000000 */   nop
";

    fn made(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_product_nothing_reads_is_tested_under_a_test() {
        let out = made(LOUDEST, TARGET);
        // in front of the `if` in the loop `j` is read next, by the subscript, and `n` by its step: only in front of the loop
        assert_eq!(out.len(), 1, "{out:#?}");
        let want = "    {\n        f32 scaled = max * 0.01f;\n        if (max > 0.0f) {\n            if (scaled < 0.0f) {\n                j = 1;\n            }\n        }\n    }\n    for (j = 0; j < 4; j++) {\n        if (max * 0.5f";
        assert!(out[0].contains(want), "{}", out[0]);
    }

    #[test]
    fn a_product_that_is_read_on_a_path_is_left_alone() {
        // read behind the loop
        let read = TARGET.replace("lwc1       $fv0, 0x0($a0)", "beqz       $v0, .L80000024").replace("/* 14", " nop\n/* 14").replace("/* 24", ".L80000024:\n swc1 $fv1, 0x0($a0)\n/* 24");
        assert!(made(LOUDEST, &read).is_empty());
        // a second product: the first one's declaration is no place
        let two = made(&LOUDEST.replace("    for (j = 0; j < 4; j++) {\n        if (max * 0.5f", "    {\n        f32 scaled = max * 0.25f;\n        n = scaled;\n    }\n    for (j = 0; j < 4; j++) {\n        if (max * 0.5f"), TARGET);
        assert!(two.iter().all(|t| t.contains("    {\n        f32 scaled = max * 0.25f;\n        n = scaled;\n    }\n")) && two.len() == 1, "{two:#?}");
        // the draft has it already
        assert!(made(&LOUDEST.replace("0.5f", "0.01f"), TARGET).is_empty());
    }

    #[test]
    fn a_call_ends_a_scratch_register_and_keeps_a_saved_one() {
        let code = |r: &str| format!("mul.s {r}, $ft1, $fv0\njal g\nnop\nswc1 {r}, 0x0($a0)\njr $ra\nnop\n");
        let is_dead = |r: &str| {
            let (code, labels) = listing(&code(r));
            dead(&code, &labels, 1, r)
        };
        assert!(is_dead("$ft2") && !is_dead("$fs2") && !is_dead("$fa0"));
    }
}
