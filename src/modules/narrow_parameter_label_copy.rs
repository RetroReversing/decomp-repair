//! Rust-only repair: a narrow parameter (`s16 arg2`) taken as a word (`s32 arg2_in`) and narrowed into a local of its
//! own type right after a top-level label that comes before its first read (`ready: arg2 = arg2_in;`), so the copy
//! out of the argument register is made in the block that label starts, not at the entry.
//!
//! Observed (SN64 GCC 2.7.2 `-G0 -mips3 -O1`, an N64 HUD display-list builder of 411 instructions): the function
//! picks a texture in an `if` that a `goto ready;` skips, then builds the display list from `ready:` on, and reads
//! its third parameter only in the tile loop. The target copies `$a2` into `$s2` at `ready:` (once in the skipping
//! branch's delay slot, once at the end of the other path): `move $s2,$a2` is the first insn of that block. Declared
//! `s16`, the parameter's copy is made at the entry and scheduled before the first branch (260 off). Copied at the top
//! (`narrow_parameter_wide_copy`) it is the same; copied just before the loop it is 500 off. Copied after the label it
//! is exact. The copy into a user variable is an insn of the block it is written in, and nothing moves it out.
//!
//! Sites: each narrow parameter `narrow_parameter_wide_copy` can widen (read at least twice, never assigned or taken
//! by address), and each label at the body's top level before the parameter's first read: one child per pair, at most
//! `LIMIT`.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::narrow_parameter_wide_copy::parameter_edits;
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_parameter_label_copy",
    families: &["narrow_parameter_label_copy"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_parameter_label_copy";
const LIMIT: usize = 6;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let body_start = part.opening + 1;
    let body_end = part.end.saturating_sub(1);
    // top-level labels (brace depth 0 in the body), `case`/`default` aside: (position after the colon, its text start)
    let label_re = re_m(r"^[ \t]*([A-Za-z_]\w*)[ \t]*:(?!:)");
    let mut labels: Vec<(usize, usize)> = vec![];
    let mut at = body_start;
    while let Some(m) = label_re.search(&clean[..body_end], at) {
        let (s, e) = span(&m, 0);
        at = e.max(s + 1);
        let word = st(group(&clean, &m, 1));
        if word == "default" || word == "case" {
            continue;
        }
        let depth: i32 = clean[body_start..s].iter().map(|&c| if c == '{' { 1 } else if c == '}' { -1 } else { 0 }).sum();
        // (a label after a `?` is a conditional's `:`, not a label; `^` anchoring makes that rare, depth checks the rest)
        if depth == 0 {
            labels.push((e, s));
        }
    }
    if labels.is_empty() {
        return vec![];
    }
    let mut out: Vec<Text> = vec![];
    for one in parameter_edits(source, name) {
        // the copy text is `\n    KIND P = P_in;`: the local's type and name come from it
        let copy = st(&one.copy);
        let Some(m) = re(r"^\s*(.+?)\s+([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*);").search(&cs(&copy), 0) else { continue };
        let ct = cs(&copy);
        let (kind, p, wide) = (st(group(&ct, &m, 1)), st(group(&ct, &m, 2)), st(group(&ct, &m, 3)));
        let Some(first) = re(&format!(r"(?<![\w.>]){p}\b")).search(&clean[..body_end], body_start) else { continue };
        let first = span(&first, 0).0;
        for &(after, _) in labels.iter().filter(|(after, _)| *after < first) {
            let edits: Vec<Edit> = vec![
                one.declaration.clone(),
                (body_start, body_start, cs(&format!("\n    {kind} {p};"))),
                (after, after, cs(&format!("\n    {p} = {wide};"))),
            ];
            out.push(edit(source, &edits));
            if out.len() >= LIMIT {
                break;
            }
        }
    }
    let mut seen: Vec<Text> = vec![];
    for child in out {
        if child != source && !seen.contains(&child) {
            seen.push(child);
        }
    }
    seen.into_iter().map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_parameter_label_copy.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, c)| st(&c)).collect()
    }

    const SRC: &str = "extern int g;\nvoid f(s16 a, s16 b) {\n    int i;\n    if (a < 3) {\n        if (a > 1) goto ready;\n    }\n    g = a;\nready:\n    i = 0;\n    do {\n        g = b + i;\n        g = b - i;\n        i++;\n    } while (i < 4);\n}\n";

    #[test]
    fn narrows_the_parameter_after_the_label_before_its_first_read() {
        let kids = children(SRC);
        assert_eq!(kids.len(), 1, "{kids:?}");
        let k = &kids[0];
        assert!(k.contains("void f(s16 a, s32 b_in)"), "{k}");
        assert!(k.contains("{\n    s16 b;"), "{k}");
        assert!(k.contains("ready:\n    b = b_in;"), "{k}");
        assert!(k.contains("g = b + i;"), "{k}");
    }

    #[test]
    fn a_parameter_read_before_every_label_or_no_label_gives_nothing() {
        // `a` is read before `ready:`; without a label nothing is proposed
        assert!(children(SRC).iter().all(|k| !k.contains("a_in")));
        assert!(children("void f(s16 b) { int i; i = b; i += b; g = i; }").is_empty());
    }

    #[test]
    fn a_label_inside_a_block_is_not_a_site() {
        let src = "void f(s16 b) {\n    int i;\n    if (g) {\nin:\n        g = 1;\n    }\n    g = b;\n    g = b + 1;\n}\n";
        assert!(children(src).is_empty());
    }
}
