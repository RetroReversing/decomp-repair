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
use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "gbi_command_swap";
const LIMIT: usize = 96;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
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

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("++") {
        return vec![];
    }
    let lines = macro_lines(source);
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for pair in lines.windows(2) {
        let (a0, a1, ref c0) = pair[0];
        let (b0, b1, ref c1) = pair[1];
        if a1 != b0 || c0 != c1 || source[a0..a1] == source[b0..b1] {
            continue;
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
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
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
}
