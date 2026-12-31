//! Rust-only repair: argument registers a function only forwards, before a call that also takes stack words.
//!
//! m2c names a parameter by the argument register the function reads. A function that hands `$a1`..`$a3` (or all
//! four) on to a callee unread is declared without them, and where that call also takes words on the stack m2c lists
//! only the stack words, which then stand in register positions: `g((s32) a0->f56)` for
//! `g(arg0, arg1, arg2, arg3, (s32) arg0->f56)`, `g(&sp2C, arg4, arg5, arg6)` for `g(&sp2C, arg1, arg2, arg3, arg4,
//! arg5, arg6)`. `passthrough_param_gap` restores one register in a gap of the signature; this restores every
//! forwarded register of a call at once, proved from the target: the entry value of the register reaches every `jal`
//! of the callee, the words stored at 0x10, 0x14, .. before each `jal` are the same number, and the draft's arguments
//! plus the inserted registers are exactly four plus those words. Cases: N64 wrappers (KMC GCC 2.7.2 and IDO), an
//! 8-instruction one 169 -> 0 and a three-way dispatcher 2276 -> 0.
use super::aero_text::{split_top, text, trim_span};
use super::csource::blank;
use super::integer_repair_support::{calls, edit, view, View};
use super::passthrough_argument_repairs::entry_arguments_reach_site;
use super::pattern_repairs::{finditer, re, re_m, span, Edit};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "forwarded_registers_stack_words",
    families: &["forwarded_registers_stack_words"],
    needs: &["source", "name", "asm", "header", "callees"],
    order: 92,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "forwarded_registers_stack_words";
const MAX_CALLEES: usize = 4;

/// What the target shows for one callee: the registers every `jal` of it gets from the function's own entry, and the
/// number of stack words.
struct Evidence {
    forwarded: Vec<usize>,
    words: usize,
}

/// The words stored at 0x10, 0x14, .. between the previous call and the `n`-th `jal` of `callee` (its delay slot
/// included). `None` when the offsets are not the outgoing area of an O32 call: something stored below 0x10, an address
/// taken at or below the last word, or one of them loaded again.
fn stack_words(rows: &[(String, Vec<char>)], at: usize) -> Option<usize> {
    let store = re(r"^\$(\w+),\s*(0x[0-9A-Fa-f]+|\d+)\(\$sp\)$");
    let number = |s: &str| if let Some(h) = s.strip_prefix("0x") { usize::from_str_radix(h, 16).ok() } else { s.parse().ok() };
    let mut offsets = BTreeSet::new();
    let mut i = at + 1;
    loop {
        let (op, args) = rows.get(i)?;
        if i < at && matches!(op.as_str(), "jal" | "jalr") {
            break;
        }
        if matches!(op.as_str(), "sw" | "swc1" | "sdc1" | "sh" | "sb") {
            if let Some(m) = store.match_at(args, 0) {
                let register = text(args, m[2]?, m[3]?);
                let offset = number(&text(args, m[4]?, m[5]?))?;
                // saved registers and the return address are the frame's own
                let saved = register == "ra" || register == "fp" || register.starts_with('s') || register.starts_with("fs");
                if !saved {
                    if offset < 0x10 || !matches!(op.as_str(), "sw" | "swc1") {
                        return None;
                    }
                    offsets.insert(offset);
                }
            }
        }
        if i == 0 {
            break;
        }
        // the delay slot first, then backwards from the instruction before the jal
        i = if i == at + 1 { at.checked_sub(1)? } else { i - 1 };
    }
    let mut words = 0;
    while offsets.contains(&(0x10 + 4 * words)) {
        words += 1;
    }
    if words == 0 {
        return None;
    }
    let top = 0x10 + 4 * words;
    let address = re(r"^\$\w+,\s*\$sp,\s*(0x[0-9A-Fa-f]+|\d+)$");
    let load = re(r"^\$\w+,\s*(0x[0-9A-Fa-f]+|\d+)\(\$sp\)$");
    for (op, args) in rows {
        let hit = match op.as_str() {
            "addiu" => address.match_at(args, 0),
            "lw" | "lh" | "lhu" | "lb" | "lbu" | "lwc1" => load.match_at(args, 0),
            _ => None,
        };
        if let Some(m) = hit {
            let offset = number(&text(args, m[2]?, m[3]?))?;
            if (0x10..top).contains(&offset) {
                return None;
            }
        }
    }
    Some(words)
}

