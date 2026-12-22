//! Rust-only repair: a call argument the target loads from a global into the next argument register, appended.
//!
//! ```text
//! void h(Link *);                        void h(Link *, Ent *);
//! h(D_8007B1A0->m104);              ->   h(D_8007B1A0->m104, D_8007B1A0);
//! ```
//!
//! m2c and agents read an unmatched callee's arity from its uses, so a pointer the callee also takes, already loaded
//! for the first argument, is easy to miss. The target shows it: `lw $a1, %lo(D_8007B1A0)($v1)` before the `jal`,
//! and `lw $a0, 0x104($a1)` built from it (a 551-instruction N64 state function, SN GCC 2.8.1: the callee keeps `$a1`
//! in `$s2` at entry and reads its `0x10C`; without the argument the allocator put the global in `$v1` and a mask in
//! `$a1`, three register rows, 1675 -> 0 with it). `call_arity_from_registers` appends only constants
//! (`addiu $aK, $zero, C`); this family appends a global the window loads with `lw`/`lh`/`lhu`/`lb`/`lbu`
//! `$aK, %lo(SYM)(...)` when `SYM` is named in the function (declared or used) and the call has exactly K arguments.
//!
//! An argument register built as an address (`addiu $aK, rX, %lo(H)`) counts when the statement just before the call
//! stores `&H` (`P = &H; h(s);`): the address was built for the call as well as the store. `P` is appended (the value
//! argument a logging call takes, read back), then `&H`, the prototype's new parameter a `void *` (an N64 handle
//! setter, ido-5.3 -O2: 725 -> 0).
//!
//! The window before a `jal` runs back to the previous call, branch or label, plus the delay slot. The callee's
//! prototype gets the parameter too: the global's declared type (`extern T SYM;`), or `s32` when it has none; an
//! unprototyped `f()` is left alone. The nth source call of a callee is paired with its nth `jal`.
use super::aero_text::{match_close, split_top, text, trim_span};
use super::call_arity_from_registers::instruction;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_arity_global_argument",
    families: &["call_arity_global_argument"],
    needs: &["source", "name", "asm"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_arity_global_argument";
const LOADS: [&str; 5] = ["lw", "lh", "lhu", "lb", "lbu"];

/// What the window set `$a0..$a3` to: `None` unset, `Some(None)` something, `Some(Some(sym))` a load of global `sym`.
type Regs = [Option<Option<String>>; 4];

fn reg_index(r: &str) -> Option<usize> {
    match r {
        "$a0" => Some(0),
        "$a1" => Some(1),
        "$a2" => Some(2),
        "$a3" => Some(3),
        _ => None,
    }
}

fn note(regs: &mut Regs, ins: &str) {
    let mut parts = ins.splitn(2, char::is_whitespace);
    let (op, rest) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let args: Vec<&str> = rest.split(',').map(str::trim).collect();
    let Some(k) = args.first().and_then(|r| reg_index(r)) else { return };
    let store = op.starts_with('s') && !op.starts_with("sl") && !op.starts_with("sr") && !op.starts_with("su");
    if store || op.starts_with('b') || op.starts_with("mt") || op.starts_with("mult") || op.starts_with("div") || op.starts_with("dmult")
        || op.starts_with("ddiv") || op.starts_with("t") || op == "cache" || op == "sync"
    {
        return; // the instruction reads the register (a store, branch, move to a coprocessor, multiply or trap)
    }
    let address = if op == "addiu" {
        args.get(2).and_then(|a| a.strip_prefix("%lo(")).and_then(|a| a.strip_suffix(')')).map(|s| format!("&{}", s.trim()))
    } else {
        None
    };
    let global = if LOADS.contains(&op) {
        args.get(1).and_then(|a| a.strip_prefix("%lo(")).and_then(|a| a.split(')').next()).map(|s| s.trim().to_string())
    } else {
        None
    };
    regs[k] = Some(global.or(address).filter(|s| !s.is_empty() && s != "&" && !s.contains('+')));
}

/// (callee, registers set) of each `jal`, in order.
fn calls(asm: &[char]) -> Vec<(String, Regs)> {
    let empty: Regs = [None, None, None, None];
    let (mut out, mut regs): (Vec<(String, Regs)>, Regs) = (vec![], empty.clone());
    let mut skip_slot = false;
    let mut pending: Option<String> = None;
    for line in asm.iter().collect::<String>().lines() {
        let Some(ins) = instruction(line) else { continue };
        if ins.ends_with(':') {
            regs = empty.clone();
            continue;
        }
        if let Some(callee) = pending.take() {
            note(&mut regs, &ins);
            out.push((callee, regs));
            regs = empty.clone();
            continue;
        }
        if skip_slot {
            skip_slot = false;
            regs = empty.clone();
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
        if callee == fname || !callee.chars().all(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let in_asm: Vec<&Regs> = asm_calls.iter().filter(|(c, _)| *c == callee).map(|(_, r)| r).collect();
        let pat = re(&format!(r"\b{callee}\s*\("));
        let sites: Vec<_> = finditer(&pat, clean, part.opening, part.end);
        if sites.is_empty() || sites.len() > in_asm.len() {
            continue;
        }
        let proto = finditer(&re(&format!(r"\b{callee}\s*\(([^()]*)\)\s*;")), clean, 0, part.opening).first().cloned();
        let tys = proto.as_ref().map(|p| split_top(clean, p[2].unwrap(), p[3].unwrap(), ","));
        let explicit = tys.as_ref().filter(|t| !(t.len() == 1 && matches!(text(clean, t[0].0, t[0].1).trim(), "" | "void")));
        for (m, regs) in sites.iter().zip(in_asm) {
            let open = m[1].unwrap() - 1;
            let Some(close) = match_close(clean, open) else { continue };
            let (ia, ib) = trim_span(clean, open + 1, close);
            let n = if ia == ib { 0 } else { split_top(clean, open + 1, close, ",").len() };
            if n == 0 || n >= 4 || regs[..n].iter().any(|r| r.is_none()) {
                continue;
            }
            let Some(Some(sym)) = &regs[n] else { continue };
            if let Some(held) = sym.strip_prefix('&') {
                // `P = &held;` immediately before this call, which starts its own statement
                let stored = re(&format!(
                    r"([A-Za-z_]\w*(?:(?:\.|->)\w+|\[\w]+\])*)\s*=\s*(?:\([^()=;]*\)\s*)?&\s*{held}\s*;\s*(?:[A-Za-z_][\w.>\[\]-]*\s*=\s*)?$"
                ));
                let before = &clean[part.opening..m[0].unwrap()];
                let Some(store) = stored.search(before, 0) else { continue };
                let place = text(before, store[2].unwrap(), store[3].unwrap());
                let proto_edit = match (&tys, explicit) {
                    (Some(t), Some(_)) => {
                        let at = t.last().map(|l| trim_span(clean, l.0, l.1).1).unwrap();
                        Some((at, at, cs(", void *")))
                    }
                    _ => None,
                };
                if explicit.map_or(false, |t| t.len() != n) {
                    continue;
                }
                for argument in [place, format!("&{held}")] {
                    let mut edits: Vec<_> = proto_edit.iter().cloned().collect();
                    edits.push((close, close, cs(&format!(", {argument}"))));
                    out.push((cs(FAMILY), edit(source, &edits)));
                }
                continue;
            }
            if finditer(&re(&format!(r"\b{sym}\b")), clean, part.opening, part.end).is_empty() {
                continue;
            }
            if explicit.map_or(false, |t| t.len() != n) {
                continue; // a prototype that disagrees with the call: `call_arity_from_registers` and others first
            }
            let ty = finditer(&re(&format!(r"\bextern\s+([^;()\[\]=]*?)\b{sym}\s*;")), clean, 0, part.opening)
                .first()
                .map(|d| text(clean, d[2].unwrap(), d[3].unwrap()).trim().to_string())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "s32".to_string());
            let mut edits = vec![(close, close, cs(&format!(", {sym}")))];
            if let (Some(t), Some(_)) = (&tys, explicit) {
                let at = t.last().map(|l| trim_span(clean, l.0, l.1).1).unwrap();
                edits.push((at, at, cs(&format!(", {ty}"))));
            }
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_arity_global_argument.variants" => {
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

    const SRC: &str = "typedef struct { char pad[0x104]; void *m104; } Ent;\nextern Ent *D_8007B1A0;\nvoid h(void *);\nvoid f(void) {\n    h(D_8007B1A0->m104);\n}\n";
    const ASM: &str = "glabel f\n.L1:\n/* 0 0 */ lui $v1, %hi(D_8007B1A0)\n/* 4 4 */ lw $a1, %lo(D_8007B1A0)($v1)\n/* 8 8 */ lw $a0, 0x104($a1)\n/* c c */ jal h\n/* 10 10 */ nop\n";

    #[test]
    fn global_loaded_into_the_next_register_is_appended_with_its_type() {
        let v = all(SRC, ASM);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("void h(void *, Ent *);") && v[0].contains("h(D_8007B1A0->m104, D_8007B1A0);"), "{}", v[0]);
    }

    #[test]
    fn a_register_set_otherwise_or_a_global_the_function_never_names_gives_nothing() {
        assert!(all(SRC, &ASM.replace("lw $a1, %lo(D_8007B1A0)($v1)", "addiu $a1, $v1, 4")).is_empty());
        let other = ASM.replace("lw $a1, %lo(D_8007B1A0)($v1)\n", "lw $a1, %lo(D_8007B1A0)($v1)\n/* 6 6 */ lw $a1, %lo(D_80001234)($v1)\n");
        assert!(all(SRC, &other).is_empty());
    }

    #[test]
    fn an_address_stored_just_before_the_call_is_appended_read_back_first() {
        let src = "extern s32 G;\nextern s32 *P[];\ns32 h(s32 *);\nvoid f(void) {\n    P[0] = (void *) &G;\n    h(&S);\n}\n";
        let asm = "glabel f\n/* 0 0 */ lui $a2, %hi(G)\n/* 4 4 */ addiu $a1, $a2, %lo(G)\n/* 8 8 */ lui $a0, %hi(S)\n/* c c */ sw $a1, 0x0($v0)\n/* 10 10 */ jal h\n/* 14 14 */ addiu $a0, $a0, %lo(S)\n";
        let v = all(src, asm);
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v[0].contains("s32 h(s32 *, void *);") && v[0].contains("h(&S, P[0]);"), "{}", v[0]);
        assert!(v[1].contains("h(&S, &G);"), "{}", v[1]);
        assert!(all(&src.replace("    h(&S);", "    g();\n    h(&S);"), asm).is_empty());
    }

    #[test]
    fn untyped_global_takes_s32_and_a_branch_window_resets() {
        let src = "extern s32 D_1;\nvoid h(s32);\nvoid f(s32 x) {\n    h(x + D_1);\n}\n";
        let asm = "glabel f\n/* 0 0 */ lui $v0, %hi(D_1)\n/* 4 4 */ lw $a1, %lo(D_1)($v0)\n/* 8 8 */ jal h\n/* c c */ addu $a0, $a0, $a1\n";
        let v = all(src, asm);
        assert!(v.iter().any(|t| t.contains("void h(s32, s32);") && t.contains("h(x + D_1, D_1);")), "{v:?}");
        let branchy = asm.replace("/* 8 8 */", "/* 6 6 */ beqz $a0, .L2\n/* 7 7 */ nop\n/* 8 8 */");
        assert!(all(src, &branchy).is_empty());
    }
}
