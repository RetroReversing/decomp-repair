//! Rust-only repair: a block's closing run that repeats an earlier block's closing run, written as a `goto` to a
//! label placed at the earlier copy.
//!
//! ```text
//!                                    lbl: { if (f() != 0) { x = y; return; }   { if (f() != 0) { x = y; return; }
//! { if (f() != 0) { x = y; return; }          x = 0; return; }                          x = 0; return; }
//!   x = 0; return; }              ->  ...
//! ...                                     ...  goto lbl;
//! ...  if (f() != 0) { x = y; return; }
//!      x = 0; return; }
//! ```
//!
//! The game's source has the tail once and jumps to it, or twice and lets cross-jumping fold the second into a jump to
//! the first; m2c writes both copies out (or the first as a labelled block it never jumps to), and two copies are two
//! sets of pseudo registers and two blocks for the allocator and the scheduler where the target has one. In a
//! 5,800-instruction N64 menu handler (SN GCC 2.8.1) replacing the later copy of a five-line save-loading tail by a
//! jump to the earlier one took the judge to 6240 (its step 3 of four, each found by hand).
//!
//! A tail is the units that close a block (the last units of its body) ending in `return` or `goto`. For each later
//! block that closes with the same units (compared without white space) as an earlier block, at least two units and
//! forty characters of them, the later copy becomes `goto <label>;` and the label goes in front of the earlier copy
//! (in front of the block's `{` when the copy is the whole body of a bare block; a label already in front of it is
//! used). Tails with a label, a `break`, `continue` or `case` inside stay as they are, as do copies that contain each
//! other. Children come longest tail first.
use super::arm_flow_kit::{has_label, matching, squeeze, units, word_at};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "later_tail_goto_earlier_copy",
    families: &["later_tail_goto_earlier_copy"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "later_tail_goto_earlier_copy";
const LIMIT: usize = 24;
const MIN_UNITS: usize = 2;
const MIN_CHARS: usize = 40;

struct Block {
    open: usize,
    close: usize,
    units: Vec<(usize, usize)>,
    sig: Vec<String>,
}

/// Whether the text between `lo` and `hi` has a keyword that only means something at its own loop or `switch`.
fn has_loop_word(clean: &[char], lo: usize, hi: usize) -> bool {
    let mut i = lo;
    while i < hi {
        if clean[i].is_alphabetic() && (i == 0 || !(clean[i - 1].is_alphanumeric() || clean[i - 1] == '_')) {
            let w = word_at(clean, i);
            if matches!(w.as_str(), "break" | "continue" | "case" | "default") {
                return true;
            }
            i += w.chars().count().max(1);
        } else {
            i += 1;
        }
    }
    false
}

fn blocks(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<Block> {
    let mut out = vec![];
    for k in lo..hi {
        if clean[k] != '{' {
            continue;
        }
        let Some(close) = matching(clean, k) else { continue };
        let Some(list) = units(clean, k + 1, close) else { continue };
        let Some(&(a, b)) = list.last() else { continue };
        let last_word = word_at(clean, a);
        let ends = last_word == "return" || last_word == "goto" || (clean[a] == '{' && b > a);
        if !ends {
            continue;
        }
        let sig = list.iter().map(|&(x, y)| squeeze(&source[x..y]).into_iter().collect::<String>()).collect();
        out.push(Block { open: k, close, units: list, sig });
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let hi = part.end.saturating_sub(1);
    let list = blocks(source, clean, part.opening + 1, hi);
    let ends_plain = |s: &str| s.starts_with("return") || s.starts_with("goto");
    let mut found: Vec<(usize, usize, usize, usize)> = vec![]; // (chars, later, earlier, units)
    for (li, l) in list.iter().enumerate() {
        let Some(last) = l.sig.last() else { continue };
        if !ends_plain(last) {
            continue;
        }
        let mut best: Option<(usize, usize, usize)> = None; // (chars, earlier, m)
        for (ei, e) in list.iter().enumerate() {
            if e.open >= l.open || e.sig.last() != l.sig.last() {
                continue;
            }
            let m = (1..=e.sig.len().min(l.sig.len())).take_while(|&n| e.sig[e.sig.len() - n] == l.sig[l.sig.len() - n]).count();
            if m < MIN_UNITS {
                continue;
            }
            let chars: usize = l.sig[l.sig.len() - m..].iter().map(|s| s.chars().count()).sum();
            if chars < MIN_CHARS {
                continue;
            }
            let e_start = e.units[e.units.len() - m].0;
            // no copy inside the other
            if l.open <= e.close && l.open >= e_start {
                continue;
            }
            if l.open < e.close && !(l.open > e.open && l.close < e_start) {
                continue;
            }
            let l_start = l.units[l.units.len() - m].0;
            if has_label(clean, e_start, e.close) || has_label(clean, l_start, l.close) {
                continue;
            }
            if has_loop_word(clean, e_start, e.close) || has_loop_word(clean, l_start, l.close) {
                continue;
            }
            if best.map_or(true, |(c, _, bm)| m > bm || (m == bm && chars > c)) {
                best = Some((chars, ei, m));
            }
        }
        if let Some((chars, ei, m)) = best {
            found.push((chars, li, ei, m));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let text: String = source.iter().collect();
    let mut out = vec![];
    for (n, &(_, li, ei, m)) in found.iter().enumerate() {
        if n >= LIMIT {
            break;
        }
        let (l, e) = (&list[li], &list[ei]);
        let (e_first, _) = e.units[e.units.len() - m];
        let (l_first, _) = l.units[l.units.len() - m];
        let l_end = l.units[l.units.len() - 1].1;
        // the label: one already in front of the earlier copy, else a new one
        let mut label = String::new();
        let mut at = e_first;
        let whole = m == e.units.len();
        let prev = clean[..e.open].iter().rev().find(|c| !c.is_whitespace()).copied();
        if whole && matches!(prev, None | Some(';') | Some('{') | Some('}') | Some(':')) {
            at = e.open;
        }
        let before: Vec<char> = clean[..at].iter().copied().collect();
        let mut j = before.len();
        while j > 0 && before[j - 1].is_whitespace() {
            j -= 1;
        }
        let mut existing = None;
        if j > 0 && before[j - 1] == ':' {
            let mut s = j - 1;
            while s > 0 && (before[s - 1].is_alphanumeric() || before[s - 1] == '_') {
                s -= 1;
            }
            let w: String = before[s..j - 1].iter().collect();
            if !w.is_empty() && !matches!(w.as_str(), "case" | "default") && (s == 0 || !before[s - 1].is_alphanumeric()) {
                existing = Some(w);
            }
        }
        let mut edits: Vec<Edit> = vec![];
        match existing {
            Some(w) => label = w,
            None => {
                let mut k = 1;
                while label.is_empty() || text.contains(&label) {
                    label = format!("shared_tail_{k}");
                    k += 1;
                }
                let mut insert = cs(&label);
                insert.extend(cs(": "));
                edits.push((at, at, insert));
            }
        }
        edits.push((l_first, l_end, cs(&format!("goto {label};"))));
        let child = edit(source, &edits);
        if child != source {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "later_tail_goto_earlier_copy.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const TWO: &str = "void f(void) {\n    if (a == 1) {\n        { if (load_game_from_pak() != 0) {\n            d = v;\n            return;\n        }\n        d = 0;\n        return; }\n    }\n    if (b == 2) {\n        w = 3;\n        if (load_game_from_pak() != 0) {\n            d = v;\n            return;\n        }\n        d = 0;\n        return;\n    }\n}\n";

    #[test]
    fn the_later_tail_becomes_a_goto_to_a_label_at_the_earlier_block() {
        let out = texts(TWO);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("shared_tail_1: { if (load_game_from_pak() != 0)"), "{}", out[0]);
        assert!(out[0].contains("        w = 3;\n        goto shared_tail_1;\n    }\n}"), "{}", out[0]);
    }

    #[test]
    fn an_existing_label_is_reused() {
        let source = TWO.replace("{ if (load_game_from_pak() != 0) {\n            d = v;", "tail_x:\n        { if (load_game_from_pak() != 0) {\n            d = v;");
        let out = texts(&source);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("goto tail_x;"));
        assert!(!out[0].contains("shared_tail_1"));
    }

    #[test]
    fn short_or_looping_tails_stay() {
        assert!(texts("void f(void) {\n    if (a) {\n        x = 1;\n        return;\n    }\n    if (b) {\n        w = 3;\n        x = 1;\n        return;\n    }\n}\n").is_empty());
        let looped = TWO.replace("d = 0;", "d = 0; break;");
        assert_eq!(texts(&looped).len(), 0);
    }
}
