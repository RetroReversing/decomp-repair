//! loop_held_scalar_pointer: a scalar global the target keeps the address of in a saved register that a loop builds
//! once, written through a pointer local in each statement that uses it.
//!
//! `lui $s3, %hi(D_x); addiu $s3, $s3, %lo(D_x)` before the first call, with later `lw`/`sw` at offset 0 of `$s3`
//! on both sides of calls, is a pointer the source took at every use: written as `D_x &= m;` KMC GCC 2.7.2 addresses
//! the global directly (`lui $v1; lw $v1, %lo(D_x)($v1)`) each time, and the address is not kept. One pointer local at
//! the head of the function (`held_symbol_pointer`) keeps it, but loop.c then emits the address before the other
//! addresses the loop hoists, one register early (`$s3` built first where the target builds it after `$s7`). A block
//! of its own around each statement, `{ T *p = &D_x; *p &= m; }`, gives cse one address to share and lets loop.c hoist
//! it in the order of its first use. On a 159-instruction N64 menu task with two such statements it took a candidate
//! from 945 (a pointer to itself, scaffolding) to an exact match.
//!
//! The target's assembly is the evidence: only a symbol whose address `lui`/`addiu` build in a saved register before
//! the first call, and which is dereferenced at offset 0 through that register at least twice, is offered. It must be
//! declared `extern T D_x;` (not volatile, not an array) and used by name alone in at least two statements.
use super::block_held_pointer::{after_labels, build, closing_of, innermost, statements, Pick};
use super::csource::{blank, find};
use super::{cs, escape, rx, RustRepairMeta};
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_held_scalar_pointer",
    families: &["loop_held_scalar_pointer"],
    needs: &["source", "name", "asm"],
    order: 1442,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_held_scalar_pointer";
const LIMIT: usize = 8;
const ID: &str = r"[A-Za-z_]\w*";

fn re(p: &str, f: u32) -> Regex {
    rx(&[&cs(p)], f)
}

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// Symbols whose address is built in a saved register before the first call and read or written at offset 0 through
/// that register at least twice.
fn held_symbols(asm: &[char]) -> Vec<Text> {
    let first_call = re(r"\bjal\b", 0).search(asm, 0).map_or(asm.len(), |m| m[0].unwrap());
    let address = re(&format!(r"lui\s+\$(s[0-8]),\s*%hi\(({ID})\)\s*\n(?:[^\n]*?\*/)?\s*addiu\s+\$\1,\s*\$\1,\s*%lo\(\2\)"), 0);
    let mut found: Vec<Text> = vec![];
    for hit in address.find_all(asm) {
        if hit[0].unwrap() >= first_call {
            continue;
        }
        let (register, symbol) = (s(&asm[hit[2].unwrap()..hit[3].unwrap()]), asm[hit[4].unwrap()..hit[5].unwrap()].to_vec());
        let user = re(&format!(r"\b[ls][bhw]u?\s+\$\w+,\s*(?:0x0|0)?\(\${register}\)"), 0);
        let uses = user.find_all(&asm[hit[1].unwrap()..]).len();
        if uses >= 2 && !found.contains(&symbol) {
            found.push(symbol);
        }
    }
    found
}

/// One `(start, end)` per statement that names `symbol`, innermost block first: each gets a pointer block of its own.
fn each_statement(clean: &[char], opening: usize, symbol: &[char]) -> Vec<(usize, usize)> {
    let sym = s(symbol);
    let bad = re(&format!(r"^\s*(?:{ID}\s+\**{ID}\s*(?:=|;|\[)|case\b|default\s*:|{ID}\s*:)"), MULTILINE);
    let mut out: Vec<(usize, usize)> = vec![];
    for hit in re(&format!(r"(?<![\w.>]){sym}\b"), 0).find_all(&clean[opening..]) {
        let position = opening + hit[0].unwrap();
        let Some(block) = innermost(clean, opening, position) else { continue };
        let Some(closing) = closing_of(clean, block) else { continue };
        let Some((a, b)) = statements(clean, block, closing).into_iter().find(|&(a, b)| a <= position && position < b)
        else {
            continue;
        };
        let (a, b) = (after_labels(clean, a), b);
        if a < b && bad.search(&clean[a..b], 0).is_none() && !out.contains(&(a, b)) {
            out.push((a, b));
        }
    }
    out
}

