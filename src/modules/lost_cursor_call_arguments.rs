//! Rust-only repair: a call argument m2c lost, read through a cursor register the draft has no local for.
//!
//! ```text
//! void g(void);                            void g(void *);
//! var_s1 = var_s0 + 0xE4;                  var_s1 = var_s0 + 0xE4;
//! loop_2:                                  var_s3 = (u8 *) var_s0 + 0x7C;
//!     f(*var_s1);                     ->   loop_2:
//!     var_s1 += 4;                             f(*var_s1);
//!     g();                                     var_s1 += 4;
//!     if (var_s6 < 5) goto loop_2;             g(*(void **) var_s3);
//!                                              var_s3 += 4;
//!                                              if (var_s6 < 5) goto loop_2;
//! ```
//!
//! m2c takes a callee's arity from the prototype it is given. When that says `(void)` (a matched callee whose C never
//! reads its parameter), the argument's load is dead code to it, and so is the whole cursor the target walks for it:
//! `addiu $s3, $s0, 0x7C` before the loop, `lw $a0, 0x0($s3)` at the `jal`, `addiu $s3, $s3, 4`. The draft then has
//! `g();` and no `var_s3`, the function is short by a saved register and three instructions a call, and no family that
//! rewrites the cursors it does have can make up for the missing ones.
//!
//! The target says all of it, so this family writes the cursor back in m2c's own shape, named as m2c names a saved
//! register: a `u8 *var_sN` set from the base's local (`var_sM`, which the draft must have) before the innermost loop
//! around the call, the argument `*(void **) (var_sN + K)`, and the step after the call. The callee's `(void)` or
//! `()` prototype in the file becomes `(void *)`. Every lost cursor of the function goes into one child: the frame
//! and the saved registers only agree when all are back. The loop families then read these cursors with the
//! others (a 54-instruction N64 sprite-group destructor, SN GCC 2.7.2 -O2, three of five cursors lost: 3314 -> 1055,
//! and `typed_record_loops` from there 0).
//!
//! Declined unless: the register (`$s0`-`$s7`, `$fp`) has no `var_`/`temp_` local in the function; the target writes
//! it only by one `addiu $sN, $sM, K` from another saved register, one positive `addiu $sN, $sN, STEP` between the
//! load and the end of the call's delay slot, and its restore from the stack; it feeds exactly one call; the source
//! calls the callee as often as the target does (the nth call is the nth `jal`) and this call has no argument; and
//! a loop (a `do`/`while`/`for` block, or a label a later `goto` jumps back to) stands around the call.
//!
//! No JSON rule can say it: `asm_matches` with `{asm:name}` and `unnamed_in_body` reads one instruction pattern for a
//! site, but the nth call has to be paired with the nth `jal`, and the base, offset and step come from two further
//! instructions found by the register the first one names.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "lost_cursor_call_arguments",
    families: &["lost_cursor_call_arguments"],
    needs: &["source", "name", "asm"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "lost_cursor_call_arguments";

/// One line of the listing: `Label`, or `(op, operands)`.
enum Line {
    Label,
    Ins(String, Vec<String>),
}

fn lines(asm: &[char]) -> Vec<Line> {
    let mut out = vec![];
    for raw in asm.iter().collect::<String>().lines() {
        let mut code = raw.split('#').next().unwrap_or("").to_string();
        while let Some(start) = code.find("/*") {
            match code[start..].find("*/") {
                Some(end) => code.replace_range(start..start + end + 2, " "),
                None => code.truncate(start),
            }
        }
        let code = code.trim();
        if code.is_empty() {
            continue;
        }
        let first = code.split_whitespace().next().unwrap_or("");
        if code.ends_with(':') || matches!(first, "glabel" | "alabel" | "dlabel" | "jlabel") {
            out.push(Line::Label);
            continue;
        }
        if code.starts_with('.') || matches!(first, "endlabel" | "enddlabel" | "nonmatching") {
            continue;
        }
        let (op, rest) = code.split_once(char::is_whitespace).unwrap_or((code, ""));
        out.push(Line::Ins(op.to_ascii_lowercase(), rest.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect()));
    }
    out
}

fn number(text: &str) -> Option<i64> {
    let (neg, rest) = match text.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, text),
    };
    let v = match rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => rest.parse::<i64>().ok()?,
    };
    Some(if neg { -v } else { v })
}

/// `s3` of `$s3`, for the registers a function keeps across calls.
fn saved(reg: &str) -> Option<&str> {
    let r = reg.strip_prefix('$')?;
    (matches!(r, "s0" | "s1" | "s2" | "s3" | "s4" | "s5" | "s6" | "s7" | "fp" | "s8")).then_some(r)
}