fn evidence(asm: &[char], callee: &str) -> Option<Evidence> {
    let rows = instructions(asm);
    // a float in $f12 moves the integer registers, and a 64-bit `sd` is not an O32 frame
    if rows.iter().any(|(op, args)| {
        op == "sd" || (matches!(op.as_str(), "lwc1" | "ldc1" | "mov.s" | "mov.d" | "cvt.s.w" | "cvt.s.d" | "cvt.d.s" | "cvt.d.w" | "add.s" | "sub.s" | "mul.s" | "div.s" | "neg.s")
            && (text(args, 0, args.len()).starts_with("$f12") || text(args, 0, args.len()).starts_with("$fa0")))
            || (op == "mtc1" && (text(args, 0, args.len()).ends_with("$f12") || text(args, 0, args.len()).ends_with("$fa0")))
    }) {
        return None;
    }
    let sites: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, (op, args))| op == "jal" && text(args, 0, args.len()).trim() == callee)
        .map(|(i, _)| i)
        .collect();
    if sites.is_empty() || sites.len() > 8 {
        return None;
    }
    let mut found: Option<Evidence> = None;
    for (n, &at) in sites.iter().enumerate() {
        let words = stack_words(&rows, at)?;
        let forwarded: Vec<usize> =
            (0..4).filter(|&k| entry_arguments_reach_site(asm, &cs(callee), &[k], &[], Some(n)) == Ok(true)).collect();
        match &found {
            Some(e) if e.words != words || e.forwarded != forwarded => return None,
            Some(_) => {}
            None => found = Some(Evidence { forwarded, words }),
        }
    }
    found.filter(|e| !e.forwarded.is_empty())
}

struct Signature {
    from: usize,
    to: usize,
    /// (slot, declaration)
    params: Vec<(usize, String)>,
}

/// The definition's parameters, each `.. argK` and none a float passed by value: anything else and the slots are unknown.
fn signature(part: &View, name: &str) -> Option<Signature> {
    let head = text(&part.clean, 0, part.opening);
    let found = finditer(&re(&format!(r"\b{name}\s*\(([^()]*)\)\s*\Z")), &part.clean, 0, head.chars().count());
    let (from, to) = span(found.last()?, 1);
    let mut params = vec![];
    let whole = text(&part.source, from, to);
    if whole.trim().is_empty() || whole.trim() == "void" {
        return Some(Signature { from, to, params });
    }
    for (a, b) in split_top(&part.clean, from, to, ",") {
        let declaration = text(&part.source, a, b).trim().to_string();
        let slot = declaration.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next()?.strip_prefix("arg")?.parse().ok()?;
        let float = declaration.split_whitespace().any(|w| matches!(w, "f32" | "f64" | "float" | "double")) && !declaration.contains('*');
        if float || params.last().is_some_and(|(k, _)| *k >= slot) {
            return None;
        }
        params.push((slot, declaration));
    }
    Some(Signature { from, to, params })
}

struct Fill {
    edits: Vec<Edit>,
    inserted: BTreeSet<usize>,
}