/// `variants(source, name, asm)`: `[(family, source)]`, the statements' pointers all together.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let Some(o) = clean[s0.min(clean.len())..s1.min(clean.len())].iter().position(|&c| c == '{') else { return vec![] };
    let opening = s0 + o;
    let mut picked: Vec<Pick> = vec![];
    for symbol in held_symbols(asm) {
        let sym = s(&symbol);
        let esc = s(&escape(&symbol));
        let Some(declared) = re(&format!(r"\bextern\s+((?:unsigned\s+|signed\s+)?{ID})\s+{esc}\s*;"), 0).search(&clean, 0)
        else {
            continue;
        };
        let kind = clean[declared[2].unwrap()..declared[3].unwrap()].to_vec();
        if kind == cs("volatile") || s(&clean).contains(&format!("held_{sym}")) {
            continue;
        }
        let mid = &clean[opening..s1.min(clean.len())];
        if re(&format!(r"(?&)\s*{sym}\b|(?<![\w.>]){sym}\s*(?:\.|\[|->)"), 0).search(mid, 0).is_some() {
            continue;
        }
        let statements = each_statement(&clean, opening, &symbol);
        if statements.len() < 2 {
            continue;
        }
        for (start, end) in statements.into_iter().take(LIMIT) {
            picked.push((start, end, symbol.clone(), kind.clone()));
        }
    }
    if picked.is_empty() {
        return vec![];
    }
    let all: Vec<&Pick> = picked.iter().collect();
    let child = build(source, &all);
    if child == source { vec![] } else { vec![(cs(FAMILY), child)] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, text, tuple};
    match name {
        "loop_held_scalar_pointer.variants" => {
            let asm = a.get(2).map(|x| text(x)).unwrap_or_default();
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "lui $s7, %hi(D_table)\n addiu $s7, $s7, %lo(D_table)\n lui $s3, %hi(gFlags)\n addiu $s3, $s3, %lo(gFlags)\n\
        .L1:\n jal step\n nop\n lw $v1, 0x0($s3)\n and $v1, $v1, $v0\n sw $v1, 0x0($s3)\n jal wait\n nop\n lw $v0, 0x0($s3)\n ori $v0, $v0, 0x100\n sw $v0, 0x0($s3)\n";
    const SRC: &str = "extern int gFlags;\nvoid f(void) {\n    do {\n        step();\n        gFlags &= ~0x100;\n        wait();\n        gFlags |= 0x100;\n    } while (more());\n}\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|v| s(&v.1)).collect()
    }

    #[test]
    fn each_statement_gets_a_pointer_block_of_its_own() {
        let out = run(SRC, ASM);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].matches("int *held_gFlags = &gFlags;").count(), 2);
        assert!(out[0].contains("(*held_gFlags) &= ~0x100;"));
        assert!(out[0].contains("(*held_gFlags) |= 0x100;"));
    }

    #[test]
    fn an_address_not_held_in_a_saved_register_is_left_alone() {
        let asm = ASM.replace("$s3", "$a2");
        assert!(run(SRC, &asm).is_empty());
    }

    #[test]
    fn one_statement_is_the_other_family() {
        let src = "extern int gFlags;\nvoid f(void) {\n    step();\n    gFlags &= ~0x100;\n}\n";
        assert!(run(src, ASM).is_empty());
    }

    #[test]
    fn a_volatile_or_address_taken_symbol_is_left_alone() {
        let src = SRC.replace("gFlags |= 0x100;", "g(&gFlags);");
        assert!(run(&src, ASM).is_empty());
    }
}