/// Whether the instruction reads its first operand instead of writing it.
fn reads_first(op: &str) -> bool {
    let store = matches!(op, "sw" | "sh" | "sb" | "sd" | "swl" | "swr" | "sdl" | "sdr" | "swc1" | "sdc1");
    store || op.starts_with('b') && op != "break" || matches!(op, "jr" | "jalr" | "j" | "jal" | "mult" | "multu" | "div" | "divu" | "dmult" | "dmultu" | "ddiv" | "ddivu" | "mtc1" | "dmtc1" | "mtc0" | "mthi" | "mtlo")
        || op.starts_with('t') && op.len() <= 5 && !op.starts_with("tlb")
}

fn ends_window(op: &str) -> bool {
    matches!(op, "jal" | "jalr" | "jr" | "j") || op.starts_with('b') && op != "break"
}

/// A cursor the target walks for one call's first argument.
struct Cursor {
    reg: String,
    base: String,
    offset: i64,
    step: i64,
    at: i64,
    callee: String,
    /// which `jal` of that callee, counted from 0
    nth: usize,
}

/// `K($reg)` as (K, reg).
fn memory(operand: &str) -> Option<(i64, &str)> {
    let (k, rest) = operand.split_once('(')?;
    let reg = rest.strip_suffix(')')?;
    Some((if k.trim().is_empty() { 0 } else { number(k.trim())? }, reg.trim()))
}

fn cursors(asm: &[char]) -> (Vec<Cursor>, Vec<(String, usize)>) {
    let code = lines(asm);
    let ins = |i: usize| match code.get(i) {
        Some(Line::Ins(op, args)) => Some((op.as_str(), args)),
        _ => None,
    };
    let mut totals: Vec<(String, usize)> = vec![];
    let mut found: Vec<Cursor> = vec![];
    for i in 0..code.len() {
        let Some(("jal", args)) = ins(i) else { continue };
        let Some(callee) = args.first().cloned() else { continue };
        let nth = match totals.iter_mut().find(|(c, _)| *c == callee) {
            Some(t) => {
                t.1 += 1;
                t.1 - 1
            }
            None => {
                totals.push((callee.clone(), 1));
                0
            }
        };
        // the instruction that last set $a0: the delay slot's, else the nearest one before in this block
        let writes_a0 = |k: usize| ins(k).is_some_and(|(op, a)| a.first().map(String::as_str) == Some("$a0") && !reads_first(op));
        let mut setter = None;
        if writes_a0(i + 1) {
            setter = Some(i + 1);
        } else {
            let mut k = i;
            while k > 0 {
                k -= 1;
                match ins(k) {
                    Some((op, _)) if ends_window(op) => break,
                    None => break,
                    _ => {}
                }
                // an instruction in a delay slot belongs to the branch before it
                if k > 0 && ins(k - 1).is_some_and(|(op, _)| ends_window(op)) {
                    break;
                }
                if writes_a0(k) {
                    setter = Some(k);
                    break;
                }
            }
        }
        let Some(load) = setter else { continue };
        let Some(("lw", largs)) = ins(load) else { continue };
        let Some((at, reg)) = largs.get(1).and_then(|m| memory(m)) else { continue };
        if saved(reg).is_none() || at < 0 {
            continue;
        }
        // every write of the register: one init from another saved register, one step, the restore
        let (mut init, mut step, mut ok) = (None, None, true);
        for (k, line) in code.iter().enumerate() {
            let Line::Ins(op, a) = line else { continue };
            if a.first().map(String::as_str) != Some(reg) || reads_first(op) {
                continue;
            }
            let from_stack = op == "lw" && a.get(1).and_then(|m| memory(m)).is_some_and(|(_, r)| r == "$sp");
            if from_stack {
                continue;
            }
            let value = (op == "addiu" && a.len() == 3).then(|| number(&a[2])).flatten();
            match value {
                Some(v) if a[1] == reg && v > 0 && step.is_none() => step = Some((k, v)),
                Some(v) if a[1] != reg && saved(&a[1]).is_some() && v >= 0 && init.is_none() => init = Some((k, a[1].clone(), v)),
                _ => ok = false,
            }
        }
        let (Some((init_at, base, offset)), Some((step_at, by)), true) = (init, step, ok) else { continue };
        if init_at >= load || step_at <= load.min(i) || step_at > i + 1 {
            continue;
        }
        found.push(Cursor { reg: reg.to_string(), base, offset, step: by, at, callee, nth });
    }
    // a register that feeds two calls is not one call's cursor
    let once: Vec<Cursor> = {
        let regs: Vec<String> = found.iter().map(|c| c.reg.clone()).collect();
        found.into_iter().filter(|c| regs.iter().filter(|r| **r == c.reg).count() == 1).collect()
    };
    (once, totals)
}

fn literal(v: i64) -> String {
    if v < 10 {
        v.to_string()
    } else {
        format!("0x{v:X}")
    }
}

