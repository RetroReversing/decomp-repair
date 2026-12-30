//! Rust-only repair: an indirect call's arguments fitted to the argument registers the target sets before its `jalr`.
//!
//! m2c reads a call's arity from the registers that hold a value at the call, and for a call through a pointer it has
//! no prototype to correct that guess:
//!   - a register that merely still holds a local (`$a2` keeping the address the call jumps into) becomes a trailing
//!     argument, `((void (*)(u32, u32, u32))(monadr + 8))(0x4B4D4300, 0, monadr)`. The extra argument ties its pseudo
//!     to `$a2`, shifting register allocation and scheduling elsewhere in the function.
//!   - a trailing constant argument scheduled earlier before an `M2C_FIELD` vtable call or function-pointer call
//!     (`addiu $a1, $zero, 0x0` for `0.0f` in MIPS O32 after a pointer first argument, or `or $a1, $zero, $zero` /
//!     `addiu $a1, $zero, C` for an integer constant) is missed by m2c.
//!
//! The window before a `jalr` (back to the last call, branch or label, plus the delay slot) says which of `$a0..$a3`
//! the call sets: trailing arguments past the last contiguously set register are dropped, and missing trailing
//! constant-set registers are appended (with both `f32`/`0.0f` and `s32`/`0` when a non-first slot is zero), updating
//! the cast prototype, `M2C_FIELD` function-pointer type, or function-pointer local's declaration.
//! `call_arity_from_registers` does the same for named callees (`jal`), and never sees these calls.
//!
//! Cases:
//!   - a libultra boot routine (KMC GCC 2.7.2 -O2, 204 instructions) whose development-monitor jump
//!     `fnc(0x4B4D4300, 0)` m2c wrote with a third argument: 200 -> 0 once it was dropped.
//!   - `func_8028987C` in Aero Fighters Assault (IDO 7.1 -O2, 125 instructions): an `M2C_FIELD` vtable call at offset
//!     `0x1C` missed its `0.0f` second argument (`addiu $a1, $zero, 0x0` scheduled earlier), 102 -> 2 (0 with the
//!     swapped stack-element reads fixed).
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

