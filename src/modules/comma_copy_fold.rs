//! Rust-only repair: a copy staged inside a condition's comma group (`.., v = w, test`) dropped, and the reads it fed
//! written as the value it copied.
//!
//! ```text
//! if ((a > 0) || (e = (x != 0), v = s4, e != 0)) {        if ((a > 0) || (e = (x != 0), e != 0)) {
//!     ..                                            ->       ..
//! } else {                                                } else {
//!     b = f(v, s3);                                           b = f(s4, s3);
//!     d = D_801BE0CA - v;                                     d = D_801BE0CA - s4;
//! ```
//!
//! A search hides a register copy in a condition so the copy's local shares a register with another web; the game's
//! code passed the value itself. The copy keeps the local's web alive across the condition and through every later
//! read, which pins the other webs it was merged with: on a 686-instruction N64 collision loop (SN GCC 2.7.2, `-O2`),
//! dropping the two `var_a0 = temp_s4` copies and passing `temp_s4` scores worse alone (715 to 960), but unpins the
//! staged eligibility test: `comma_staged_condition_inline` then takes that child to 480, where neither applied to the
//! 715 source alone reaches it.
//!
//! The reads replaced are the local's reads after the group, up to its next write; offered when the copied value is a
//! plain identifier not written in that stretch. Each copy alone, then all of them, deduplicated.

use super::integer_repair_support::{edit, view_with_defines, IDENT};
use super::pattern_repairs::{close, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "comma_copy_fold",
    families: &["comma_copy_fold"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "comma_copy_fold";
const LIMIT: usize = 12;

type Text = Vec<char>;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The top-level comma items of `t[a..b]` as spans, each with the comma that follows it (none for the last).
fn items(t: &[char], a: usize, b: usize) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut start) = (vec![], 0i32, a);
    for k in a..b {
        match t[k] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push((start, k));
                start = k + 1;
            }
            _ => {}
        }
    }
    out.push((start, b));
    out
}

fn call_paren(t: &[char], at: usize) -> bool {
    let mut k = at;
    while k > 0 && t[k - 1].is_whitespace() {
        k -= 1;
    }
    if k == 0 || !(is_ident(t[k - 1]) || t[k - 1] == ']') {
        return false;
    }
    let end = k;
    while k > 0 && is_ident(t[k - 1]) {
        k -= 1;
    }
    let word: String = t[k..end].iter().collect();
    !["if", "while", "return", "switch"].contains(&word.as_str())
}

/// A staged copy: the item's span with its separating comma, the group's end, the local and the copied name.
struct Copy {
    cut: (usize, usize),
    after: usize,
    local: String,
    value: String,
}

fn copies(clean: &[char], lo: usize, hi: usize) -> Vec<Copy> {
    let copy = re(&format!(r"^\s*({IDENT})\s*=(?!=)\s*({IDENT})\s*$"));
    let mut out = vec![];
    for k in lo..hi {
        if clean[k] != '(' || call_paren(clean, k) {
            continue;
        }
        let Some(past) = close(clean, k, '(', ')') else { continue };
        let parts = items(clean, k + 1, past - 1);
        if parts.len() < 2 {
            continue;
        }
        for (n, &(a, b)) in parts[..parts.len() - 1].iter().enumerate() {
            let Some(m) = copy.match_at(&clean[a..b], 0) else { continue };
            let local: String = clean[a + m[2].unwrap()..a + m[3].unwrap()].iter().collect();
            let value: String = clean[a + m[4].unwrap()..a + m[5].unwrap()].iter().collect();
            if local == value {
                continue;
            }
            // The item and the comma after it; the next item starts after that comma.
            let _ = n;
            out.push(Copy { cut: (a, b + 1), after: past, local, value });
        }
    }
    out
}

fn write_of(name: &str) -> String {
    format!(r"(?<![\w.>])(?:{name}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|{name}\s*(?:\+\+|--)|(?:\+\+|--|(?&))\s*{name}\b)")
}

/// The edits for one copy: the item cut, and the reads after the group (to the local's next write) renamed.
fn fold(clean: &[char], hi: usize, c: &Copy) -> Option<Vec<Edit>> {
    let next_write = re(&write_of(&c.local)).search(&clean[..hi], c.after).map_or(hi, |m| m[0].unwrap());
    if re(&write_of(&c.value)).search(&clean[..next_write], c.after).is_some() {
        return None;
    }
    let read = re(&format!(r"(?<![\w.>]){}\b", c.local));
    let mut edits: Vec<Edit> = vec![(c.cut.0, c.cut.1, vec![])];
    let mut at = c.after;
    while let Some(m) = read.search(&clean[..next_write], at) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        edits.push((s, e, cs(&c.value)));
        at = e;
    }
    // A copy whose reads all came before the group is no copy the code needed: still fold it (the item goes).
    Some(edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let (lo, hi) = (part.opening + 1, closing);
    let found = copies(clean, lo, hi);
    // a global written there is a store the program makes, not a copy for the register allocator
    let local = |name: &str| {
        let declared = re(&format!(r"(?<![\w.>])(?!(?:return|goto|extern)\b)[A-Za-z_]\w*[\s*]+{name}\s*[;=,\[]"));
        let outside = re(&format!(r"\bextern\b[^;{{}}]*\b{name}\b"));
        declared.search(&clean[lo..hi], 0).is_some() && outside.search(clean, 0).is_none()
    };
    let found: Vec<Copy> = found.into_iter().filter(|c| local(&c.local)).collect();
    let folds: Vec<Vec<Edit>> = found.iter().filter_map(|c| fold(clean, hi, c)).collect();
    let mut out: Vec<Text> = folds.iter().map(|e| edit(source, e)).collect();
    if folds.len() > 1 {
        let mut all: Vec<Edit> = folds.concat();
        all.sort();
        all.dedup();
        let overlapping = all.windows(2).any(|w| w[1].0 < w[0].1);
        if !overlapping {
            out.insert(0, edit(source, &all));
        }
    }
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|t| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "comma_copy_fold.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    const SRC: &str = "void f(s32 a, s32 x, s32 s3, s32 s4) {\n    s32 e;\n    s32 v;\n\n    v = x * 2;\n    if ((a > 0) || (e = (v != 0), v = s4, e != 0)) {\n        g(v);\n    } else {\n        a = h(v, s3);\n        D_80001000 = D_801BE0CA - v;\n        v = a;\n        g(v);\n    }\n}\n";

    #[test]
    fn drops_the_copy_and_reads_the_value() {
        let k = kids(SRC);
        assert_eq!(k.len(), 1, "{k:#?}");
        assert!(k[0].contains("if ((a > 0) || (e = (v != 0), e != 0)) {\n        g(s4);"), "{}", k[0]);
        assert!(k[0].contains("a = h(s4, s3);\n        D_80001000 = D_801BE0CA - s4;\n        v = a;\n        g(v);"), "{}", k[0]);
        assert!(k[0].contains("    v = x * 2;\n"), "{}", k[0]);
    }

    #[test]
    fn leaves_a_copy_whose_value_changes_before_a_read() {
        let changed = SRC.replace("        a = h(v, s3);\n", "        s4 = 0;\n        a = h(v, s3);\n");
        assert!(kids(&changed).is_empty(), "{:#?}", kids(&changed));
    }
}
