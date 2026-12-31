//! Rust-only repair: call arguments the target passes in registers it never sets for the call.
//!
//! m2c reads a call's arity from the argument registers set just before the `jal`, so a callee that also reads a value
//! still sitting in `$a1`/`$a2` from earlier work gets too few arguments (`f(arg0)` where the target calls
//! `f(arg0, n, out)`). Two kinds of evidence in the caller's own assembly name such an argument:
//!   - the register is never written before the call (and no earlier call clobbered it): it still holds the caller's
//!     own parameter of that position, which the source never reassigns;
//!   - the register is what a store just before the call (or in its delay slot) writes, and the source statement right
//!     before the call is `X = v;`: the register holds `v` (`*count = n; f(o);` with `sw $a1, 0($t3)` in the slot).
//! A third kind crosses one branch: the block holding the call is reached only by a conditional branch, and the register
//! was loaded from a field before that branch (`lw $a2, 0xA0($s0); slt; bnez $at, ELSE` and `jal` in `ELSE`): the
//! argument is the field the source already reads at that offset (`p->mA0`), the one its condition compared. Case: an
//! IDO 5.3 results screen whose `formatText(&buf, &fmt)` in the `else` arm lacked the compared field (535 -> 205).
//!
//! A short branch diamond can also hide leading arguments: the two arms call the same callee
//! and write only the same suffix of argument registers. The complete call in C identifies the
//! suffix arity and confirms that both calls forward the same incoming parameters.
//!
//! Trailing arguments are appended in register order while one of these names the next register. Without them the
//! allocator gives the stored value a temporary and the parameter of that position its incoming register, so every row
//! around them changes registers; with them the value is born in the argument register.
//!
//! Children: the call with its arguments; the same with each copy of an appended parameter (`late = arg2;`, assigned
//! once) read as the parameter itself, since that copy is what took the register's place; and that child with the search's
//! fences opened (`scaffold_strip::plain`), the three only paying off together on the case below.
//! Case: an SN64 GCC 2.8.1 (-O2 -G0 -mips3) list builder, 100 (20 register rows) -> 0: `func(arg0)` was
//! `func(arg0, n, out)`, the callee reading `$a1` as the count and `$a2` as the list.
use super::aero_text::{match_close, split_top, text, trim_span};
use super::call_arity_from_registers::instruction;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re};
use super::untouched_argument_parameter::{param_name, params};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "live_register_call_arguments",
    families: &["live_register_call_arguments"],
    needs: &["source", "name", "asm"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "live_register_call_arguments";
const ARGS: [&str; 4] = ["$a0", "$a1", "$a2", "$a3"];
const NO_DEST: [&str; 22] = [
    "sb", "sh", "sw", "sd", "swl", "swr", "swc1", "sdc1", "mtc1", "dmtc1", "ctc1", "mult", "multu", "div", "divu", "dmult",
    "dmultu", "ddiv", "ddivu", "nop", "break", "syscall",
];
const STORES: [&str; 6] = ["sb", "sh", "sw", "sd", "swl", "swr"];

type Text = Vec<char>;

/// One instruction: (opcode, operands), or a label as ("label", "").
fn rows(asm: &[char]) -> Vec<(String, Vec<String>)> {
    let mut out = vec![];
    for line in asm.iter().collect::<String>().lines() {
        let Some(ins) = instruction(line) else { continue };
        if ins.ends_with(':') {
            out.push(("label".to_string(), vec![ins.trim_end_matches(':').to_string()]));
            continue;
        }
        let mut parts = ins.splitn(2, char::is_whitespace);
        let op = parts.next().unwrap_or("").to_string();
        if op == "glabel" {
            continue;
        }
        let operands = parts.next().unwrap_or("").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        out.push((op, operands));
    }
    out
}

fn is_control(op: &str) -> bool {
    op.starts_with('b') && op != "break" || op.starts_with('j')
}

/// Whether the instruction writes register `r` (a call clobbers every argument register).
fn writes(op: &str, operands: &[String], r: &str) -> bool {
    if op == "jal" || op == "jalr" {
        return true;
    }
    if op == "label" || is_control(op) || NO_DEST.contains(&op) {
        return false;
    }
    operands.first().map_or(false, |d| d == r)
}

/// For each `jal` (index in `rows`), its callee.
fn jals(rows: &[(String, Vec<String>)]) -> Vec<(usize, String)> {
    rows.iter().enumerate().filter(|(_, (op, o))| op == "jal" && !o.is_empty()).map(|(i, (_, o))| (i, o[0].clone())).collect()
}

/// What argument register `k` holds at the `jal` at `j`: `Param` (never written before it) or `Stored` (the value a
/// store just before the call, or in its slot, writes).
#[derive(PartialEq)]
enum Held {
    Param,
    Stored,
    /// Loaded from this field offset (hex, no `0x`) before the branch that alone reaches the call's block.
    Loaded(String),
}

fn held(rows: &[(String, Vec<String>)], j: usize, k: usize) -> Option<Held> {
    let r = ARGS[k];
    let slot = rows.get(j + 1);
    if let Some((op, o)) = slot {
        if writes(op, o, r) {
            return None;
        }
    }
    if !rows[..j].iter().any(|(op, o)| writes(op, o, r)) {
        return Some(Held::Param);
    }
    if let Some((op, o)) = slot {
        if STORES.contains(&op.as_str()) && o.first().map_or(false, |x| x == r) {
            return Some(Held::Stored);
        }
    }
    // the block before the jal: back to a label or a branch's slot, with no write of the register after the store
    let mut i = j;
    while i > 0 {
        i -= 1;
        let (op, o) = &rows[i];
        if op == "label" || is_control(op) || (i > 0 && is_control(&rows[i - 1].0)) {
            break;
        }
        if writes(op, o, r) {
            return None;
        }
        if STORES.contains(&op.as_str()) && o.first().map_or(false, |x| x == r) {
            return Some(Held::Stored);
        }
    }
    loaded_before_branch(rows, j, r).map(Held::Loaded)
}

/// The field offset `r` was loaded from before the one branch that reaches the `jal`'s block, or None.
fn loaded_before_branch(rows: &[(String, Vec<String>)], j: usize, r: &str) -> Option<String> {
    let start = (0..j).rev().find(|&i| rows[i].0 == "label")?;
    if rows[start..j].iter().any(|(op, o)| writes(op, o, r)) {
        return None;
    }
    let label = rows[start].1.first()?;
    // nothing falls into the block: the instruction two above the label is an unconditional jump
    if start < 2 || !matches!(rows[start - 2].0.as_str(), "b" | "j" | "jr") {
        return None;
    }
    let branches: Vec<usize> = (0..rows.len())
        .filter(|&i| is_control(&rows[i].0) && rows[i].1.last() == Some(label))
        .collect();
    let [b] = branches[..] else { return None };
    if matches!(rows[b].0.as_str(), "b" | "j") || rows.get(b + 1).map_or(false, |(op, o)| writes(op, o, r)) {
        return None;
    }
    for i in (0..b).rev() {
        let (op, o) = &rows[i];
        if op == "lw" && o.first().map_or(false, |x| x == r) {
            let offset = o.get(1)?.split('(').next()?;
            let value = offset.strip_prefix("0x")?;
            return Some(value.trim_start_matches('0').to_string()).filter(|v| !v.is_empty());
        }
        if op == "label" || is_control(op) || writes(op, o, r) {
            break;
        }
    }
    None
}

/// Trace the two straight-line paths of an entry branch around sibling calls.
fn sibling_prefix(
    rows: &[(String, Vec<String>)],
    first: usize,
    second: usize,
    arity: usize,
    short_arity: usize,
) -> Option<usize> {
    let missing = arity.checked_sub(short_arity)?;
    if short_arity == 0 || missing == 0 || arity > ARGS.len() {
        return None;
    }
    let branch = rows[..first].iter().position(|(op, _)| is_control(op) || op == "label")?;
    let (op, operands) = &rows[branch];
    // Exclude likely branches, whose slots execute on only one of the two paths.
    if !matches!(op.as_str(), "beq" | "bne" | "beqz" | "bnez" | "bgez" | "bgtz" | "blez" | "bltz") {
        return None;
    }
    let label = operands.last()?;
    let alternate = rows.iter().position(|(op, args)| op == "label" && args.first() == Some(label))?;
    // The first arm cannot fall into the second. The branch and the jump each need an actual slot.
    if branch + 1 >= first || first + 3 >= alternate || alternate >= second {
        return None;
    }
    let jump = alternate - 2;
    let (jump_op, jump_args) = &rows[jump];
    if !matches!(jump_op.as_str(), "b" | "j") && !(jump_op == "jr" && jump_args.as_slice() == ["$ra"]) {
        return None;
    }
    if rows.iter().filter(|(op, args)| is_control(op) && args.last() == Some(label)).count() != 1 {
        return None;
    }
    let shared = rows[..branch].iter().chain(&rows[branch + 1..branch + 2]);
    let first_arm = rows[branch + 2..first].iter().chain(&rows[first + 1..first + 2]);
    let second_arm = rows[alternate + 1..second].iter().chain(rows.get(second + 1..second + 2)?);
    let straight = |(op, _): &(String, Vec<String>)| op != "label" && !is_control(op);
    if !shared.clone().all(straight)
        || !first_arm.clone().all(straight)
        || !rows[first + 2..jump].iter().all(straight)
        || !straight(&rows[jump + 1])
        || !second_arm.clone().all(straight)
    {
        return None;
    }
    for (index, reg) in ARGS.into_iter().enumerate() {
        let changed = |(op, operands): &(String, Vec<String>)| writes(op, operands, reg);
        if index < missing {
            if shared.clone().any(changed) || first_arm.clone().any(changed) || second_arm.clone().any(changed) {
                return None;
            }
        } else {
            let expected_write = index < arity;
            if first_arm.clone().any(changed) != expected_write || second_arm.clone().any(changed) != expected_write {
                return None;
            }
        }
    }
    Some(missing)
}

/// The last field read at `offset` the body spells before `at`: `p->mA0`, `((T *) p)->unkA0`.
fn field_read(clean: &[char], opening: usize, at: usize, offset: &str) -> Option<Text> {
    let spelled = re(&format!(
        r"(?:\(\s*\(\s*\w+\s*\*\s*\)\s*\w+\s*\)|\b\w+)\s*->\s*(?:m|unk|field_)0*(?i:{offset})(?![0-9A-Za-z_])"
    ));
    let found = finditer(&spelled, clean, opening, at).pop()?;
    Some(clean[found[0]?..found[1]?].to_vec())
}

/// The plain identifier a statement `X = v;` ending right before `at` assigns.
fn stored_value(clean: &[char], at: usize, opening: usize) -> Option<Text> {
    let mut end = at;
    while end > opening && clean[end - 1].is_whitespace() {
        end -= 1;
    }
    if end <= opening || clean[end - 1] != ';' {
        return None;
    }
    let mut start = end - 1;
    while start > opening && !matches!(clean[start - 1], ';' | '{' | '}') {
        start -= 1;
    }
    let stmt = &clean[start..end];
    let m = re(r"(?<![=!<>+\-*/%&|^])=\s*([A-Za-z_]\w*)\s*;\s*\Z").search(stmt, 0)?;
    Some(group(stmt, &m, 1).to_vec())
}

fn assigned(body: &[char], name: &str) -> bool {
    re(&format!(r"(?<![\w.>]){name}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--)|(?&)\s*{name}\b"))
        .search(body, 0)
        .is_some()
}

/// Every local `x` assigned exactly once, as `x = param;`, with its uses read as `param` (the copy statement kept).
fn fold_copies(source: &[char], name: &[char], param: &str) -> Option<Text> {
    let part = view(source, name)?;
    let body_start = part.opening + 1;
    let body = &part.clean[body_start..part.end.saturating_sub(1)];
    let copy = re(&format!(r"(?<![\w.>])([A-Za-z_]\w*)\s*=\s*{param}\s*;"));
    let mut edits = vec![];
    for m in finditer(&copy, body, 0, body.len()) {
        let local: String = group(body, &m, 1).iter().collect();
        if local == param {
            continue;
        }
        let sets = finditer(&re(&format!(r"(?<![\w.>]){local}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{local}\b|\b{local}\s*(?:\+\+|--)|(?&)\s*{local}\b")), body, 0, body.len());
        if sets.len() != 1 {
            continue;
        }
        let (copy_a, copy_b) = (m[0].unwrap(), m[1].unwrap());
        for u in finditer(&re(&format!(r"(?<![\w.>]){local}\b")), body, 0, body.len()) {
            let a = u[0].unwrap();
            // the declaration comes before the single assignment; only reads after it are the copy's
            if a < copy_b {
                continue;
            }
            edits.push((body_start + a, body_start + u[1].unwrap(), cs(param)));
        }
    }
    (!edits.is_empty()).then(|| edit(source, &edits))
}

/// `unguarded`, without the children that pass a call an argument the target never sets (`call_slots::gains_fit`).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let mut out = unguarded(source, name, asm);
    out.retain(|(_, child)| super::call_slots::gains_fit(source, child, name, asm));
    out
}

