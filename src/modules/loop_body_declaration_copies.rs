//! loop_body_declaration_copies: a local that only loop bodies use, each setting it before reading it, declared in each
//! of those bodies instead of once for the function.
//!
//! ```text
//! f32 d;                                   for (;;) {
//! ...                                          f32 d;
//! for (;;) {                                   if (i >= n) { break; }
//!     if (i >= n) { break; }        ->         d = next(i);
//!     d = next(i);                             ...
//!     ...                                  }
//! }                                        (the sibling loop the same)
//! ```
//!
//! GCC 2.7.2 moves a loop's leading exit test to the bottom (`expand_end_loop`), and stops looking at the block note a
//! body with a declaration opens with: such a loop keeps its test at the top and ends in a jump back, where the loop
//! without the declaration is entered by a jump to its test. A 1,709-instruction KMC GCC 2.7.2 N64 update with two
//! sibling `for (;;)` loops went 3005 -> 0. The declaration scope sinks move a local into one block and leave loop
//! bodies alone; this needs the proof that every use lies inside loops that write the local first, so no value is
//! carried between iterations or out of a loop. Proposals; the byte judge decides.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_body_declaration_copies",
    families: &["loop_body_declaration_copies"],
    needs: &["source", "name"],
    order: 68,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_body_declaration_copies";
const LIMIT: usize = 6;

type Text = Vec<char>;

fn depth_between(clean: &[char], from: usize, to: usize) -> i64 {
    clean[from..to].iter().fold(0, |n, &c| n + (c == '{') as i64 - (c == '}') as i64)
}

/// The braces of every `for`, `while` and `do` body between `lo` and `hi`, as (open, end).
fn loop_bodies(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut bodies = Vec::new();
    for m in finditer(&re(r"\b(for|while|do)\b"), clean, lo, hi) {
        let (_, mut at) = span(&m, 0);
        if group(clean, &m, 1) != cs("do").as_slice() {
            let Some(paren) = (at..hi).find(|&k| !clean[k].is_whitespace()).filter(|&k| clean[k] == '(') else { continue };
            let Some(after) = close(clean, paren, '(', ')') else { continue };
            at = after;
        }
        let Some(open) = (at..hi).find(|&k| !clean[k].is_whitespace()).filter(|&k| clean[k] == '{') else { continue };
        if let Some(end) = close(clean, open, '{', '}') {
            bodies.push((open, end));
        }
    }
    bodies
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let bodies = loop_bodies(clean, lo, hi);
    if bodies.is_empty() {
        return vec![];
    }
    let declaration = re_m(&format!(r"^([ \t]*)((?:(?:struct|union|const|unsigned|signed)\s+)*{IDENT})\s*(\**)\s*({IDENT})\s*;[ \t]*\n"));
    let mut found: Vec<Text> = Vec::new();
    for d in finditer(&declaration, clean, lo, hi) {
        let (start, end) = span(&d, 0);
        let ty: String = group(clean, &d, 2).iter().collect();
        if depth_between(clean, lo, start) != 0
            || matches!(ty.as_str(), "return" | "goto" | "else" | "case" | "break" | "continue" | "typedef" | "extern")
        {
            continue;
        }
        let var: String = group(clean, &d, 4).iter().collect();
        let v: String = escape(&cs(&var)).iter().collect();
        let mentions: Vec<usize> = finditer(&re(&format!(r"(?<![\w.>]){v}\b")), clean, lo, hi)
            .iter()
            .map(|m| span(m, 0).0)
            .filter(|&at| at < start || at >= end)
            .collect();
        if mentions.is_empty() {
            continue;
        }
        // The outermost loop around each mention whose first mention is an unconditional write of the local.
        let write = re_m(&format!(r"^[ \t]*{v}\s*=(?!=)\s*([^;{{}}]*);"));
        let holds = |body: &(usize, usize)| {
            let Some(&first) = mentions.iter().find(|&&m| m > body.0 && m < body.1) else { return false };
            let line = clean[..first].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            depth_between(clean, body.0 + 1, first) == 0
                && write.match_at(&clean[line..body.1], 0).is_some_and(|w| {
                    let value: Text = clean[line..body.1][w[2].unwrap()..w[3].unwrap()].to_vec();
                    re(&format!(r"(?<![\w.>]){v}\b")).search(&value, 0).is_none()
                })
        };
        let mut chosen: Vec<(usize, usize)> = Vec::new();
        let mut all = true;
        for &m in &mentions {
            if chosen.iter().any(|b| m > b.0 && m < b.1) {
                continue;
            }
            let Some(body) = bodies.iter().filter(|b| m > b.0 && m < b.1 && holds(b)).min_by_key(|b| b.0) else {
                all = false;
                break;
            };
            chosen.push(*body);
        }
        if !all {
            continue;
        }
        let indent: String = group(clean, &d, 1).iter().collect();
        let stars: String = group(clean, &d, 3).iter().collect();
        let mut edits: Vec<Edit> = vec![(start, end, vec![])];
        for body in &chosen {
            let next = clean[body.0 + 1..body.1].iter().position(|&c| !c.is_whitespace()).map_or(body.0 + 1, |p| body.0 + 1 + p);
            let line = clean[..next].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let inner: String = clean[line..next].iter().filter(|c| matches!(c, ' ' | '\t')).collect();
            let inner = if line > body.0 { inner } else { format!("{indent}    ") };
            edits.push((body.0 + 1, body.0 + 1, cs(&format!("\n{inner}{ty} {stars}{var};\n"))));
        }
        found.push(edit(source, &edits));
        if found.len() >= LIMIT {
            break;
        }
    }
    found.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "loop_body_declaration_copies.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 n) {\n    f32 d;\n    s32 i;\n    if (n > 0) {\n        for (;;) {\n            if (i >= n) {\n                break;\n            }\n            d = get(i);\n            if (d > 4.0f) {\n                i++;\n            }\n        }\n    } else {\n        for (;;) {\n            if (i < 0) {\n                break;\n            }\n            d = get(i);\n            if (d > 4.0f) {\n                i--;\n            }\n        }\n    }\n}\n";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn declares_the_local_in_each_loop_body() {
        let got = children(SRC);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].matches("\n            f32 d;\n").count(), 2, "{}", got[0]);
        assert!(!got[0].contains("\n    f32 d;\n"), "{}", got[0]);
    }

    #[test]
    fn leaves_a_value_read_outside_or_carried_round() {
        assert!(children(&SRC.replace("    }\n}\n", "    }\n    put(d);\n}\n")).is_empty());
        assert!(children(&SRC.replace("d = get(i);", "d = d + get(i);")).is_empty());
    }
}