fn line_start(clean: &[char], at: usize) -> usize {
    (0..at).rev().find(|&k| clean[k] == '\n').map_or(0, |k| k + 1)
}

/// Where the innermost loop around `at` starts (the start of its line): a `do`/`while`/`for` block, or a label that a
/// `goto` after `at` jumps back to and whose block still stands at `at`.
fn loop_start(clean: &[char], opening: usize, end: usize, at: usize) -> Option<usize> {
    let mut blocks: Vec<usize> = vec![];
    for k in opening + 1..at {
        match clean[k] {
            '{' => blocks.push(k),
            '}' => {
                blocks.pop();
            }
            _ => {}
        }
    }
    let header = |brace: usize| -> bool {
        let from = (opening + 1..brace).rev().find(|&k| matches!(clean[k], ';' | '{' | '}')).map_or(opening + 1, |k| k + 1);
        let head: String = clean[from..brace].iter().collect();
        let head = head.trim();
        head == "do" || head.starts_with("while") && head[5..].trim_start().starts_with('(') || head.starts_with("for") && head[3..].trim_start().starts_with('(')
    };
    let block = blocks.iter().rev().find(|&&b| header(b)).copied();
    let label = re_m(r"^[ \t]*([A-Za-z_]\w*):[ \t]*$");
    let mut best = block.map(|b| line_start(clean, b));
    for m in finditer(&label, clean, opening + 1, at).iter().rev() {
        let (start, name) = (m[0].unwrap(), clean[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>());
        if block.is_some_and(|b| start < b) {
            break;
        }
        // the label's block is still open at the call
        let mut depth = 0i32;
        let open = clean[start..at].iter().all(|&c| {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            depth >= 0
        });
        if open && !finditer(&re(&format!(r"\bgoto\s+{name}\s*;")), clean, at, end).is_empty() {
            best = Some(line_start(clean, start));
            break;
        }
    }
    best
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (found, totals) = cursors(asm);
    if found.is_empty() {
        return vec![];
    }
    let body_has = |pattern: &str| !finditer(&re(pattern), clean, part.opening, part.end).is_empty();
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    let mut declared: Vec<String> = vec![];
    let mut inits: Vec<(usize, String)> = vec![];
    for c in &found {
        let (Some(reg), Some(base)) = (saved(&c.reg), saved(&c.base)) else { continue };
        let (local, from) = (format!("var_{reg}"), format!("var_{base}"));
        if !c.callee.chars().all(|ch| ch.is_alphanumeric() || ch == '_') || body_has(&format!(r"\b(?:var|temp)_{reg}(?:_\d+)?\b")) || !body_has(&format!(r"\b{from}\b")) {
            continue;
        }
        let calls = finditer(&re(&format!(r"\b{}\s*\(", c.callee)), clean, part.opening, part.end);
        if totals.iter().find(|(n, _)| *n == c.callee).map(|t| t.1) != Some(calls.len()) {
            continue;
        }
        let call = &calls[c.nth];
        let (start, open) = (call[0].unwrap(), call[1].unwrap());
        let Some(close) = (open..part.end).find(|&k| !clean[k].is_whitespace()).filter(|&k| clean[k] == ')') else { continue };
        let Some(semi) = (close + 1..part.end).find(|&k| !clean[k].is_whitespace()).filter(|&k| clean[k] == ';') else { continue };
        let first = line_start(clean, start);
        if !clean[first..start].iter().all(|ch| *ch == ' ' || *ch == '\t') {
            continue; // not a statement of its own
        }
        let indent: String = clean[first..start].iter().collect();
        let Some(before) = loop_start(clean, part.opening, part.end, start) else { continue };
        // a prototype in the file that takes nothing
        let protos = finditer(&re(&format!(r"\b{}\s*\(([^()]*)\)\s*;", c.callee)), clean, 0, part.opening);
        if let Some(p) = protos.first() {
            let (a, b) = (p[2].unwrap(), p[3].unwrap());
            let inside: String = clean[a..b].iter().collect();
            if !matches!(inside.trim(), "" | "void" | "void *") {
                continue;
            }
            if inside.trim() != "void *" && !edits.iter().any(|e| e.0 == a) {
                edits.push((a, b, cs("void *")));
            }
        }
        let read = if c.at == 0 { format!("*(void **) {local}") } else { format!("*(void **) ({local} + {})", literal(c.at)) };
        edits.push((open, close, cs(&read)));
        edits.push((semi + 1, semi + 1, cs(&format!("\n{indent}{local} += {};", literal(c.step)))));
        let set = if c.offset == 0 { format!("{indent}{local} = (u8 *) {from};\n") } else { format!("{indent}{local} = (u8 *) {from} + {};\n", literal(c.offset)) };
        match inits.iter_mut().find(|(at, _)| *at == before) {
            Some(slot) => slot.1.push_str(&set),
            None => inits.push((before, set)),
        }
        declared.push(format!("\n    u8 *{local};"));
    }
    if declared.is_empty() {
        return vec![];
    }
    edits.push((part.opening + 1, part.opening + 1, cs(&declared.concat())));
    for (at, text) in inits {
        edits.push((at, at, cs(&text)));
    }
    let child = edit(source, &edits);
    if child == source {
        return vec![];
    }
    vec![(cs(FAMILY), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "lost_cursor_call_arguments.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|v| v.1.iter().collect()).collect()
    }

    const SRC: &str = "void keep(void *);\nvoid drop(void);\nvoid f(void *arg0) {\n    s32 var_s6;\n    void **var_s1;\n    void *var_s0;\n\n    var_s0 = arg0;\n    var_s6 = 0;\n    var_s1 = var_s0 + 0xE4;\nloop_2:\n    keep(*var_s1);\n    var_s1 += 4;\n    var_s6 += 1;\n    drop();\n    if (var_s6 < 5) {\n        goto loop_2;\n    }\n}\n";
    const ASM: &str = "glabel f\n/* 0 0 */ addiu $sp, $sp, -0x20\n/* 4 4 */ sw $s3, 0x14($sp)\n/* 8 8 */ addu $s0, $a0, $zero\n/* c c */ addiu $s3, $s0, 0x7C\n/* 10 10 */ addiu $s1, $s0, 0xE4\n.L1:\n/* 14 14 */ lw $a0, 0x0($s1)\n/* 18 18 */ addiu $s1, $s1, 0x4\n/* 1c 1c */ jal keep\n/* 20 20 */ addiu $s6, $s6, 0x1\n/* 24 24 */ lw $a0, 0x0($s3)\n/* 28 28 */ jal drop\n/* 2c 2c */ addiu $s3, $s3, 0x4\n/* 30 30 */ slti $v0, $s6, 0x5\n/* 34 34 */ bnez $v0, .L1\n/* 38 38 */ nop\n/* 3c 3c */ lw $s3, 0x14($sp)\n/* 40 40 */ jr $ra\n/* 44 44 */ addiu $sp, $sp, 0x20\n";

    #[test]
    fn a_cursor_the_draft_lost_comes_back_with_its_argument() {
        let v = all(SRC, ASM);
        assert_eq!(v.len(), 1, "{v:?}");
        let t = &v[0];
        assert!(t.contains("void drop(void *);"), "{t}");
        assert!(t.contains("{\n    u8 *var_s3;\n    s32 var_s6;"), "{t}");
        assert!(t.contains("    var_s3 = (u8 *) var_s0 + 0x7C;\nloop_2:\n"), "{t}");
        assert!(t.contains("    drop(*(void **) var_s3);\n    var_s3 += 4;\n    if (var_s6 < 5)"), "{t}");
        assert!(t.contains("    keep(*var_s1);\n    var_s1 += 4;"), "{t}");
    }

    #[test]
    fn a_block_loop_takes_the_init_before_its_header() {
        let src = SRC.replace("loop_2:\n", "    do {\n").replace("    if (var_s6 < 5) {\n        goto loop_2;\n    }\n", "    } while (var_s6 < 5);\n");
        let v = all(&src, ASM);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("    var_s3 = (u8 *) var_s0 + 0x7C;\n    do {\n"), "{}", v[0]);
    }

    #[test]
    fn a_register_the_draft_has_or_the_target_writes_otherwise_is_left_alone() {
        // the draft already has the cursor
        assert!(all(&SRC.replace("    s32 var_s6;\n", "    s32 var_s6;\n    void **var_s3;\n"), ASM).is_empty());
        // a second write of the register
        assert!(all(SRC, &ASM.replace("/* 30 30 */", "/* 2e 2e */ addu $s3, $s3, $v0\n/* 30 30 */")).is_empty());
        // no step at the call
        assert!(all(SRC, &ASM.replace("/* 2c 2c */ addiu $s3, $s3, 0x4", "/* 2c 2c */ nop")).is_empty());
        // the call already passes something, or the source calls the callee another number of times
        assert!(all(&SRC.replace("drop();", "drop(var_s0);"), ASM).is_empty());
        assert!(all(&SRC.replace("    drop();\n", "    drop();\n    drop();\n"), ASM).is_empty());
        // no loop around the call
        assert!(all(&SRC.replace("loop_2:\n", "").replace("    if (var_s6 < 5) {\n        goto loop_2;\n    }\n", ""), ASM).is_empty());
        // a prototype that takes something else
        assert!(all(&SRC.replace("void drop(void);", "void drop(s32, s32);"), ASM).is_empty());
        // no listing
        assert!(all(SRC, "").is_empty());
    }
}
