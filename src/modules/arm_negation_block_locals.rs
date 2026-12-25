//! Rust-only repair: an arm's `x = -x;` negations written as new block-scoped locals, all of an arm together.
//!
//! ```text
//! if (c) {                     if (c) {
//!     h = -half;                   f32 h_neg = -half;
//!     f(w, h);              ->     f(w, h_neg);
//!     w = -w;                      {
//!     f(w, h);                     f32 w_neg = -w;
//! }                                f(w_neg, h_neg); } }
//! ```
//!
//! m2c stores a negation back into the parameter or function-wide local whose register it saw. A local declared in
//! the arm is allocated by KMC GCC's local-alloc before the function-wide ones, which moves the saved float
//! registers: in an N64 racing game this took a 153-instruction quad initialiser from 210 to 0, where one of the two
//! statements alone scored 479 and the other changed nothing. So the first child takes every such statement of
//! every arm, and the next ones one arm each (`LIMIT` in all).
//!
//! A statement qualifies when both names are scalar locals or parameters whose address is never taken, and the one
//! it sets is not named after the arm and not written again in it.
use super::arm_flow_kit::{has_label, line_indent, matching, skip_ws, unit_end, units};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "arm_negation_block_locals";
const LIMIT: usize = 5;
const TYPES: &str = r"(?:unsigned\s+|signed\s+)?(?:f32|f64|float|double|int|short|char|long|s8|s16|s32|u8|u16|u32)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// The scalar type `name` is declared with, as a local or a parameter in `clean[lo..hi]`.
fn scalar_type(clean: &[char], lo: usize, hi: usize, name: &str) -> Option<String> {
    let decl = re(&format!(r"(?<![\w*])({TYPES})\s+{name}\s*(?=[;,)])"));
    let m = finditer(&decl, clean, lo, hi).into_iter().next()?;
    Some(group(clean, &m, 1).iter().collect())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    // the parameter list sits before the body
    let head = (0..part.opening).rev().find(|&i| matches!(clean[i], ';' | '}' | '#')).map_or(0, |i| i + 1);
    let negation = re(r"^([A-Za-z_]\w*)\s*=\s*-\s*([A-Za-z_]\w*)\s*;$");
    let mut arms: Vec<Vec<Edit>> = vec![];
    for m in finditer(&re(r"(?<![\w.])(?:if\s*\(|else(?=\s*\{))"), clean, lo, hi) {
        let start = m[0].unwrap();
        let open = if clean[start] == 'i' {
            let Some(cond) = matching(clean, skip_ws(clean, start + 2)) else { continue };
            skip_ws(clean, cond + 1)
        } else {
            skip_ws(clean, start + 4)
        };
        if clean.get(open) != Some(&'{') {
            continue;
        }
        let Some(close) = matching(clean, open) else { continue };
        let Some(list) = units(clean, open + 1, close) else { continue };
        if has_label(clean, open + 1, close) {
            continue;
        }
        // what runs after this arm: a sibling `else` does not
        let after = if clean[start] == 'i' { unit_end(clean, start).unwrap_or(close) } else { close };
        let mut edits: Vec<Edit> = vec![];
        let mut taken: Vec<String> = vec![];
        let mut opened = 0;
        // where each new name starts to stand for the old one
        let mut renames: Vec<(String, String, usize)> = vec![];
        let declaration = re(r"^(?!return\b|goto\b)[A-Za-z_]\w*[ \t*]+[A-Za-z_]");
        let mut statements = false;
        for &(a, b) in &list {
            let text = &clean[a..b];
            let Some(found) = negation.search(text, 0) else {
                statements |= declaration.search(text, 0).is_none();
                continue;
            };
            let set: String = group(text, &found, 1).iter().collect();
            let read: String = group(text, &found, 2).iter().collect();
            let usable = |n: &str| {
                scalar_type(clean, head, hi, n).is_some()
                    && re(&format!(r"(?<![\w)\]&])&\s*{n}\b")).search(&clean[lo..hi], 0).is_none()
            };
            if taken.contains(&set) || !usable(&set) || !usable(&read) {
                statements = true;
                continue;
            }
            let word = re(&format!(r"(?<![\w.>]){set}\b"));
            let written = re(&format!(r"(?<![\w.>]){set}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{set}\b|\b{set}\s*(?:\+\+|--)"));
            if word.search(&clean[after..hi], 0).is_some() || written.search(&clean[b..close], 0).is_some() {
                statements = true;
                continue;
            }
            let mut fresh = format!("{set}_neg");
            while re(&format!(r"\b{fresh}\b")).search(clean, 0).is_some() {
                fresh.push('_');
            }
            let kind = scalar_type(clean, head, hi, &set).unwrap_or_default();
            let source_name = renames.iter().find(|r| r.0 == read).map_or(read.clone(), |r| r.1.clone());
            let mut text = format!("{kind} {fresh} = -{source_name};");
            // C89 declares at the head of a block
            if statements {
                let indent: String = line_indent(source, a).into_iter().collect();
                text = format!("{{\n{indent}{text}");
                opened += 1;
                statements = false;
            }
            edits.push((a, b, cs(&text)));
            taken.push(set.clone());
            renames.push((set, fresh, b));
        }
        if renames.is_empty() {
            continue;
        }
        for (old, new, from) in &renames {
            for u in finditer(&re(&format!(r"(?<![\w.>]){old}\b")), clean, *from, close) {
                let at = u[0].unwrap();
                if !edits.iter().any(|e| at >= e.0 && at < e.1) {
                    edits.push((at, at + old.chars().count(), cs(new)));
                }
            }
        }
        if opened > 0 {
            let end = super::arm_flow_kit::trim_end_at(source, close);
            let indent: String = line_indent(source, list[list.len() - 1].0).into_iter().collect();
            edits.push((end, end, cs(&format!("\n{indent}{}", "}".repeat(opened)))));
        }
        arms.push(edits);
    }
    // an arm inside another one edits the same text: keep the outer arm
    let mut apart: Vec<Vec<Edit>> = vec![];
    for arm in arms {
        if !apart.iter().flatten().any(|a: &Edit| arm.iter().any(|b| a.0 < b.1 && b.0 < a.1)) {
            apart.push(arm);
        }
    }
    let mut sets: Vec<Vec<Edit>> = vec![];
    if apart.len() > 1 {
        sets.push(apart.iter().flatten().cloned().collect());
    }
    sets.extend(apart);
    sets.into_iter().take(LIMIT).map(|e| (cs(FAMILY), edit(source, &e))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_negation_block_locals.variants" => {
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

    #[test]
    fn gives_both_negations_of_an_arm_their_own_locals() {
        let source = "void f(f32 w, f32 half, int k) {\n    f32 h;\n    if (k) {\n        h = -half;\n        g(w, h);\n        w = -w;\n        g(w, h);\n    }\n}\n";
        assert_eq!(
            texts(source),
            vec!["void f(f32 w, f32 half, int k) {\n    f32 h;\n    if (k) {\n        f32 h_neg = -half;\n        g(w, h_neg);\n        {\n        f32 w_neg = -w;\n        g(w_neg, h_neg);\n        }\n    }\n}\n"]
        );
    }

    #[test]
    fn a_read_in_the_sibling_arm_does_not_count() {
        let source = "void f(f32 h, int k) {\n    if (k) {\n        h = -h;\n        g(h);\n    } else {\n        g(h);\n    }\n}\n";
        assert_eq!(texts(source).len(), 1);
    }

    #[test]
    fn leaves_values_read_after_the_arm() {
        assert!(texts("void f(f32 w, int k) {\n    if (k) {\n        w = -w;\n        g(w);\n    }\n    g(w);\n}\n").is_empty());
        assert!(texts("void f(f32 w, int k) {\n    if (k) {\n        w = -w;\n        w += 1.0f;\n    }\n}\n").is_empty());
    }
}
