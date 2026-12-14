//! Rust-only repair: a value-returning function whose target never uses `$v0` at its exit is declared `void`.
//!
//! The inverse of `nonvoid_no_return`. m2c and the draft give a function that finds something in a loop
//! (`return e;` inside, `return NULL;` after) a pointer or word return type, so the compiler keeps the result
//! live in `$v0` and fills the loop branch's delay slot differently (an annulled `bnel`, a `move $v0, ...` at each
//! exit). The target is `void`: its loop-closing branch is a plain `bnez` whose delay slot holds a copy of the
//! loop head's first instruction, and that instruction writes `$v0`, which a value-returning function could not
//! have done on the fall-through path to `jr $ra`. A search loop of 133 instructions in a KMC GCC 2.7.2 -O2 -g
//! game stalled at 275 with the draft's `void *` and went to 0 as `void` with `return;`.
//!
//! Offered only when the target has a non-likely branch whose delay slot writes `$v0` with the instruction just
//! before the branch's target label, and the fall-through reaches `jr $ra` without touching `$v0`; or a forward
//! guard branch whose delay slot is `lui $v0, %hi(sym)` (an address half, never a plausible result), whose
//! fall-through reads `$v0` next, and whose target reaches `jr $ra` without touching `$v0`. The second shape is a
//! guarded table append (`if (n < 6) { p = base + n * 8; ...; count = n + 1; }`) under SN GCC 2.8.1 -O2 that m2c
//! ended with `return count;`: kept live, `$v0` blocked reorg from filling the guard's slot with the base's `lui`,
//! so the base took `$v1` (20); `void` let the slot take it and the base `$v0` (with `local_web_split`, 0). Every
//! `return X;` becomes `return;`, a trailing bare `return;` is dropped, and the header's prototype follows.
use super::csource::{find, rfind_char};
use super::integer_repair_support::{edit, view};
use super::nonvoid_no_return::{items, writes_v0, Item, BRANCHES};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dead_v0_void_return",
    families: &["dead_v0_void_return"],
    needs: &["source", "name", "asm", "header"],
    order: 21,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "dead_v0_void_return";
const FLOW: [&str; 14] = ["jal", "jalr", "j", "jr", "b", "bal", "beql", "bnel", "beqzl", "bnezl", "bc1fl", "bc1tl", "bgezl", "bltzl"];
type Text = Vec<char>;

fn touches_v0(args: &str) -> bool {
    args.contains("$v0")
}

fn falls_to_exit(items: &[Item], from: usize) -> bool {
    for (op, args) in &items[from..] {
        if op == "label" {
            continue;
        }
        if op == "jr" && args.trim() == "$ra" {
            return true;
        }
        if FLOW.contains(&op.as_str()) || BRANCHES.contains(&op.as_str()) || touches_v0(args) {
            return false;
        }
    }
    false
}

/// `$v0` is dead at the exit: a plain branch's delay slot writes it with the loop head's copy and nothing after reads it.
pub fn dead_at_exit(asm: &[char]) -> bool {
    let items = items(asm);
    if items.len() < 4 {
        return false;
    }
    for i in 0..items.len() - 2 {
        let (op, args) = &items[i];
        if !BRANCHES.contains(&op.as_str()) {
            continue;
        }
        let slot = &items[i + 1];
        if slot.0 == "label" || !writes_v0(&slot.0, &slot.1) {
            continue;
        }
        let target = args.split(',').last().unwrap().trim();
        let Some(at) = items.iter().position(|(o, a)| o == "label" && a == target) else { continue };
        if at == 0 || items[at - 1] != *slot {
            continue;
        }
        if falls_to_exit(&items, i + 2) {
            return true;
        }
    }
    guard_slot_address_half(&items)
}

