//! Rust-only repair: call arguments fitted to the argument registers the target sets before each `jal`.
//!
//! m2c guesses a call's arity from the registers that hold a value at the call, so it invents a leading argument from a
//! stale compare constant (`f(0x42F00000, a, 0x37, x)` where the target sets only `$a0..$a2`) and misses a trailing
//! constant argument the callee gets from `addiu $a1, $zero, 1` (`f(arg0)` where the target calls `f(arg0, 1)`). The
//! window before a `jal` (back to the last call, branch or label, plus the delay slot) says which of `$a0..$a3` are set
//! there; a register that is not set may still be a pass-through argument, so the children only drop or add at the ends:
//!   - more arguments than set registers: the first argument dropped, or the last one;
//!   - fewer arguments than constant-set registers: the constants appended (`addiu $aK, $zero, C` / `or $aK, $zero, $zero`).
//! The callee's prototype in the source is changed with the call (a parameter removed, or an `s32` appended), when it is
//! declared with explicit parameters. Cases: two N64 functions (IDO 7.1 -O2): a four-argument call to a three-argument
//! callee scored 195 and matched once the invented first argument was dropped; a missing constant `1` was worth 100
//! points (145 -> 45).
//!
//! The nth source call of a callee is paired with the nth `jal` of that callee in the assembly (a source with fewer calls,
//! one call in a ternary against two `jal`s, pairs the first ones); a callee called more often in the source is left alone.
use super::aero_text::{match_close, split_top, text, trim_span};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_arity_from_registers",
    families: &["call_arity_from_registers"],
    needs: &["source", "name", "asm"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_arity_from_registers";
const WRITERS: [&str; 30] = [
    "addiu", "addi", "ori", "andi", "xori", "or", "and", "xor", "nor", "addu", "subu", "add", "sub", "lui", "lw", "lb", "lbu", "lh",
    "lhu", "sll", "srl", "sra", "mfc1", "move", "li", "la", "slt", "sltu", "mflo", "mfhi",
];

/// What a call's window set in `$a0..$a3`: `None` unset, `Some(None)` set to something, `Some(Some(c))` to constant `c`.
pub(super) type Regs = [Option<Option<i64>>; 4];

fn reg_index(r: &str) -> Option<usize> {
    match r {
        "$a0" => Some(0),
        "$a1" => Some(1),
        "$a2" => Some(2),
        "$a3" => Some(3),
        _ => None,
    }
}

fn number(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = s.strip_prefix('-').map_or((false, s), |r| (true, r));
    let v = if let Some(h) = s.strip_prefix("0x") { i64::from_str_radix(h, 16).ok()? } else { s.parse().ok()? };
    Some(if neg { -v } else { v })
}

/// The instruction text of an asm line, without its `/* ... */` address comment; `None` for blank or directive lines.
pub(super) fn instruction(line: &str) -> Option<String> {
    let l = match line.find("*/") {
        Some(p) if line.trim_start().starts_with("/*") => &line[p + 2..],
        _ => line,
    };
    let l = l.trim();
    (!l.is_empty() && !l.starts_with('.') || l.starts_with(".L") && l.ends_with(':')).then(|| l.to_string())
}

pub(super) fn note(regs: &mut Regs, ins: &str) {
    let mut parts = ins.splitn(2, char::is_whitespace);
    let (op, rest) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if !WRITERS.contains(&op) {
        return;
    }
    let args: Vec<&str> = rest.split(',').map(str::trim).collect();
    let Some(k) = args.first().and_then(|r| reg_index(r)) else { return };
    let constant = match (op, args.as_slice()) {
        ("addiu" | "addi" | "ori", [_, "$zero", imm]) => number(imm),
        ("or" | "addu", [_, "$zero", "$zero"]) => Some(0),
        ("li", [_, imm]) => number(imm),
        _ => None,
    };
    regs[k] = Some(constant);
}

/// (callee, registers set) of each `jal`, in order.
pub(super) fn calls(asm: &[char]) -> Vec<(String, Regs)> {
    let (mut out, mut regs): (Vec<(String, Regs)>, Regs) = (vec![], [None; 4]);
    let mut skip_slot = false;
    let mut pending: Option<String> = None;
    for line in asm.iter().collect::<String>().lines() {
        let Some(ins) = instruction(line) else { continue };
        if ins.ends_with(':') {
            regs = [None; 4];
            continue;
        }
        if let Some(callee) = pending.take() {
            note(&mut regs, &ins);
            out.push((callee, regs));
            regs = [None; 4];
            continue;
        }
        if skip_slot {
            skip_slot = false;
            regs = [None; 4];
            continue;
        }
        let op = ins.split_whitespace().next().unwrap_or("");
        if op == "jal" {
            pending = ins.split_whitespace().nth(1).map(str::to_string);
        } else if op == "jalr" || op == "jr" || op == "j" || op.starts_with('b') && !op.starts_with("break") {
            skip_slot = true;
        } else {
            note(&mut regs, &ins);
        }
    }
    out
}

/// For each `jal` of `callee`, what was done to `$a0..$a3` since the call before it, in the listing's order: a value set
/// before a branch or a label is still the call's argument. `None` unwritten; `Some(true)` written and then read by another
/// instruction (it may have been a temporary); `Some(false)` written for nothing but the call.
pub(super) fn written_before(asm: &[char], callee: &str) -> Vec<[Option<bool>; 4]> {
    let (mut out, mut regs): (Vec<[Option<bool>; 4]>, [Option<bool>; 4]) = (vec![], [None; 4]);
    let mut pending: Option<bool> = None;
    for line in asm.iter().collect::<String>().lines() {
        let Some(ins) = instruction(line) else { continue };
        if ins.ends_with(':') {
            continue;
        }
        let mut parts = ins.splitn(2, char::is_whitespace);
        let (op, rest) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let writes = WRITERS.contains(&op);
        for (k, state) in regs.iter_mut().enumerate() {
            let name = format!("$a{k}");
            let read = rest.split(',').skip(usize::from(writes)).any(|a| a.contains(&name));
            if read && state.is_some() {
                *state = Some(true);
            }
        }
        let mut now = [None; 4];
        note(&mut now, &ins);
        for (state, new) in regs.iter_mut().zip(now) {
            if new.is_some() {
                *state = Some(false);
            }
        }
        if let Some(wanted) = pending.take() {
            if wanted {
                out.push(regs);
            }
            regs = [None; 4];
        } else if op == "jal" {
            pending = Some(rest.trim() == callee);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let fname = text(name, 0, name.len());
    let asm_calls = calls(asm);
    let mut out = vec![];
    let mut callees: Vec<String> = vec![];
    for (c, _) in &asm_calls {
        if !callees.contains(c) {
            callees.push(c.clone());
        }
    }
    for callee in callees {
        if callee == fname {
            continue;
        }
        let in_asm: Vec<&Regs> = asm_calls.iter().filter(|(c, _)| *c == callee).map(|(_, r)| r).collect();
        let pat = re(&format!(r"\b{callee}\s*\("));
        let sites: Vec<_> = finditer(&pat, clean, part.opening, part.end);
        if sites.is_empty() || sites.len() > in_asm.len() {
            continue;
        }
        // the prototype before the function, when it names its parameters
        let proto = finditer(&re(&format!(r"\b{callee}\s*\(([^()]*)\)\s*;")), clean, 0, part.opening).first().cloned();
        let tys = proto.as_ref().map(|p| split_top(clean, p[2].unwrap(), p[3].unwrap(), ","));
        let explicit = tys.as_ref().filter(|t| !(t.len() == 1 && matches!(text(clean, t[0].0, t[0].1).trim(), "" | "void")));
        let written = written_before(asm, &callee);
        let params: Vec<String> = re(&format!(r"\b{fname}\s*\(([^()]*)\)\s*$"))
            .search(&clean[..part.opening], 0)
            .map(|p| text(clean, p[2].unwrap(), p[3].unwrap()).split(',').filter_map(|d| d.split([' ', '*']).last().map(str::to_string)).collect())
            .unwrap_or_default();
        for (at, (m, regs)) in sites.iter().zip(in_asm).enumerate() {
            let open = m[1].unwrap() - 1;
            let Some(close) = match_close(clean, open) else { continue };
            let empty = trim_span(clean, open + 1, close).0 == trim_span(clean, open + 1, close).1;
            let args = if empty { vec![] } else { split_top(clean, open + 1, close, ",") };
            let n = args.len();
            let set = regs.iter().take_while(|r| r.is_some()).count();
            let proto_n = explicit.map(|t| t.len());
            let proto_ok = proto_n.map_or(true, |p| p == n);
            // either drop leaves `$a(n-1)` unused: nothing may have put a value there, the caller's parameter included
            let last_free = n >= 1 && n <= 4 && written.get(at).is_some_and(|w| w[n - 1].is_none());
            if n > set && set >= 1 && last_free && proto_ok {
                let arg = |k: usize| text(clean, args[k].0, args[k].1).trim().to_string();
                let passed = params.get(n - 1).is_some_and(|p| !p.is_empty() && arg(n - 1) == *p);
                // a constant the register holds shows the arguments are where the target puts them
                let aligned = (0..n).any(|k| matches!(regs[k], Some(Some(c)) if number(&arg(k)) == Some(c)));
                for drop in [0, n - 1] {
                    if drop == 0 && aligned || drop == n - 1 && passed {
                        continue;
                    }
                    let mut edits = vec![];
                    let (a, b) = args[drop];
                    let (ta, tb) = trim_span(clean, a, b);
                    // the argument and its separator
                    if drop == 0 {
                        edits.push((ta, trim_span(clean, args[1].0, args[1].1).0, vec![]));
                    } else {
                        edits.push((args[drop - 1].1, tb, vec![]));
                    }
                    if let (Some(t), Some(_)) = (&tys, explicit) {
                        let (pa, pb) = t[drop.min(t.len() - 1)];
                        let (pta, ptb) = trim_span(clean, pa, pb);
                        if drop == 0 {
                            edits.push((pta, trim_span(clean, t[1].0, t[1].1).0, vec![]));
                        } else {
                            edits.push((t[drop - 1].1, ptb, vec![]));
                        }
                    }
                    out.push((cs(FAMILY), edit(source, &edits)));
                }
            }
            // constants set past the arguments
            if n < 4 && proto_ok {
                let mut extra = vec![];
                for k in n..4 {
                    match regs[k] {
                        Some(Some(c)) => extra.push(c),
                        _ => break,
                    }
                }
                if !extra.is_empty() && n >= 1 {
                    let list: Vec<String> = extra.iter().map(|c| c.to_string()).collect();
                    let mut edits = vec![(close, close, cs(&format!(", {}", list.join(", "))))];
                    if let (Some(t), Some(p)) = (&tys, &proto) {
                        if explicit.is_none() {
                            // `f()` or `f(void)`: no parameter is declared yet, so it takes all of them
                            edits.push((p[2].unwrap(), p[3].unwrap(), cs(&vec!["s32"; extra.len() + n].join(", "))));
                        } else {
                            let at = t.last().map_or(p[3].unwrap(), |l| trim_span(clean, l.0, l.1).1);
                            edits.push((at, at, cs(&", s32".repeat(extra.len()))));
                        }
                    }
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
        "call_arity_from_registers.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]), &text_of(a.get(2).copied().unwrap_or("")));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|v| v.1.iter().collect()).collect()
    }

    #[test]
    fn invented_leading_argument_is_dropped_and_the_prototype_follows() {
        let src = "s32 g(s32, s32, s32, f32);\nvoid f(void *arg0, f32 x) {\n    g(0x42F00000, arg0, 0x37, x);\n}\n";
        let asm = "glabel f\n/* 0 0 */ addiu $a1, $zero, 0x37\n/* 4 4 */ lw $a0, 4($s0)\n/* 8 8 */ jal g\n/* c c */ mfc1 $a2, $f12\n";
        let v = all(src, asm);
        assert!(v.iter().any(|t| t.contains("s32 g(s32, s32, f32);") && t.contains("g(arg0, 0x37, x);")), "{v:?}");
    }

    #[test]
    fn constant_set_past_the_arguments_is_appended() {
        let src = "s32 g(s32, s32);\nvoid f(s32 arg0) {\n    g(arg0);\n}\n";
        let asm = "glabel f\n/* 0 0 */ beqz $t6, .L1\n/* 4 4 */ or $a3, $a0, $zero\n/* 8 8 */ addiu $a1, $zero, 0x1\n/* c c */ jal g\n/* 10 10 */ sw $a3, 0x28($sp)\n";
        // the prototype already takes two: n (1) != proto (2), so only the plain-call form is changed
        let v = all("void f(s32 arg0) {\n    g(arg0);\n}\n", asm);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("g(arg0, 1);"), "{v:?}");
        let _ = src;
    }

    #[test]
    fn unprototyped_callee_gets_every_parameter_when_a_constant_is_appended() {
        let src = "f32 g();\nf32 f(s32 arg0) {\n    return g(arg0);\n}\n";
        let asm = "glabel f\n/* 0 0 */ addiu $a1, $zero, 0x1\n/* 4 4 */ jal g\n/* 8 8 */ lw $a0, 0($s0)\n";
        let v = variants(&cs(src), &cs("f"), &cs(asm));
        let v: Vec<String> = v.iter().map(|x| x.1.iter().collect()).collect();
        assert!(v.iter().any(|t| t.contains("f32 g(s32, s32);") && t.contains("g(arg0, 1)")), "{v:?}");
    }

    #[test]
    fn an_argument_whose_register_holds_a_value_or_a_parameter_stays() {
        let asm = |first: &str| format!("glabel f\n/* 0 0 */ {first}\n/* 4 4 */ beqz $t0, .L1\n/* 8 8 */ nop\n/* c c */ addiu $a1, $zero, 0x5\n/* 10 10 */ jal g\n/* 14 14 */ addiu $a0, $zero, 0x1\n");
        let src = "void f(s32 x) {\n    g(1, 5, x);\n}\n";
        assert!(all(src, &asm("or $a2, $a0, $zero")).is_empty());
        let three = "void f(s32 x) {\n    g(7, 5, 2);\n}\n";
        assert!(!all(three, &asm("nop")).is_empty());
        assert!(all("void f(s32 p, s32 q, s32 x) {\n    g(1, 5, x);\n}\n", &asm("nop")).is_empty());
    }
}
