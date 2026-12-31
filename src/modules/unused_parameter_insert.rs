//! unused_parameter_insert.py: a parameter the function never reads, put back between the ones it does.
//!
//! Never into an argument register the target reads before writing it: the parameters after it would move on, and the
//! register the function works from would be one the C never reads. A two-parameter matrix converter whose phantom
//! `f32` pushed the output pointer from `$a1` to `$a2` scored closer than the right signature, and every later search
//! kept the wrong one. The same holds for ARM's `r0`-`r3`, where a float takes an integer register like any word: a GBA
//! function with two output pointers went 55 -> 5 with a phantom `f32` before the second.
use super::csource::strip as strip_ws;
use super::hand_found_support::instructions;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, slice};
use super::{escape, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unused_parameter_insert",
    families: &["unused_parameter_insert"],
    needs: &["source", "name", "header", "asm"],
    order: 2000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "unused_parameter_insert";
const UNUSED: &str = "unused_parameter";
const LIMIT: usize = 12;

/// `_definition(clean, name, opening)`: the span between the parentheses of `name`'s definition.
fn definition(clean: &[char], name: &[char], opening: usize) -> Option<(usize, usize)> {
    let n: String = escape(name).iter().collect();
    let r = re(&format!(r"\b{n}\s*\("));
    let found = finditer(&r, clean, 0, opening).pop()?;
    let end = found[1].unwrap();
    let close = clean[..opening.min(clean.len())].iter().skip(end).rposition(|&c| c == ')')? + end;
    Some((end, close))
}

/// Whether the listing is ARM or Thumb code: MIPS names its registers with a `$`, PowerPC and x86 have none of these.
fn is_arm(code: &[(Text, Vec<Text>)]) -> bool {
    let known = re(r"(?:push|pop|bx|ldrs?[bh]?|strs?[bh]?|stmfd|ldmfd|movs)\Z");
    code.iter().any(|(op, _)| known.match_at(op, 0).is_some()) && !code.iter().any(|(_, args)| args.iter().any(|a| a.contains(&'$')))
}

/// `live_in_arguments` for ARM and Thumb: `r0`-`r3` read before they are written, up to the first branch or call.
fn arm_live_in(code: &[(Text, Vec<Text>)]) -> BTreeSet<usize> {
    let register = re(r"\br([0-3])\b");
    let numbers = |arg: &[char]| -> Vec<usize> {
        // a pool load's comment (`@ =0x03000000`) is no operand
        let end = arg.iter().position(|&c| c == '@' || c == ';').unwrap_or(arg.len());
        finditer(&register, arg, 0, end).iter().map(|m| arg[m[2].unwrap()].to_digit(10).unwrap() as usize).collect()
    };
    let (mut live, mut written) = (BTreeSet::new(), BTreeSet::new());
    for (op, args) in code {
        let op: String = op.iter().collect();
        if op.starts_with('b') && !op.starts_with("bic") {
            // `bx r1` and `blx r1` read their register, and a call's arguments are the caller's own business
            break;
        }
        // stores, comparisons and register lists read every operand; `push {r0-r3}` homes them, which is no read
        if op.starts_with("push") || op.starts_with("stm") {
            continue;
        }
        let reads_first = op.starts_with("str") || op.starts_with("cmp") || op.starts_with("cmn") || op.starts_with("tst");
        // `adds r1, #4` and `ands r1, r2` read their destination too; `movs`, `ldr`, `lsls r1, r2, #4` do not
        let two = args.len() == 2 && !["mov", "mvn", "neg", "rsb", "ldr", "lds", "adr"].iter().any(|p| op.starts_with(p));
        let home = op.starts_with("str") && args.get(1).is_some_and(|a| a.windows(2).any(|w| w == ['s', 'p']));
        for (i, arg) in args.iter().enumerate() {
            if i > 0 || (reads_first && !home) || two {
                live.extend(numbers(arg).into_iter().filter(|n| !written.contains(n)));
            }
        }
        if !reads_first {
            written.extend(args.first().map(|a| numbers(a)).unwrap_or_default());
        }
    }
    live
}

/// The integer argument registers (0-3) the code reads before it writes them, up to the first branch or call and (MIPS)
/// its delay slot. Saving one to its home slot on the stack is no read: a compiler does that for a parameter the C
/// never touches.
fn live_in_arguments(asm: &[char]) -> BTreeSet<usize> {
    let register = re(r"\$(?:a([0-3])\b|([4-7])\b)");
    let (mut live, mut written) = (BTreeSet::new(), BTreeSet::new());
    // registers saved to their home slots, by the slot: a later load of one reads the argument after all
    let mut homed: Vec<(Vec<char>, usize)> = vec![];
    let mut last = false;
    for (op, args) in instructions(asm) {
        let op: String = op.iter().collect();
        let branch = op.starts_with('b') && op != "break" || matches!(op.as_str(), "j" | "jr" | "jal" | "jalr");
        let store = matches!(op.as_str(), "sb" | "sh" | "sw" | "sd" | "swl" | "swr" | "swc1" | "sdc1");
        let home = store && args.get(1).is_some_and(|a| a.windows(3).any(|w| w == ['$', 's', 'p']));
        // the first operand is written, except by stores, branches, moves to a coprocessor and hi/lo arithmetic
        let reads_first = store || branch || matches!(op.as_str(), "mtc1" | "dmtc1" | "ctc1" | "mtc0" | "mult" | "multu" | "dmult" | "dmultu" | "mthi" | "mtlo");
        for (i, arg) in args.iter().enumerate() {
            if i == 0 && home {
                for m in finditer(&register, arg, 0, arg.len()) {
                    let digit = |g: usize| m[2 * g].map(|at| arg[at].to_digit(10).unwrap() as usize);
                    if let Some(n) = digit(1).or_else(|| digit(2).map(|n| n - 4)) {
                        if !written.contains(&n) {
                            homed.push((args[1].clone(), n));
                        }
                    }
                }
                continue;
            }
            if i == 0 && !reads_first {
                continue;
            }
            for m in finditer(&register, arg, 0, arg.len()) {
                let digit = |g: usize| m[2 * g].map(|at| arg[at].to_digit(10).unwrap() as usize);
                if let Some(n) = digit(1).or_else(|| digit(2).map(|n| n - 4)) {
                    if !written.contains(&n) {
                        live.insert(n);
                    }
                }
            }
        }
        if !reads_first {
            if let Some(first) = args.first() {
                for m in finditer(&register, first, 0, first.len()) {
                    let digit = |g: usize| m[2 * g].map(|at| first[at].to_digit(10).unwrap() as usize);
                    if let Some(n) = digit(1).or_else(|| digit(2).map(|n| n - 4)) {
                        written.insert(n);
                    }
                }
            }
        }
        if last {
            break;
        }
        last = branch;
    }
    for (op, args) in instructions(asm) {
        let load = matches!(op.iter().collect::<String>().as_str(), "lb" | "lbu" | "lh" | "lhu" | "lw" | "lwu" | "ld" | "lwc1" | "ldc1");
        if load {
            live.extend(homed.iter().filter(|h| args.get(1) == Some(&h.0)).map(|h| h.1));
        }
    }
    live
}

/// `variants(source, name, header='', asm='')`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(&format!(r"\b{UNUSED}\b")).search(source, 0).is_some() {
        return vec![];
    }
    let Some((start, end)) = definition(&part.clean, name, part.opening) else { return vec![] };
    let parameters = slice(&part.clean, start, end);
    let stripped: String = strip_ws(parameters).iter().collect();
    let has_dots = parameters.windows(3).any(|w| w == ['.', '.', '.']);
    if parameters.contains(&'(') || has_dots || stripped.is_empty() || stripped == "void" {
        return vec![];
    }
    // each place with the argument word an insertion there takes, and whether only floats come before it
    let code = instructions(asm);
    let arm = is_arm(&code);
    let live = if arm { arm_live_in(&code) } else { live_in_arguments(asm) };
    let (wide, float) = (re(r"\b(?:f64|s64|u64|double|long\s+long)\b[^*]*$"), re(r"\b(?:f32|float|f64|double)\b[^*]*$"));
    let (mut ends, mut at) = (vec![], start);
    let (mut word, mut floats) = (0usize, true);
    for parameter in parameters.split(|&c| c == ',') {
        at += parameter.len();
        if wide.search(parameter, 0).is_some() {
            word += word % 2 + 2;
        } else {
            word += 1;
        }
        floats &= float.search(parameter, 0).is_some();
        ends.push((at, word, floats));
        at += 1;
    }
    let mut result = vec![];
    let mut context = source.to_vec();
    context.extend_from_slice(header);
    let f32_seen = re(r"\bf32\b").search(&context, 0).is_some();
    // the target reads an argument register past the parameters and never `$a0`: the unread one comes first
    let words = ends.last().map_or(0, |e| e.1);
    // the last of five parameters is read from the stack: there m2c's own numbering, a list that starts at `arg1`, says it
    let numbered = words >= 4 && re(r"^[^,]*\barg1\s*(?:,|$)").search(parameters, 0).is_some();
    if !live.contains(&0) && live.contains(&1) && (numbered || live.iter().any(|&n| n >= words)) && ends.first().is_some_and(|e| !e.2 && e.1 == 1) {
        for kind in ["void *", "s32 "] {
            let ins: Text = format!("{kind}{UNUSED}, ").chars().collect();
            result.push((FAMILY.to_string(), edit(source, &[(start, start, ins)])));
        }
    }
    for (place, word, floats) in ends.into_iter().rev() {
        for kind in ["f32", "s32"] {
            if kind == "f32" && !f32_seen {
                continue;
            }
            // a float after only floats goes in $f14, not in an integer register (MIPS)
            if live.contains(&word) && !(!arm && kind == "f32" && floats && word < 2) {
                continue;
            }
            let ins: Text = format!(", {kind} {UNUSED}").chars().collect();
            result.push((FAMILY.to_string(), edit(source, &[(place, place, ins)])));
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unused_parameter_insert.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            let asm = a.get(3).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header, &asm), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leading_parameter_when_a1_is_read_and_a0_never_is() {
        let src = cs("void f(void *b) {\n    g(b);\n}\n");
        let run = |asm: &str| variants(&src, &cs("f"), &cs(""), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect::<String>()).collect::<Vec<_>>();
        assert!(run("addu $s3, $a1, $zero\njr $ra\nnop\n").iter().any(|t| t.contains("f(void *unused_parameter, void *b)")));
        assert!(run("addu $s3, $a0, $a1\njr $ra\nnop\n").iter().all(|t| !t.contains("unused_parameter, void")));
    }
    #[test]
    fn a_spill_read_back_after_a_call_is_a_read() {
        let src = cs("void f(void *b, f32 *c) {\n    g(b, c);\n}\n");
        let run = |asm: &str| variants(&src, &cs("f"), &cs(""), &cs(asm)).into_iter().any(|(_, t)| t.iter().collect::<String>().contains("*b, s32 unused_parameter, f32 *c"));
        assert!(run("sw $a1, 0x24($sp)\njal g\nnop\njr $ra\nnop\n"));
        assert!(!run("sw $a1, 0x24($sp)\njal g\nnop\nlw $t6, 0x24($sp)\njr $ra\nnop\n"));
    }
    #[test]
    fn a_leading_parameter_before_four_that_reach_the_stack() {
        let run = |first: &str| {
            let src = cs(&format!("void f(void *{first}, s32 b, s32 c, s32 d) {{\n    g({first}, b, c, d);\n}}\n"));
            variants(&src, &cs("f"), &cs(""), &cs("lw $s0, 0x28($sp)\naddu $s3, $a1, $zero\njal g\nnop\n"))
                .iter()
                .any(|(_, t)| t.iter().collect::<String>().contains("f(void *unused_parameter, void *"))
        };
        assert!(run("arg1"));
        assert!(!run("list"));
    }

    use crate::modules::cs;

    fn inserts(asm: &str) -> Vec<String> {
        let src = "void f(void *m, s32 *out) {\n    *out = 0;\n}\n";
        variants(&cs(src), &cs("f"), &cs(""), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn keeps_the_register_the_target_reads_on_its_parameter() {
        let all = inserts("");
        assert_eq!(all.len(), 2, "{all:?}");
        let gated = inserts("addiu $sp, $sp, -0x8\naddiu $a3, $a1, 0x24\nsw $zero, 0x0($a1)\njr $ra\nnop\n");
        assert_eq!(gated.len(), 1, "{gated:?}");
        assert!(gated[0].contains("s32 *out, s32 unused_parameter"), "{gated:?}");
        // written first, or only saved to its home: not read
        assert_eq!(inserts("li $a1, 1\nsw $a1, 0x0($a0)\njr $ra\nnop\n").len(), 2);
        assert_eq!(inserts("sw $a1, 0x4($sp)\njr $ra\nnop\n").len(), 2);
    }

    #[test]
    fn keeps_an_arm_register_the_target_reads_on_its_parameter() {
        let source = "typedef float f32;\nvoid f(void *m, s32 *out) {\n    *out = 0;\n}\n";
        let run = |asm: &str| -> Vec<String> { variants(&cs(source), &cs("f"), &cs(""), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect() };
        // moved to a saved register, stored through, or stepped: r1 is `out`, and no `f32` may take it
        for read in ["adds r5, r1, #0", "str r0, [r1]", "adds r1, #4"] {
            let out = run(&format!("push {{r4, r5, lr}}\nmovs r0, #0\n{read}\npop {{r4, r5, pc}}\n"));
            assert!(!out.is_empty() && out.iter().all(|t| t.contains("s32 *out, ")), "{read}: {out:?}");
        }
        // written first, or never read: the phantom may stand before it
        for other in ["ldr r1, _08000020 @ =0x03000000\nstr r0, [r1]", "movs r1, #0\nstr r1, [r0]", "bx lr"] {
            assert!(run(&format!("push {{lr}}\n{other}\n")).iter().any(|t| t.contains("unused_parameter, s32 *out")), "{other}");
        }
    }
}