/// Every call of `callee` with the forwarded registers put in, and its prototype widened to match.
fn fill(part: &View, header: &[char], callees: &[char], callee: &str, proof: &Evidence) -> Option<Fill> {
    let want = 4 + proof.words;
    let sites = calls(part, &cs(callee));
    if sites.is_empty() {
        return None;
    }
    let float = re(r"\d\.\d|\b(?:f32|f64|float|double)\b(?!\s*\*)");
    let mut edits = vec![];
    let mut inserted = BTreeSet::new();
    // where the registers went in the first call that changed: the prototype gains them at the same places
    let mut pattern: Option<(usize, Vec<usize>)> = None;
    for &(open, close) in &sites {
        let spans = if text(&part.clean, open, close).trim().is_empty() { vec![] } else { split_top(&part.clean, open, close, ",") };
        let old: Vec<String> = spans.iter().map(|&(a, b)| text(&part.source, a, b).trim().to_string()).collect();
        if old.len() == want {
            continue;
        }
        let mut rest = old.iter().peekable();
        let mut new = vec![];
        let mut places = vec![];
        for k in 0..4 {
            let value = format!("arg{k}");
            if !proof.forwarded.contains(&k) {
                let next = rest.next()?;
                if k == 0 && float.search(&cs(next), 0).is_some() {
                    return None;
                }
                new.push(next.clone());
            } else if rest.peek().is_some_and(|a| **a == value) {
                new.push(rest.next()?.clone());
                inserted.insert(k);
            } else {
                new.push(value);
                places.push(k);
                inserted.insert(k);
            }
        }
        new.extend(rest.cloned());
        if new.len() != want || places.is_empty() {
            return None;
        }
        match &pattern {
            Some((count, p)) if *count != old.len() || *p != places => return None,
            Some(_) => {}
            None => pattern = Some((old.len(), places)),
        }
        edits.push((open, close, cs(&new.join(", "))));
    }
    let (count, places) = pattern?;
    // a contract in the header or the matched callees with another arity says the reading is wrong
    let evidence = blank(&[header, &['\n'][..], callees].concat());
    let declared = re_m(&format!(r"^[ \t]*(?:extern\s+)?[A-Za-z_][\w \t\*]*[ \t\*]{callee}\s*\(([^()]*)\)\s*[;{{]"));
    for m in finditer(&declared, &evidence, 0, evidence.len()) {
        let (a, b) = span(&m, 1);
        let params = text(&evidence, a, b);
        // a float first parameter travels in $f12, which nothing here follows when it is only passed on
        let first = params.split(',').next().unwrap_or("");
        if (re(r"\b(?:f32|f64|float|double)\b").search(&cs(first), 0).is_some() && !first.contains('*')) && proof.forwarded.contains(&0) {
            return None;
        }
        if !params.trim().is_empty() && (params.contains("...") || params.trim() == "void" || split_top(&evidence, a, b, ",").len() != want) {
            return None;
        }
    }
    for m in finditer(&declared, &part.clean, 0, part.opening) {
        let (a, b) = span(&m, 1);
        let params = text(&part.source, a, b).trim().to_string();
        if params.is_empty() {
            continue;
        }
        let mut list: Vec<String> = if params == "void" { vec![] } else { split_top(&part.clean, a, b, ",").iter().map(|&(x, y)| text(&part.source, x, y).trim().to_string()).collect() };
        if list.len() == want {
            continue;
        }
        if list.len() != count || params.contains("...") {
            return None;
        }
        for &k in &places {
            list.insert(k, "s32".to_string());
        }
        edits.push((a, b, cs(&list.join(", "))));
    }
    Some(Fill { edits, inserted })
}

fn child(part: &View, signature: &Signature, fills: &[&Fill]) -> Option<Vec<char>> {
    let inserted: BTreeSet<usize> = fills.iter().flat_map(|f| f.inserted.iter().copied()).collect();
    let mut params = signature.params.clone();
    let top = params.iter().map(|p| p.0).chain(inserted.iter().copied()).max()?;
    // C passes parameters by position: every slot below the last one is declared
    for k in 0..=top.min(3) {
        if !params.iter().any(|p| p.0 == k) {
            let name = format!("arg{k}");
            if !inserted.contains(&k) && re(&format!(r"\b{name}\b")).search(&part.clean, 0).is_some() {
                return None;
            }
            params.push((k, format!("s32 {name}")));
        }
    }
    params.sort_by_key(|p| p.0);
    if params.windows(2).any(|w| w[0].0 + 1 != w[1].0) {
        return None;
    }
    let mut edits: Vec<Edit> = fills.iter().flat_map(|f| f.edits.iter().cloned()).collect();
    if params != signature.params {
        let list = params.iter().map(|p| p.1.as_str()).collect::<Vec<_>>().join(", ");
        edits.push((signature.from, signature.to, cs(&list)));
    }
    Some(edit(&part.source, &edits))
}

pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char], callees: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if asm.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let fname = text(name, 0, name.len());
    let Some(signature) = signature(&part, &fname) else { return vec![] };
    // a prototype of the function itself would disagree with the widened definition
    if !finditer(&re(&format!(r"\b{fname}\s*\([^()]*\)\s*;")), &part.clean, 0, part.opening).is_empty() {
        return vec![];
    }
    let mut targets: Vec<String> = vec![];
    for (op, args) in instructions(asm) {
        let callee = text(&args, 0, args.len()).trim().to_string();
        if op == "jal" && callee != fname && re(r"\A[A-Za-z_]\w*\Z").match_at(&cs(&callee), 0).is_some() && !targets.contains(&callee) {
            targets.push(callee);
        }
    }
    let mut fills = vec![];
    for callee in targets {
        if fills.len() == MAX_CALLEES {
            break;
        }
        if let Some(f) = evidence(asm, &callee).and_then(|proof| fill(&part, header, callees, &callee, &proof)) {
            fills.push(f);
        }
    }
    let mut out = vec![];
    let all: Vec<&Fill> = fills.iter().collect();
    if let Some(c) = (!all.is_empty()).then(|| child(&part, &signature, &all)).flatten() {
        out.push((cs(FAMILY), c));
    }
    if fills.len() > 1 {
        for f in &fills {
            if let Some(c) = child(&part, &signature, &[f]) {
                out.push((cs(FAMILY), c));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, tuple};
    match name {
        "forwarded_registers_stack_words.variants" => {
            let get = |i: usize| a.get(i).copied().map_or_else(Vec::new, super::fmt::text);
            let v = variants(&get(0), &get(1), &get(2), &get(3), &get(4));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The listing as splat writes it: the comment with the address on every instruction.
    fn listing(asm: &str) -> String {
        asm.lines().enumerate().map(|(i, l)| if l.starts_with("glabel") || l.is_empty() { format!("{l}\n") } else { format!("/* {:X} {:08X} 00000000 */  {l}\n", i * 4, 0x80000000u32 + i as u32 * 4) }).collect()
    }

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(&listing(asm)), &[], &[]).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    const ONE: &str = "glabel f\naddiu $sp, $sp, -0x20\nsw $ra, 0x18($sp)\nlh $v0, 0x56($a0)\njal g\nsw $v0, 0x10($sp)\nlw $ra, 0x18($sp)\njr $ra\naddiu $sp, $sp, 0x20\n";

    #[test]
    fn a_stack_word_leaves_the_first_register_position() {
        let got = run("M2C_UNK g(s32); /* extern */\n\nvoid f(void *arg0) {\n    g((s32) M2C_FIELD(arg0, s16 *, 0x56));\n}\n", ONE);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("M2C_UNK g(s32, s32, s32, s32, s32);"), "{}", got[0]);
        assert!(got[0].contains("void f(void *arg0, s32 arg1, s32 arg2, s32 arg3) {"), "{}", got[0]);
        assert!(got[0].contains("g(arg0, arg1, arg2, arg3, (s32) M2C_FIELD(arg0, s16 *, 0x56));"), "{}", got[0]);
    }

    #[test]
    fn skipped_registers_go_before_the_stack_parameters() {
        let asm = "glabel f\naddiu $sp, $sp, -0x30\nsw $ra, 0x24($sp)\nlw $t0, 0x40($sp)\njal g\nsw $t0, 0x10($sp)\naddiu $a0, $zero, 1\njr $ra\nnop\n";
        // $a0 is written after the call only
        let got = run("void f(s32 arg0, s32 arg4) {\n    g(arg4);\n}\n", asm);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("void f(s32 arg0, s32 arg1, s32 arg2, s32 arg3, s32 arg4) {"), "{}", got[0]);
        assert!(got[0].contains("g(arg0, arg1, arg2, arg3, arg4);"), "{}", got[0]);
    }

    #[test]
    fn declines_without_the_evidence() {
        let source = "void f(void *arg0) {\n    g(1);\n}\n";
        // no asm; a register written before the call leaves too few arguments; a local's address taken at the word;
        // the word read back; a float first argument; no stack word
        assert!(variants(&cs(source), &cs("f"), &[], &[], &[]).is_empty());
        assert!(!run(source, ONE).is_empty());
        assert!(run(source, &ONE.replace("lh $v0, 0x56($a0)", "lh $v0, 0x56($a0)\naddiu $a1, $zero, 2")).is_empty());
        assert!(run(source, &ONE.replace("jal g", "addiu $a2, $sp, 0x10\njal g")).is_empty());
        assert!(run(source, &ONE.replace("lw $ra, 0x18($sp)", "lw $v0, 0x10($sp)\nlw $ra, 0x18($sp)")).is_empty());
        assert!(run(source, &ONE.replace("jal g", "mtc1 $zero, $f12\njal g")).is_empty());
        assert!(run(source, &ONE.replace("sw $v0, 0x10($sp)", "nop")).is_empty());
        // the registers are another call's results after an earlier call
        assert!(run(source, &ONE.replace("jal g", "jal h\nnop\njal g")).is_empty());
        // two words stored, one argument drafted: the count does not add up
        assert_eq!(run(source, &ONE.replace("jal g", "sw $v0, 0x14($sp)\njal g")).len(), 0);
        // a prototype of another arity
        let header = "void g(s32 a, s32 b);\n";
        assert!(variants(&cs(source), &cs("f"), &cs(&listing(ONE)), &cs(header), &[]).is_empty());
        // a callee whose first parameter is a float takes it in $f12, not in $a0
        let header = "void g(f32 a, s32 b, s32 c, s32 d, s32 e);\n";
        assert!(variants(&cs(source), &cs("f"), &cs(&listing(ONE)), &cs(header), &[]).is_empty());
    }
}