fn unguarded(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let fname: String = name.iter().collect();
    let rows = rows(asm);
    let all = jals(&rows);
    // the function's own parameters
    let e: String = escape(name).iter().collect();
    let head = finditer(&re(&format!(r"\b{e}\s*\(([^()]*)\)\s*$")), clean, 0, part.opening + 1);
    let before: Text = {
        let mut b = clean[..part.opening].to_vec();
        while b.last().map_or(false, |c| c.is_whitespace()) {
            b.pop();
        }
        b
    };
    let names: Vec<Option<Text>> = match re(&format!(r"\b{e}\s*\(([^()]*)\)\s*\Z")).search(&before, 0) {
        Some(m) => params(group(&before, &m, 1)).iter().map(|p| param_name(p)).collect(),
        None => vec![],
    };
    let _ = head;
    let body = &clean[part.opening..part.end];
    let mut out = vec![];
    let mut seen: Vec<String> = vec![];
    for (_, callee) in &all {
        if *callee == fname || seen.contains(callee) {
            continue;
        }
        seen.push(callee.clone());
        let sites_asm: Vec<usize> = all.iter().filter(|(_, c)| c == callee).map(|(i, _)| *i).collect();
        let sites = finditer(&re(&format!(r"(?<![\w.>]){}\s*\(", escape(&cs(callee)).iter().collect::<String>())), clean, part.opening, part.end);
        if sites.is_empty() || sites.len() != sites_asm.len() {
            continue;
        }
        let proto = finditer(&re(&format!(r"\b{}\s*\(([^()]*)\)\s*;", escape(&cs(callee)).iter().collect::<String>())), clean, 0, part.opening).first().cloned();
        // The complete sibling call already establishes the callee's C arity.
        if let ([first_site, second_site], [first, second]) = (sites.as_slice(), sites_asm.as_slice()) {
            let a = first_site[1].unwrap() - 1;
            let b = second_site[1].unwrap() - 1;
            if let (Some(a_end), Some(b_end)) = (match_close(clean, a), match_close(clean, b)) {
                let full = split_top(clean, a + 1, a_end, ",");
                let (start, end) = trim_span(source, b + 1, b_end);
                let count = if start == end { 0 } else { split_top(clean, start, end, ",").len() };
                if let Some(missing) = sibling_prefix(&rows, *first, *second, full.len(), count) {
                    let prefix = (0..missing)
                        .map(|i| {
                            let p: String = names.get(i)?.as_ref()?.iter().collect();
                            let (start, end) = full[i];
                            (text(clean, start, end).trim() == p && !assigned(body, &p)).then_some(p)
                        })
                        .collect::<Option<Vec<_>>>();
                    if let Some(prefix) = prefix {
                        let child = edit(source, &[(start, start, cs(&format!("{}, ", prefix.join(", "))))]);
                        out.push((cs(FAMILY), child));
                    }
                }
            }
        }
        let mut edits = vec![];
        let mut added_params: Vec<String> = vec![];
        let mut added_max = 0;
        for (m, &j) in sites.iter().zip(&sites_asm) {
            let open = m[1].unwrap() - 1;
            let Some(close) = match_close(clean, open) else { continue };
            let (ta, tb) = trim_span(clean, open + 1, close);
            let n = if ta == tb { 0 } else { split_top(clean, open + 1, close, ",").len() };
            let mut extra: Vec<String> = vec![];
            for k in n..4 {
                match held(&rows, j, k) {
                    Some(Held::Param) => {
                        let Some(Some(p)) = names.get(k) else { break };
                        let p: String = p.iter().collect();
                        if assigned(body, &p) {
                            break;
                        }
                        added_params.push(p.clone());
                        extra.push(p);
                    }
                    Some(Held::Stored) => {
                        let Some(v) = stored_value(clean, m[0].unwrap(), part.opening) else { break };
                        extra.push(v.iter().collect());
                    }
                    Some(Held::Loaded(offset)) => {
                        let Some(e) = field_read(clean, part.opening, m[0].unwrap(), &offset) else { break };
                        extra.push(e.iter().collect());
                    }
                    None => break,
                }
            }
            if extra.is_empty() || n == 0 && extra.len() < 2 {
                continue;
            }
            added_max = added_max.max(extra.len());
            let sep = if n == 0 { "" } else { ", " };
            edits.push((tb, tb, cs(&format!("{sep}{}", extra.join(", ")))));
        }
        if edits.is_empty() {
            continue;
        }
        if let Some(p) = &proto {
            let tys = split_top(clean, p[2].unwrap(), p[3].unwrap(), ",");
            let inner = text(clean, p[2].unwrap(), p[3].unwrap());
            let inner = inner.trim();
            // an unprototyped `f()` takes any arguments: leave it
            if !inner.is_empty() {
                if inner == "void" || inner.contains("...") || tys.len() + added_max > 4 {
                    continue;
                }
                let at = trim_span(clean, tys.last().unwrap().0, tys.last().unwrap().1).1;
                edits.push((at, at, cs(&", s32".repeat(added_max))));
            }
        }
        let child = edit(source, &edits);
        let mut folded = child.clone();
        for p in &added_params {
            if let Some(f) = fold_copies(&folded, name, p) {
                folded = f;
            }
        }
        let plain = super::scaffold_strip::plain(&folded, name, &[]).flatten();
        out.push((cs(FAMILY), child.clone()));
        if folded != child {
            out.push((cs(FAMILY), folded.clone()));
        }
        if let Some(p) = plain {
            if p != folded && p != child {
                out.push((cs(FAMILY), p));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "live_register_call_arguments.variants" => {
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

    const ASM: &str = "glabel f\n/* 0 0 */ addiu $sp, $sp, -0x18\n/* 4 4 */ sw $ra, 0x10($sp)\n/* 8 8 */ addu $t3, $a1, $zero\n/* c c */ addu $a1, $zero, $zero\n.L1:\n/* 10 10 */ lbu $v0, 0x0($a0)\n/* 14 14 */ bnel $v0, $zero, .L1\n/* 18 18 */ addiu $a1, $a1, 0x1\n/* 1c 1c */ jal g\n/* 20 20 */ sw $a1, 0x0($t3)\n/* 24 24 */ lw $ra, 0x10($sp)\n/* 28 28 */ jr $ra\n/* 2c 2c */ addiu $sp, $sp, 0x18\n";

    #[test]
    fn stored_count_and_untouched_parameter_are_appended() {
        let src = "s32 g();\nvoid f(u8 *arg0, s32 *arg1, u8 *arg2) {\n    s32 n;\n    n = 0;\n    while (*arg0 != 0) { n++; }\n    *arg1 = n;\n    g(arg0);\n}\n";
        let v = all(src, ASM);
        assert!(v.iter().any(|t| t.contains("g(arg0, n, arg2);") && t.contains("s32 g();")), "{v:?}");
    }

    #[test]
    fn a_copy_of_the_appended_parameter_is_read_as_the_parameter() {
        let src = "void g(u8 *);\nvoid f(u8 *arg0, s32 *arg1, u8 *arg2) {\n    u8 *late;\n    s32 n;\n    late = arg2;\n    n = 0;\n    do { while (*arg0 != 0) { late[n] = 1; n++; } } while (0);\n    *arg1 = n;\n    g(arg0);\n}\n";
        let v = all(src, ASM);
        assert!(v.iter().any(|t| t.contains("void g(u8 *, s32, s32);") && t.contains("g(arg0, n, arg2);") && t.contains("late = arg2;\n")), "{v:?}");
        assert!(v.iter().any(|t| t.contains("arg2[n] = 1;") && t.contains("u8 *late;") && t.contains("g(arg0, n, arg2);")), "{v:?}");
    }

    #[test]
    fn a_field_loaded_before_the_branch_is_passed_in_the_far_arm() {
        let asm = "glabel f\n/* 0 0 */ lw $a2, 0xA0($s0)\n/* 4 4 */ slt $at, $a2, $t0\n/* 8 8 */ bnez $at, .L2\n/* c c */ addiu $a0, $sp, 0x40\n/* 10 10 */ jal h\n/* 14 14 */ nop\n/* 18 18 */ b .L3\n/* 1c 1c */ nop\n.L2:\n/* 20 20 */ lui $a1, %hi(D)\n/* 24 24 */ jal g\n/* 28 28 */ addiu $a1, $a1, %lo(D)\n.L3:\n/* 2c 2c */ jr $ra\n/* 30 30 */ nop\n";
        let src = "void g();\nvoid f(T *p) {\n    s32 buf[4];\n    if (p->mA0 >= p->m10) {\n        h(buf);\n    } else {\n        g(buf, &D);\n    }\n}\n";
        let v = all(src, asm);
        assert!(v.iter().any(|t| t.contains("g(buf, &D, p->mA0);")), "{v:?}");
        // the load is overwritten before the branch: nothing to add
        let asm = asm.replace("slt $at, $a2, $t0", "addiu $a2, $a2, 1");
        assert!(all(src, &asm).iter().all(|t| t.contains("g(buf, &D);")));
    }

    #[test]
    fn sibling_call_recovers_leading_parameters_only_on_the_unique_path() {
        let src = "void g(int, int, void *); void f(int x, int y, int flag) { if (flag) { g(x, y, \"left, with comma\"); return; } g(\"right, with comma\"); }";
        let asm = "glabel f\nbeqz $a2, .Lother\nnop\njal g\nmove $a2, $t0\nb .Lexit\nnop\n.Lother:\njal g\nmove $a2, $t1\n.Lexit:\njr $ra\nnop\n";
        let repaired = |src: &str, asm: &str| all(src, asm).iter().any(|t| t.contains("g(x, y, \"right, with comma\");"));
        assert!(repaired(src, asm));
        assert!(!repaired(src, &asm.replace("beqz $a2, .Lother\nnop", "beqz $a2, .Lother\nmove $a0, $t2")));
        assert!(!repaired(src, &asm.replace("b .Lexit", "b .Lother")));
        assert!(!repaired(src, &asm.replace("move $a2, $t1", "move $a3, $t1")));
        assert!(!repaired(src, &asm.replace("move $a2, $t0", "nop\nmove $a2, $t0")));
        assert!(!repaired(&src.replace("g(\"right, with comma\");", "y = flag; g(\"right, with comma\");"), asm));
        assert!(!repaired(&src.replace("g(x, y, \"left, with comma\")", "g(y, x, \"left, with comma\")"), asm));
    }

    #[test]
    fn a_written_register_or_reassigned_parameter_adds_nothing() {
        // $a1 set to something else just before the call: no evidence for it
        let asm = ASM.replace("/* 20 20 */ sw $a1, 0x0($t3)", "/* 20 20 */ addiu $a1, $zero, 0x3");
        let src = "s32 g();\nvoid f(u8 *arg0, s32 *arg1, u8 *arg2) {\n    s32 n;\n    n = 0;\n    *arg1 = n;\n    g(arg0);\n}\n";
        assert!(all(src, &asm).is_empty());
        // the parameter in $a2 is reassigned by the source: only the stored count is evidenced, then the run stops
        let src = "s32 g();\nvoid f(u8 *arg0, s32 *arg1, u8 *arg2) {\n    s32 n;\n    n = 0;\n    arg2 = 0;\n    *arg1 = n;\n    g(arg0);\n}\n";
        let v = all(src, ASM);
        assert!(v.iter().all(|t| t.contains("g(arg0, n);")), "{v:?}");
    }
}
