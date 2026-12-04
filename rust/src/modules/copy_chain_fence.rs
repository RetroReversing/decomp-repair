//! copy_chain_fence: the first copy of a copy chain (`r = g; g = b;`) in a one-shot `do { } while (0)` scope, so the
//! next copy survives cse (`do { r = g; } while (0); g = b;`).
//!
//! SN GCC 2.8.1 with `-fno-rerun-cse-after-loop` (a 383-instruction N64 HUD-marker draw, four colour arms each
//! zeroing r/g/b/a at entry and a sound-override rotation `r = g; g = b; b = 0xFF;` in one arm): cse follows the
//! jump into the arm and knows g and b are both 0 there, so `g = b` is a no-op it deletes; the target keeps
//! `move $s5, $s3`. The loop's NOTE_INSN_LOOP_END ends cse's block (cse_end_of_basic_block stops there before
//! loop.c has run), so with the first copy fenced the second starts a block that knows nothing and stays. With the
//! rerun after loop off, nothing deletes it later: 105 -> 0 in one step. The fence costs no instruction.
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "copy_chain_fence";
const LIMIT: usize = 16;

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

/// A simple copy `lhs = rhs;`: (start, end, lhs, rhs).
type Copy = (usize, usize, String, String);

fn copies(clean: &[char], a: usize, b: usize) -> Vec<Copy> {
    let rx = re(r"(?<![\w.>\])])([A-Za-z_]\w*)[ \t]*=[ \t]*([A-Za-z_]\w*)[ \t]*;");
    let mut out = Vec::new();
    for m in finditer(&rx, clean, a, b) {
        let lhs: String = group(clean, &m, 1).iter().collect();
        let rhs: String = group(clean, &m, 2).iter().collect();
        if lhs == rhs || ["return", "case", "goto"].contains(&lhs.as_str()) {
            continue;
        }
        out.push((m[0].unwrap(), m[1].unwrap(), lhs, rhs));
    }
    out
}

fn fenced(clean: &[char], start: usize) -> bool {
    let before: String = clean[..start].iter().rev().skip_while(|c| c.is_whitespace()).take(4).collect();
    before == "{ od" || before == "{od"
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((a, b)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    if clean.len() != source.len() {
        return vec![];
    }
    let cps = copies(&clean, a, b);
    let mut sites: Vec<(usize, usize)> = Vec::new();
    for w in cps.windows(2) {
        let (s0, e0, ref l0, ref r0) = w[0];
        let (s1, _, ref l1, ref r1) = w[1];
        if !clean[e0..s1].iter().all(|c| c.is_whitespace()) || l1 != r0 || r1 == l0 || fenced(&clean, s0) {
            continue;
        }
        sites.push((s0, e0));
    }
    let wrap = |chosen: &[(usize, usize)]| -> Vec<char> {
        let mut out = source.to_vec();
        for &(s, e) in chosen.iter().rev() {
            let mut piece: Vec<char> = cs("do { ");
            piece.extend_from_slice(&source[s..e]);
            piece.extend(cs(" } while (0);"));
            out.splice(s..e, piece);
        }
        out
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    if sites.len() > 1 {
        out.push((cs(FAMILY), wrap(&sites)));
    }
    for s in &sites {
        if out.len() >= LIMIT {
            break;
        }
        let t = wrap(&[*s]);
        if !out.iter().any(|(_, o)| *o == t) {
            out.push((cs(FAMILY), t));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "copy_chain_fence.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn fences_the_first_copy_of_a_rotation() {
        let src = "void f(void) {\n    if (m != 0) { r = g; g = b; b = 0xFF; }\n}\n";
        let out = all(src);
        assert_eq!(out, vec!["void f(void) {\n    if (m != 0) { do { r = g; } while (0); g = b; b = 0xFF; }\n}\n".to_string()]);
    }

    #[test]
    fn skips_swaps_fields_and_fenced_copies() {
        assert!(all("void f(void) {\n    t = a; a = t;\n}\n").is_empty());
        assert!(all("void f(void) {\n    p->x = g; g = b;\n}\n").is_empty());
        assert!(all("void f(void) {\n    do { r = g; } while (0); g = b;\n}\n").is_empty());
        assert!(all("void f(void) {\n    r = g; x = 1; g = b;\n}\n").is_empty());
    }
}
