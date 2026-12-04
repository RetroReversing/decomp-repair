//! Rust-only repair: a disassembler's address label written in C as a symbol name, spelled as one that links.
//!
//! luvdis writes `bl _0801FFA4` where it found a call target but made no function there, and `=_0801A768` for some
//! literal-pool words. The decompiler drafts those names as they stand (`u8 _0801FFA4(void *, void *);`), but a symbol
//! table only knows an address by a name that says what it is (`sub_` for code, `D_` for data), so the call never
//! links and the function stays a few points off with nothing else wrong.
//!
//! The evidence is in the target: it writes the same label, or the `sub_` name of that address. A name the text calls
//! (or declares as a function) becomes `sub_ADDR`, any other use `D_ADDR`. The judge compares the linked address, so a
//! wrong guess is rejected. A name used as a `goto` label is C's own and is left alone.
//!
//! A GBA game (old_agbcc, `-mthumb-interwork -O2`): a 103-instruction function saved at 10 after the permuter's other
//! repairs is exact with its one call to `_0801FFA4` written `sub_0801FFA4`.
//!
//! One child renames every such label at once: each is a link error on its own.
use super::csource::blank;
use super::integer_repair_support::edit;
use super::pattern_repairs::{re, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "luvdis_label_symbol",
    families: &["luvdis_label_symbol"],
    needs: &["source", "name", "asm"],
    order: 12,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "luvdis_label_symbol";
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The eight hex digits of every address the target names as `_ADDR` or `sub_ADDR`.
fn target_addresses(asm: &[char]) -> BTreeSet<String> {
    re(r"(?<![A-Za-z0-9_])(?:sub)?_(0[0-9A-F]{7})(?![A-Za-z0-9_])")
        .find_all(asm)
        .iter()
        .map(|m| s(&asm[m[2].unwrap_or(0)..m[3].unwrap_or(0)]))
        .collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let known = target_addresses(asm);
    let own = s(name);
    // label -> (every place it is written, whether any of them calls it)
    let mut labels: BTreeMap<String, (Vec<(usize, usize)>, bool)> = BTreeMap::new();
    let mut local: BTreeSet<String> = BTreeSet::new();
    for hit in re(r"(?<![A-Za-z0-9_])_(0[0-9A-F]{7})(?![A-Za-z0-9_])").find_all(&clean) {
        let (Some(start), Some(end)) = (hit[0], hit[1]) else { continue };
        let label = s(&clean[start..end]);
        if label == own || !known.contains(&label[1..]) {
            continue;
        }
        let before = s(&clean[..start]);
        let before = before.trim_end();
        let after = clean[end..].iter().copied().find(|c| !c.is_whitespace());
        let opens = matches!(before.chars().last(), None | Some(';') | Some('{') | Some('}'));
        if before.ends_with("goto") || (after == Some(':') && opens) {
            local.insert(label);
            continue;
        }
        let found = labels.entry(label).or_default();
        found.0.push((start, end));
        found.1 |= after == Some('(');
    }
    let mut edits: Vec<Edit> = vec![];
    for (label, (places, called)) in &labels {
        if local.contains(label) {
            continue;
        }
        let kind = if *called { "sub" } else { "D" };
        for &(start, end) in places {
            edits.push((start, end, cs(&format!("{kind}{label}"))));
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "luvdis_label_symbol.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn names_a_called_label_as_a_function() {
        let src = "u8 _0801FFA4(void *, s32); /* _0801FFA4 */\n\nu8 f(void *a) {\n  return _0801FFA4(a, 1);\n}\n";
        let want = "u8 sub_0801FFA4(void *, s32); /* _0801FFA4 */\n\nu8 f(void *a) {\n  return sub_0801FFA4(a, 1);\n}\n";
        assert_eq!(run(src, "\tbl _0801FFA4\n"), vec![want.to_string()]);
        // the target may spell the address as a function while the saved C still has the label
        assert_eq!(run(src, "\tbl sub_0801FFA4\n"), vec![want.to_string()]);
    }

    #[test]
    fn names_data_and_every_label_in_one_child() {
        let src = "extern s32 _0801A768;\nvoid f(void) {\n    _08000010(&_0801A768);\n}\n";
        let want = "extern s32 D_0801A768;\nvoid f(void) {\n    sub_08000010(&D_0801A768);\n}\n";
        assert_eq!(run(src, "ldr r0, _08000020 @ =_0801A768\n\tbl _08000010\n"), vec![want.to_string()]);
    }

    #[test]
    fn leaves_goto_labels_and_names_the_target_never_writes() {
        let src = "void f(void) {\n    goto _08000010;\n_08000010:\n    return;\n}\n";
        assert!(run(src, "_08000010:\n\tb _08000010\n").is_empty());
        assert!(run("void f(void) { _08000030(); }", "\tbl sub_08000040\n").is_empty());
        assert!(run("void f(void) { x_08000040(); }", "\tbl sub_08000040\n").is_empty());
    }
}
