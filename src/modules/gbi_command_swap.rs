//! gbi_command_swap: two neighbouring display-list macros on one post-incremented cursor
//! (`gDPSetRenderMode(gDisplayListPtr++, ..); gDPSetTexturePersp(gDisplayListPtr++, ..);`) written in the
//! other order, one pair per child.
//!
//! SN GCC 2.8.1 (a 461-instruction N64 render-state setter, twelve `if (state == K)` arms of five or six Gbi
//! commands each): four arms emit their SetTexturePersp before their SetRenderMode and the rest after. The command
//! order is in the target's store offsets, and it also decides which arms' tails jump2 cross-jumps, so the wrong
//! order costs far more than two stores (9150 with every arm in one order; each arm swapped alone improved:
//! 7080, 5310, 8290, 6450; all four 0). No family swapped whole macro statements: the store-order families work on
//! plain assignments, and a macro's stores are its own.
//!
//! A swap changes the display list the game builds, so it is only a hypothesis that the draft's order is wrong. When
//! both commands' first words are literals and the target's own stores (`asm_cursor_commands::commands`) put them in
//! the draft's order, the swap is wrong whatever it scores: a 1,071-instruction SN GCC 2.7.2 text-strip renderer
//! scored 20 better with `0xB2180004` written before `0xB2180002`, while the target stores 0, 2, 4, 6 in that order.
use super::pattern_repairs::{finditer, group, re_m};
use super::asm_cursor_commands::constant_words;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "gbi_command_swap";
const LIMIT: usize = 96;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// Whether the round brackets of `text` balance and never close below zero.
fn balanced(text: &[char]) -> bool {
    let mut depth = 0i32;
    for &c in text {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        }
    }
    depth == 0
}

/// One macro line: (start, end incl. newline, cursor expression).
type Line = (usize, usize, String);

fn macro_lines(source: &[char]) -> Vec<Line> {
    // `   gXxx(cursor++, ...);` alone on its line
    let rx = re_m(r"^[ \t]*g[A-Z][A-Za-z0-9_]*[ \t]*\([ \t]*([A-Za-z_][\w.>\-]*)[ \t]*\+\+[ \t]*(?:,[^\n]*)?\)[ \t]*;[ \t]*\n");
    let mut out = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        if !balanced(&source[a..b]) {
            continue;
        }
        let cursor: String = group(source, &m, 1).iter().collect();
        out.push((a, b, cursor));
    }
    out
}

/// The macro's first word, when it is an integer literal: `gCmd(cursor++, 0xB2180002, x);` gives 0xB2180002.
fn first_word(line: &[char]) -> Option<i128> {
    let rx = re_m(r"\+\+[ \t]*,[ \t]*(0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*[ \t]*[,)]");
    let m = finditer(&rx, line, 0, line.len()).into_iter().next()?;
    let digits: String = group(line, &m, 1).iter().collect();
    let value = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(hex) => i128::from_str_radix(hex, 16).ok()?,
        None => digits.parse::<i128>().ok()?,
    };
    Some(value & 0xFFFF_FFFF)
}

/// Whether one stretch of the target stores command words `a` and `b`, each once, through one cursor, `a` first.
fn target_keeps(words: &[Vec<(Vec<char>, i128, i128)>], a: i128, b: i128) -> bool {
    words.iter().any(|stretch| {
        let at = |w: i128| {
            let hits: Vec<(&Vec<char>, i128)> = stretch.iter().filter(|(_, _, v)| *v == w).map(|(s, at, _)| (s, *at)).collect();
            if hits.len() == 1 { Some(hits[0]) } else { None }
        };
        matches!((at(a), at(b)), (Some((s, i)), Some((t, j))) if s == t && i < j)
    })
}

pub fn variants(source: &[char], _name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("++") {
        return vec![];
    }
    let lines = macro_lines(source);
    let order = if asm.is_empty() { vec![] } else { constant_words(asm).unwrap_or_default() };
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for pair in lines.windows(2) {
        let (a0, a1, ref c0) = pair[0];
        let (b0, b1, ref c1) = pair[1];
        if a1 != b0 || c0 != c1 || source[a0..a1] == source[b0..b1] {
            continue;
        }
        if let (Some(wa), Some(wb)) = (first_word(&source[a0..a1]), first_word(&source[b0..b1])) {
            if target_keeps(&order, wa, wb) {
                continue;
            }
        }
        let mut next: Vec<char> = source[..a0].to_vec();
        next.extend_from_slice(&source[b0..b1]);
        next.extend_from_slice(&source[a0..a1]);
        next.extend_from_slice(&source[b1..]);
        if !out.iter().any(|(_, t)| *t == next) {
            out.push((cs(FAMILY), next));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gbi_command_swap.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &[]).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn swaps_each_neighbouring_pair() {
        let src = "void f(s32 s) {\n    if (s == 8) {\n        gDPPipeSync(gDisplayListPtr++);\n        gDPSetRenderMode(gDisplayListPtr++, 0x504240);\n        gDPSetTexturePersp(gDisplayListPtr++, 0x80000);\n    }\n}\n";
        let out = one(src);
        assert_eq!(out.len(), 2);
        assert!(out[1].contains("gDPSetTexturePersp(gDisplayListPtr++, 0x80000);\n        gDPSetRenderMode(gDisplayListPtr++, 0x504240);\n"));
        assert!(out[0].contains("gDPSetRenderMode(gDisplayListPtr++, 0x504240);\n        gDPPipeSync(gDisplayListPtr++);\n"));
    }

    #[test]
    fn keeps_other_cursors_and_identical_lines_apart() {
        assert!(one("void f(void) {\n    gDPPipeSync(a++);\n    gDPPipeSync(b++);\n    gDPPipeSync(b++);\n}\n").is_empty());
    }

    #[test]
    fn needs_whole_statements() {
        assert!(one("void f(void) {\n    gDPSetCombine(g++, (x,\n        y));\n    gDPPipeSync(g++);\n}\n").is_empty());
    }

    const TARGET: &str = "lui $v1, %hi(gfxDlCursor)\nlw $v1, %lo(gfxDlCursor)($v1)\nlui $t2, (0xB2180002 >> 16)\nori $t2, $t2, (0xB2180002 & 0xFFFF)\nlui $t1, (0xB2180004 >> 16)\nori $t1, $t1, (0xB2180004 & 0xFFFF)\naddiu $v0, $v1, 0x8\nlui $at, %hi(gfxDlCursor)\nsw $v0, %lo(gfxDlCursor)($at)\nsw $t2, 0x0($v1)\nsw $a0, 0x4($v1)\naddiu $v0, $v1, 0x10\nlui $at, %hi(gfxDlCursor)\nsw $v0, %lo(gfxDlCursor)($at)\nsw $t1, 0x8($v1)\nsw $a1, 0xC($v1)\njr $ra\nnop\n";

    fn with(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn never_swaps_commands_the_target_stores_in_the_drafts_order() {
        let kept = "void f(u32 a, u32 b) {\n    gCmd(gfxDlCursor++, 0xB2180002, a);\n    gCmd(gfxDlCursor++, 0xB2180004, b);\n}\n";
        assert!(with(kept, TARGET).is_empty());
        let wrong = "void f(u32 a, u32 b) {\n    gCmd(gfxDlCursor++, 0xB2180004, b);\n    gCmd(gfxDlCursor++, 0xB2180002, a);\n}\n";
        assert_eq!(with(wrong, TARGET).len(), 1);
        assert_eq!(with(kept, "").len(), 1);
    }
}
