//! Rust-only repair: an indirect call's arguments fitted to the argument registers the target sets before its `jalr`.
//!
//! m2c reads a call's arity from the registers that hold a value at the call, and for a call through a pointer it has
//! no prototype to correct that guess: a register that merely still holds a local (`$a2` keeping the address the call
//! jumps into) becomes a trailing argument, `((void (*)(u32, u32, u32))(monadr + 8))(0x4B4D4300, 0, monadr)`. The extra
//! argument is not harmless: its pseudo is tied to `$a2` for the whole call setup, so the register allocator moves
//! other values out of `$a2` and the scheduler's order elsewhere in the function changes with it. The window before a
//! `jalr` (back to the last call, branch or label, plus the delay slot) says which of `$a0..$a3` the call sets; the
//! trailing arguments past the last contiguously set register are dropped, with the matching parameters of a cast
//! prototype or of the function-pointer local's declaration. `call_arity_from_registers` does the same for named
//! callees (`jal`), and never sees these calls.
//!
//! Case: a libultra boot routine (KMC GCC 2.7.2 -O2, 204 instructions) whose development-monitor jump
//! `fnc(0x4B4D4300, 0)` m2c wrote with a third argument: 200 -> 0 once it was dropped (the 64-bit clock-rate division
//! three blocks earlier had taken `$t0` instead of `$a2` for its carries).
//!
//! The nth indirect call of the source is paired with the nth `jalr` of the assembly; a function whose counts differ is
//! left alone.
use super::aero_text::{match_close, split_top, text, trim_span};
use super::call_arity_from_registers::{instruction, note, Regs};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "indirect_call_arity",
    families: &["indirect_call_arity"],
    needs: &["source", "name", "asm"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "indirect_call_arity";
const KEYWORDS: [&str; 7] = ["if", "while", "for", "switch", "return", "sizeof", "case"];
const TYPE_WORDS: [&str; 24] = [
    "void", "int", "char", "short", "long", "float", "double", "unsigned", "signed", "struct", "union", "enum", "const",
    "volatile", "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64",
];

/// The argument registers each `jalr` sets in its window, in order, and whether the delay slot of the branch that
/// opened the window wrote a whole value into an argument register (a value set up there is not a stale register).
fn indirect_calls(asm: &[char]) -> Vec<(Regs, bool)> {
    let (mut out, mut regs): (Vec<(Regs, bool)>, Regs) = (vec![], [None; 4]);
    let (mut skip_slot, mut pending, mut slot_set) = (false, false, false);
    for line in asm.iter().collect::<String>().lines() {
        let Some(ins) = instruction(line) else { continue };
        if ins.ends_with(':') {
            regs = [None; 4];
            slot_set = false;
            continue;
        }
        if pending {
            pending = false;
            note(&mut regs, &ins);
            out.push((regs, slot_set));
            regs = [None; 4];
            slot_set = false;
            continue;
        }
        if skip_slot {
            skip_slot = false;
            let mut slot: Regs = [None; 4];
            note(&mut slot, &ins);
            // `lui $a0, %hi(sym)` is half an address the scheduler hoisted from the code after the call
            slot_set = slot.iter().any(|r| r.is_some()) && !ins.starts_with("lui");
            regs = [None; 4];
            continue;
        }
        let op = ins.split_whitespace().next().unwrap_or("");
        if op == "jalr" {
            pending = true;
        } else if op == "jal" || op == "jr" || op == "j" || op.starts_with('b') && !op.starts_with("break") {
            skip_slot = true;
        } else {
            note(&mut regs, &ins);
        }
    }
    out
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip_space(t: &[char], mut i: usize, end: usize) -> usize {
    while i < end && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The word that ends just before `i` (spaces skipped), and the character before it when there is no word.
fn word_before(t: &[char], start: usize, i: usize) -> (String, Option<char>) {
    let mut j = i;
    while j > start && t[j - 1].is_whitespace() {
        j -= 1;
    }
    let end = j;
    while j > start && ident_char(t[j - 1]) {
        j -= 1;
    }
    if j < end {
        (text(t, j, end), None)
    } else {
        (String::new(), (end > start).then(|| t[end - 1]))
    }
}

/// Whether the group `(a .. b)` holds a type (a cast, not a callee): its first word is a type word, or it ends in `*`.
fn is_type(t: &[char], a: usize, b: usize) -> bool {
    let inner = text(t, a + 1, b);
    let first: String = inner.trim_start().chars().take_while(|c| ident_char(*c)).collect();
    TYPE_WORDS.contains(&first.as_str()) || inner.trim_end().ends_with('*')
}

/// The parameter list of a function-pointer type `T (*)(P, ..)` or `T (*name)(P, ..)` inside `(a .. b)`.
fn pointer_params(t: &[char], a: usize, b: usize) -> Option<(usize, usize)> {
    let mut i = a;
    while i < b {
        if t[i] == '(' {
            let close = match_close(t, i)?;
            let inner: String = text(t, i + 1, close).chars().filter(|c| !c.is_whitespace()).collect();
            if inner.starts_with('*') && inner[1..].chars().all(ident_char) {
                let p = skip_space(t, close + 1, b);
                if p < b && t[p] == '(' {
                    return Some((p, match_close(t, p)?));
                }
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let in_asm = indirect_calls(asm);
    if in_asm.is_empty() {
        return vec![];
    }
    // function-pointer locals: `T (*fnc)(..)` declared in the body
    let mut pointers: Vec<(String, Option<(usize, usize)>)> = vec![];
    for m in finditer(&re(r"\(\s*\*\s*([A-Za-z_]\w*)\s*\)\s*\("), clean, part.opening, part.end) {
        let paren = m[1].unwrap() - 1;
        let params = match_close(clean, paren).map(|c| (paren, c));
        pointers.push((text(clean, m[2].unwrap(), m[3].unwrap()), params));
    }
    // (argument list open, close, the parameter list to trim with it)
    let mut sites: Vec<(usize, usize, Option<(usize, usize)>)> = vec![];
    let mut i = part.opening + 1;
    while i < part.end {
        if clean[i] != '(' {
            i += 1;
            continue;
        }
        let Some(close) = match_close(clean, i) else { break };
        let (word, ch) = word_before(clean, part.opening, i);
        let next = skip_space(clean, close + 1, part.end);
        if let Some((_, params)) = pointers.iter().find(|(n, _)| *n == word) {
            // `fnc(..)`; the declaration `(*fnc)(..)` has `)` before its list
            sites.push((i, close, *params));
            i += 1;
            continue;
        }
        let callee_group = word.is_empty() && !matches!(ch, Some(')') | Some(']')) && !KEYWORDS.contains(&word.as_str());
        if callee_group && next < part.end && clean[next] == '(' && !is_type(clean, i, close) {
            if let Some(args_close) = match_close(clean, next) {
                sites.push((next, args_close, pointer_params(clean, i, close)));
                i = next + 1;
                continue;
            }
        }
        i += 1;
    }
    if sites.len() != in_asm.len() {
        return vec![];
    }
    let mut out = vec![];
    for ((open, close, params), (regs, slot_set)) in sites.iter().zip(&in_asm) {
        let empty = trim_span(clean, open + 1, *close).0 == trim_span(clean, open + 1, *close).1;
        let args = if empty { vec![] } else { split_top(clean, open + 1, *close, ",") };
        let n = args.len();
        let set = regs.iter().take_while(|r| r.is_some()).count();
        // No argument register set at all: the call takes none (`fn()`, the pointer's parameters `(void)`), unless the
        // branch before the window set one up in its delay slot.
        if !(n > set && n <= 4) || set == 0 && *slot_set {
            continue;
        }
        let mut edits = if set == 0 {
            vec![(args[0].0, trim_span(clean, args[n - 1].0, args[n - 1].1).1, vec![])]
        } else {
            vec![(args[set - 1].1, trim_span(clean, args[n - 1].0, args[n - 1].1).1, vec![])]
        };
        if let Some((pa, pb)) = params {
            let ps = split_top(clean, pa + 1, *pb, ",");
            if ps.len() == n && set == 0 {
                edits.push((ps[0].0, trim_span(clean, ps[n - 1].0, ps[n - 1].1).1, cs("void")));
            } else if ps.len() == n {
                edits.push((ps[set - 1].1, trim_span(clean, ps[n - 1].0, ps[n - 1].1).1, vec![]));
            }
        }
        edits.sort_by_key(|e| e.0);
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indirect_call_arity.variants" => {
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

    const ASM: &str = "glabel f\n/* 0 0 */ lw $a2, 4($s1)\n/* 4 4 */ beq $a2, $s1, .L1\n/* 8 8 */ nop\n.L1:\n/* c c */ lui $a0, (0x4B4D4300 >> 16)\n/* 10 10 */ ori $a0, $a0, (0x4B4D4300 & 0xFFFF)\n/* 14 14 */ addiu $v0, $a2, 0x8\n/* 18 18 */ jalr $v0\n/* 1c 1c */ addu $a1, $zero, $zero\n";

    fn all(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|v| v.1.iter().collect()).collect()
    }

    #[test]
    fn stale_register_argument_of_a_cast_call_is_dropped_with_its_parameter() {
        let src = "void f(void) {\n    u32 monadr = *(u32 *)0xBFF00004;\n    ((void (*)(u32, u32, u32))(monadr + 8))(0x4B4D4300, 0, monadr);\n}\n";
        let v = all(src, ASM);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("((void (*)(u32, u32))(monadr + 8))(0x4B4D4300, 0);"), "{v:?}");
    }

    #[test]
    fn m2c_style_call_through_an_expression_is_trimmed() {
        let src = "void f(void) {\n    (D_BFF00004 + 8)(0x4B4D4300, 0, D_BFF00004);\n}\n";
        let v = all(src, ASM);
        assert_eq!(v, vec!["void f(void) {\n    (D_BFF00004 + 8)(0x4B4D4300, 0);\n}\n".to_string()]);
    }

    #[test]
    fn function_pointer_local_call_and_its_declaration_are_trimmed() {
        let src = "void f(void) {\n    void (*fnc)(u32, u32, u32);\n    fnc = (void *)8;\n    fnc(0x4B4D4300, 0, 3);\n}\n";
        let v = all(src, ASM);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("void (*fnc)(u32, u32);") && v[0].contains("fnc(0x4B4D4300, 0);"), "{v:?}");
    }

    #[test]
    fn casts_named_calls_and_fitting_calls_are_left_alone() {
        // the cast `(s32)(x)` is not a call; `g(..)` is a named call; the indirect call already fits
        let src = "void f(void) {\n    s32 x = (s32)(y);\n    g(1, 2, 3);\n    ((void (*)(u32, u32))(x + 8))(1, 0);\n}\n";
        assert!(all(src, ASM).is_empty());
        // counts that differ: nothing is paired
        assert!(all("void f(void) {\n    g(1, 2, 3);\n}\n", ASM).is_empty());
    }

    #[test]
    fn a_call_that_sets_no_argument_register_takes_none() {
        // SN GCC 2.8.1: `fn(D_8008C8C4)` m2c guessed from the `lui $a0` the scheduler put in the guard's delay slot
        let asm = "glabel f\nlw $v0, 0x38($s0)\nbeqz $v0, .L68\nlui $a0, %hi(D_8008C8C4)\njalr $v0\nnop\nbeqz $v0, .L94\nlui $a0, %hi(D_8008C8C4)\n.L68:\naddiu $a0, $a0, %lo(D_8008C8C4)\n.L94:\njr $ra\nnop\n";
        let src = "s32 f(void *arg0) {\n    s32 (*fn)(s32 *);\n    fn = *(void **)arg0;\n    if ((fn == NULL) || (fn(D_8008C8C4) != 0)) {\n        g(D_8008C8C4);\n    }\n    return 0;\n}\n";
        let v = all(src, asm);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("s32 (*fn)(void);") && v[0].contains("(fn() != 0)"), "{v:?}");
        // an argument set up in the delay slot of the branch before the call is a real argument
        assert!(all(src, &asm.replacen("lui $a0, %hi(D_8008C8C4)", "move $a0, $s0", 1)).is_empty());
    }
}