/// A forward guard branch whose slot is `lui $v0, %hi(...)` read by the next fall-through instruction, and whose
/// target label reaches `jr $ra` without touching `$v0`: the exit path inherits an address half, so `$v0` is dead.
fn guard_slot_address_half(items: &[Item]) -> bool {
    for i in 0..items.len().saturating_sub(2) {
        let (op, args) = &items[i];
        if !BRANCHES.contains(&op.as_str()) {
            continue;
        }
        let (sop, sargs) = &items[i + 1];
        if sop != "lui" || !sargs.trim_start().starts_with("$v0") || !sargs.contains("%hi(") {
            continue;
        }
        let next = &items[i + 2];
        if next.0 == "label" || !next.1.split(',').skip(1).any(|a| a.contains("$v0")) {
            continue;
        }
        let target = args.split(',').last().unwrap().trim();
        let Some(at) = items.iter().position(|(o, a)| o == "label" && a == target) else { continue };
        if at > i && falls_to_exit(items, at + 1) {
            return true;
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if !dead_at_exit(asm) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let fstart = find(source, name).unwrap().0;
    let top = (rfind_char(source, '\n', fstart) + 1) as usize;
    let nm: String = escape(name).iter().collect();
    let region = rstrip(slice(&part.clean, top, part.opening));
    let Some(head) = re(&format!(r"([^;{{}}]*?)\b{nm}\s*\([^()]*\)\s*$")).search(region, 0) else { return vec![] };
    let (g0, g1) = span(&head, 1);
    let result: String = region[g0..g1].iter().collect();
    let qualifiers = re(r"^\s*(?:(?:static|inline|extern)\s+)*").search(&cs(&result), 0).map_or(0, |m| m[1].unwrap());
    let ty = result[qualifiers..].trim_end();
    if ty.is_empty() || ty == "void" {
        return vec![];
    }
    let void_decl = format!("void {}(", name.iter().collect::<String>());
    if header.windows(void_decl.len()).any(|w| w.iter().collect::<String>() == void_decl) {
        return vec![];
    }
    let mut edits: Vec<Edit> = vec![(top + g0 + qualifiers, top + g0 + qualifiers + ty.len(), cs(if result.len() == qualifiers + ty.len() { "void " } else { "void" }))];
    let before = slice(&part.clean, 0, top + g0);
    let proto = re_m(&format!(r"^([ \t]*(?:extern[ \t]+)?)([^;{{}}()\n]*?)\b{nm}\s*\([^;{{}}]*\)\s*;"));
    for p in finditer(&proto, before, 0, before.len()) {
        let (a, b) = span(&p, 2);
        let ty: String = before[a..b].iter().collect();
        if ty.trim() != "void" {
            edits.push((a, b, cs("void ")));
        }
    }
    let body = part.body();
    let shift = part.opening + 1;
    let mut returns = 0;
    let rets = re(r"\breturn\b[^;{}]*;");
    for r in finditer(&rets, body, 0, body.len()) {
        let (a, b) = (r[0].unwrap(), r[1].unwrap());
        let text: String = body[a..b].iter().collect();
        if text.trim_end_matches(';').trim() != "return" {
            edits.push((shift + a, shift + b, cs("return;")));
        }
        returns += 1;
    }
    if returns == 0 {
        return vec![];
    }
    // A bare `return;` that ends the body (`return NULL;` after the loop) is the fall-off the target has.
    let tail = fullmatch_tail(body);
    if let Some((a, b)) = tail {
        edits.retain(|e| e.0 != shift + a);
        edits.push((shift + a, shift + b, vec![]));
    }
    let text = edit(source, &edits);
    if text == source {
        return vec![];
    }
    // `void` alone often scores worse: freed `$v0` changes which register the next values take. The guarded table
    // append that taught the guard shape went 20 -> 30 as `void` and to 0 only with `local_web_split`'s base/index
    // staging as well, a step a beam that drops the worse child never takes, so offer the pair as one child too.
    let mut out = vec![(cs(FAMILY), text.clone())];
    for (_, child) in super::local_web_split::variants(&text, name).into_iter().take(COMBINED) {
        if child != text && !out.iter().any(|(_, t)| *t == child) {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

/// At most this many `void` + `local_web_split` children.
const COMBINED: usize = 8;

/// The span of a final `return ...;` that is the body's last statement at its own brace depth.
fn fullmatch_tail(body: &[char]) -> Option<(usize, usize)> {
    let mut end = rstrip(body).len();
    // The view's end may include the function's own closing brace: it is the one `}` with no `{` to match.
    let opens = body[..end].iter().filter(|c| **c == '{').count();
    let closes = body[..end].iter().filter(|c| **c == '}').count();
    if end > 0 && body[end - 1] == '}' && closes > opens {
        end = rstrip(&body[..end - 1]).len();
    }
    if end == 0 || body[end - 1] != ';' {
        return None;
    }
    let from = body[..end - 1].iter().rposition(|c| matches!(c, ';' | '{' | '}')).map_or(0, |p| p + 1);
    let stmt: String = body[from..end].iter().collect();
    if !stmt.trim_start().starts_with("return") {
        return None;
    }
    let a = from + (stmt.len() - stmt.trim_start().len());
    let depth = body[..a].iter().fold(0i32, |d, c| d + (*c == '{') as i32 - (*c == '}') as i32);
    (depth == 0).then_some((a, end))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_v0_void_return.dead_at_exit" => Some(b(dead_at_exit(&text(a[0])))),
        "dead_v0_void_return.variants" => {
            let header = a.get(3).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            let v = variants(&text(a[0]), &text(a[1]), &asm, &header);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel f\naddu $a3, $zero, $zero\nandi $v0, $a3, 0xFFFF\n.L10:\nsll $v0, $v0, 2\nlw $a2, 0($v0)\nbeql $a2, $zero, .L30\naddiu $a3, $a3, 1\nsw $t0, 0x28($a2)\nj .L40\nnop\n.L30:\nandi $v0, $a3, 0xFFFF\nsltiu $v0, $v0, 8\nbnez $v0, .L10\nandi $v0, $a3, 0xFFFF\n.L40:\naddiu $sp, $sp, 0x20\njr $ra\nnop\nendlabel f\n";
    const SRC: &str = "void *f(void *a) {\n    s32 i;\n    for (i = 0; i < 8; i++) {\n        if (g[i]) {\n            return a;\n        }\n    }\n    return NULL;\n}\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm), &[]).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn declares_void_and_drops_the_values() {
        let out = run(SRC, ASM);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0], "void f(void *a) {\n    s32 i;\n    for (i = 0; i < 8; i++) {\n        if (g[i]) {\n            return;\n        }\n    }\n    \n}\n");
    }

    #[test]
    fn follows_the_prototype() {
        let src = format!("extern void *f(void *);\n{SRC}");
        assert!(run(&src, ASM)[0].starts_with("extern void f(void *);\nvoid f("));
    }

    #[test]
    fn leaves_a_target_that_uses_v0_at_the_exit() {
        assert!(run(SRC, &ASM.replace(".L40:\n", ".L40:\nmove $v0, $a2\n")).is_empty());
        assert!(run(SRC, &ASM.replace("bnez $v0, .L10\nandi $v0, $a3, 0xFFFF\n", "bnez $v0, .L10\nnop\n")).is_empty());
        assert!(run(SRC, "").is_empty());
    }

    const GUARD: &str = "glabel f\nlui $t0, %hi(D_B)\nlw $a3, %lo(D_B)($t0)\nnop\nsltiu $v0, $a3, 6\nbeqz $v0, .L34\nlui $v0, %hi(D_A)\naddiu $v0, $v0, %lo(D_A)\nsll $v1, $a3, 3\naddu $v1, $v1, $v0\naddiu $v0, $a3, 1\nsw $a0, ($v1)\nsw $v0, %lo(D_B)($t0)\n.L34:\njr $ra\nnop\nendlabel f\n";
    const GUARD_SRC: &str = "u32 f(s32 a) {\n    u32 n = D_B;\n    if (n < 6U) {\n        *(s32 *)(D_A + n * 8) = a;\n        D_B = n + 1;\n        return D_B;\n    }\n}\n";

    #[test]
    fn a_guard_slot_holding_an_address_half_makes_it_void() {
        let out = run(GUARD_SRC, GUARD);
        assert_eq!(out, vec!["void f(s32 a) {\n    u32 n = D_B;\n    if (n < 6U) {\n        *(s32 *)(D_A + n * 8) = a;\n        D_B = n + 1;\n        return;\n    }\n}\n".to_string()]);
    }

    #[test]
    fn leaves_a_guard_whose_exit_sets_or_whose_slot_is_a_result() {
        assert!(run(GUARD_SRC, &GUARD.replace(".L34:\n", ".L34:\nmove $v0, $zero\n")).is_empty());
        assert!(run(GUARD_SRC, &GUARD.replace("lui $v0, %hi(D_A)\n", "li $v0, 0\n")).is_empty());
        assert!(run(GUARD_SRC, &GUARD.replace("addiu $v0, $v0, %lo(D_A)\n", "addiu $v1, $v1, %lo(D_A)\n")).is_empty());
    }

    #[test]
    fn offers_void_with_the_base_and_index_split_as_one_child() {
        let src = "u32 f(s32 a) {\n    void *p;\n    u32 n;\n    n = D_B;\n    if (n < 6U) {\n        p = D_A;\n        p = (s8 *)p + (n * 8);\n        *(s32 *)p = a;\n        D_B = n + 1;\n        return D_B;\n    }\n}\n";
        let out = run(src, GUARD);
        assert!(out.len() > 1, "{out:?}");
        assert!(out.iter().all(|t| t.starts_with("void f(")));
        assert!(out[1..].iter().all(|t| *t != out[0]));
    }

    #[test]
    fn leaves_a_void_function() {
        assert!(run("void f(void) {\n    g();\n}\n", ASM).is_empty());
    }
}