/// Whether the text holds a call: a name or a `)` before `(`, casts and `M2C_FIELD` aside.
fn calls(argument: &str) -> bool {
    let t: Vec<char> = argument.trim().chars().collect();
    re(r"\b(?!(?:M2C_FIELD|sizeof)\b)[A-Za-z_]\w*\s*\(|\)\s*\(\s*\)").search(&t, 0).is_some()
        || re(r"^M2C_FIELD\s*\(.*\)\s*\(.*\)$").search(&t, 0).is_some()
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

/// The parameter list of a function-pointer type `T (*)(P, ..)`, `T (**)(P, ..)`, or `T (*name)(P, ..)` inside `(a .. b)`.
fn pointer_params(t: &[char], a: usize, b: usize) -> Option<(usize, usize)> {
    let mut i = a;
    while i < b {
        if t[i] == '(' {
            let close = match_close(t, i)?;
            let inner: String = text(t, i + 1, close).chars().filter(|c| !c.is_whitespace()).collect();
            if inner.starts_with('*') && inner.trim_start_matches('*').chars().all(ident_char) {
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
        if word == "M2C_FIELD" && next < part.end && clean[next] == '(' {
            let parts = split_top(clean, i + 1, close, ",");
            if parts.len() == 3 {
                if let Some(params) = pointer_params(clean, parts[1].0, parts[1].1) {
                    if let Some(args_close) = match_close(clean, next) {
                        sites.push((next, args_close, Some(params)));
                        i = next + 1;
                        continue;
                    }
                }
            }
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
        // Missing trailing constant arguments: target sets `$a{n}..$a{set}` to constants before `jalr`.
        if n < set && set <= 4 && regs[n..set].iter().all(|r| matches!(r, Some(Some(_)))) {
            let vals: Vec<i64> = regs[n..set].iter().map(|r| r.unwrap().unwrap()).collect();
            let has_zero = vals.iter().any(|&v| v == 0);
            let mut emit = |zero_as_float: bool| {
                let added_args: String = vals
                    .iter()
                    .map(|&v| if v == 0 && zero_as_float { "0.0f".to_string() } else { v.to_string() })
                    .collect::<Vec<_>>()
                    .join(", ");
                let added_tys: String = vals
                    .iter()
                    .map(|&v| if v == 0 && zero_as_float { "f32" } else { "s32" })
                    .collect::<Vec<_>>()
                    .join(", ");
                let arg_ins = if n == 0 { added_args } else { format!(", {added_args}") };
                let mut edits = vec![(*close, *close, cs(&arg_ins))];
                if let Some((pa, pb)) = params {
                    let pinner = trim_span(clean, pa + 1, *pb);
                    let ptext = text(clean, pinner.0, pinner.1);
                    if ptext == "void" && n == 0 {
                        edits.push((pinner.0, pinner.1, cs(&added_tys)));
                    } else if pinner.0 == pinner.1 && n == 0 {
                        edits.push((*pb, *pb, cs(&added_tys)));
                    } else {
                        let ps = split_top(clean, pa + 1, *pb, ",");
                        if ps.len() == n {
                            edits.push((*pb, *pb, cs(&format!(", {added_tys}"))));
                        }
                    }
                }
                edits.sort_by_key(|e| e.0);
                out.push((cs(FAMILY), edit(source, &edits)));
            };
            // In MIPS O32 ABI, a float argument after a non-float first argument goes in `$a1..$a3` (IDO 7.1 loads 0.0f via `addiu $aK, $zero, 0`).
            if n >= 1 && has_zero {
                emit(true);
            }
            emit(false);
            continue;
        }
        // dropping an argument that calls something would drop the call
        if n > set && args[set.min(n)..].iter().any(|&(a, b)| calls(&text(clean, a, b))) {
            continue;
        }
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

    #[test]
    fn m2c_field_vtable_call_appends_missing_zero_float_and_int_arg() {
        let asm = "glabel f\naddiu $a1, $zero, 0x0\nlw $v0, 0xB0($s3)\nlw $t9, 0x1C($v0)\nlh $t7, 0x18($v0)\njalr $t9\naddu $a0, $t7, $s3\njr $ra\nnop\n";
        let src = "void f(s8 *arg0) {\n    M2C_FIELD((M2C_FIELD(arg0, void **, 0xB0)), M2C_UNK (**)(void *), 0x1C)(M2C_FIELD((M2C_FIELD(arg0, void **, 0xB0)), s16 *, 0x18) + arg0);\n}\n";
        let v = all(src, asm);
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v[0].contains("M2C_UNK (**)(void *, f32), 0x1C)(M2C_FIELD((M2C_FIELD(arg0, void **, 0xB0)), s16 *, 0x18) + arg0, 0.0f);"), "{}", v[0]);
        assert!(v[1].contains("M2C_UNK (**)(void *, s32), 0x1C)(M2C_FIELD((M2C_FIELD(arg0, void **, 0xB0)), s16 *, 0x18) + arg0, 0);"), "{}", v[1]);
    }

    #[test]
    fn m2c_field_vtable_call_drops_extra_stale_arg() {
        let asm = "glabel f\nlw $v0, 0xB0($s3)\nlw $t9, 0x1C($v0)\nlh $t7, 0x18($v0)\njalr $t9\naddu $a0, $t7, $s3\njr $ra\nnop\n";
        let src = "void f(s8 *arg0, s32 arg1) {\n    M2C_FIELD((M2C_FIELD(arg0, void **, 0xB0)), M2C_UNK (**)(void *, s32), 0x1C)(M2C_FIELD((M2C_FIELD(arg0, void **, 0xB0)), s16 *, 0x18) + arg0, arg1);\n}\n";
        let v = all(src, asm);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("M2C_UNK (**)(void *), 0x1C)(M2C_FIELD((M2C_FIELD(arg0, void **, 0xB0)), s16 *, 0x18) + arg0);"), "{}", v[0]);
    }
}
