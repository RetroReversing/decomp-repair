//! Rust-only repair: a copy of a byte-masked local written as an `|`-copy and a separate re-mask
//! (`c = v;` with `v = i & 0xFF;` before -> `c = v | 0; c &= 0xFF;`).
//!
//! SN GCC 2.7.2 (`-O1 -mips3`): a plain copy `c = v` joins `c` to `v`'s cse class, and because `c` lives on in a loop
//! (and so past the block) it becomes the class head: the next `v * 20` reads `c` (`sll v0,a2,2` where the target
//! reads `v`, `sll v1,v0,2`; cse.c `make_regs_eqv`). Two statements keep the copy out of the class: `c = v | 0`
//! folds to a copy, but `c &= 0xFF` sets `c` again, so cse records no plain equivalence, and combine later drops the
//! redundant `andi` (the value is already a byte), leaving the target's `move`. A single `c = v & 0xFF` keeps its
//! `andi`. 30 -> 20 on a 276-instruction race-slot setup function (the multiply's source register row pair).
//! Only a copy whose source is assigned nowhere but from a `& 0xFF` expression in the same function is rewritten.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_copy_mask_split",
    families: &["byte_copy_mask_split"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 6;

fn text(t: &[char]) -> String {
    t.iter().collect()
}

/// Every assignment to `v` in the body is `v = ... & 0xFF;` (and there is at least one).
fn byte_masked(clean: &[char], start: usize, end: usize, v: &str) -> bool {
    let any = re(&format!(r"(?<![\w.>])\b{v}\s*(?:[-+*/&|^%]|<<|>>)?=(?!=)"));
    let masked = re(&format!(r"(?<![\w.>])\b{v}\s*=(?!=)[^;]*&\s*0[xX]0*[fF][fF]\s*\)?\s*;"));
    let all = finditer(&any, clean, start, end).len();
    let good = finditer(&masked, clean, start, end).len();
    all > 0 && all == good
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end);
    let copy = re(&format!(r"(?m)^(?P<lead>[ \t]*)(?P<c>{i})\s*=\s*(?P<v>{i})\s*;", i = IDENT));
    let mut out: Vec<Text> = vec![];
    for m in finditer(&copy, clean, start, end) {
        let (c, v) = (text(group(clean, &m, 2)), text(group(clean, &m, 3)));
        if c == v || !byte_masked(clean, start, end, &v) {
            continue;
        }
        let (a, b) = (m[0].unwrap() + group(clean, &m, 1).len(), m[1].unwrap());
        let edits: Vec<Edit> = vec![(a, b, cs(&format!("{c} = {v} | 0; {c} &= 0xFF;")))];
        out.push(edit(source, &edits));
        if out.len() >= LIMIT {
            break;
        }
    }
    out.into_iter().filter(|t| t != source).map(|t| (cs("byte_copy_mask_split"), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_copy_mask_split.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(s: &str) -> Text {
    super::fmt::text(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_copy_of_a_byte_local_is_split() {
        let src = "void f(u8 i) {\n  s32 v;\n  s32 c;\n  v = i & 0xFF;\n  c = v;\n  g(v * 20, c);\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("  c = v | 0; c &= 0xFF;\n"), "{}", out[0]);
    }

    #[test]
    fn a_source_set_unmasked_is_left_alone() {
        let src = "void f(u8 i) {\n  s32 v;\n  s32 c;\n  v = i & 0xFF;\n  v += 300;\n  c = v;\n  g(c);\n}\n";
        assert!(run(src).is_empty());
    }

    #[test]
    fn a_copy_of_an_unmasked_local_is_left_alone() {
        let src = "void f(s32 i) {\n  s32 v;\n  s32 c;\n  v = i;\n  c = v;\n  g(c);\n}\n";
        assert!(run(src).is_empty());
    }
}
