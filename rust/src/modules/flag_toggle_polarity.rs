//! A flag toggle `if (x != 0) { x = 0; } else { x = 1; }` written the other way round,
//! `if (x == 0) { x = 1; } else { x = 0; }` (and back).
//!
//! The two spellings do the same thing, but GCC lays out the `then` arm first: which store sits in the branch's
//! delay slot (`bnel` with the `sw` of 1 in its slot) and which arm jumps over the other follow the test's polarity.
//! m2c writes the `!= 0` form; an N64 game's menu handler (GCC 2.8, 5,820 instructions) had four toggles of two
//! flags written `== 0` first, worth 1,130 points together. `else_if_arm_swap` can swap such arms too, but only the
//! first few `if`/`else` pairs of a function, so in a large function it never reaches them; this family looks only at
//! toggles, offers all of them as one child (each alone moves a few rows, together they are the target's layout), then
//! each one by itself.

use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "flag_toggle_polarity",
    families: &["flag_toggle_polarity"],
    needs: &["source", "name"],
    order: 179,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "flag_toggle_polarity";
const LIMIT: usize = 8;

/// The edits that turn one toggle into its other polarity: the operator and the two stored values.
fn sites(source: &[char]) -> Vec<Vec<(usize, usize, Vec<char>)>> {
    let lv = r"[A-Za-z_][\w.\[\]>-]*";
    let toggle = re(&format!(
        r"if\s*\(\s*({lv})\s*(!=|==)\s*0\s*\)\s*\{{\s*({lv})\s*=\s*([01])\s*;\s*\}}\s*else\s*\{{\s*({lv})\s*=\s*([01])\s*;\s*\}}"
    ));
    let mut out = vec![];
    for m in finditer(&toggle, source, 0, source.len()) {
        let (x, a, b) = (group(source, &m, 1), group(source, &m, 3), group(source, &m, 5));
        if x != a || x != b {
            continue;
        }
        let op: String = group(source, &m, 2).iter().collect();
        let (then_v, else_v) = (group(source, &m, 4)[0], group(source, &m, 6)[0]);
        let wanted = if op == "!=" { ('0', '1') } else { ('1', '0') };
        if (then_v, else_v) != wanted {
            continue;
        }
        let other = if op == "!=" { "==" } else { "!=" };
        let (o0, o1) = span(&m, 2);
        let (t0, t1) = span(&m, 4);
        let (e0, e1) = span(&m, 6);
        out.push(vec![(o0, o1, cs(other)), (t0, t1, vec![else_v]), (e0, e1, vec![then_v])]);
    }
    out
}

fn apply(source: &[char], edits: &[(usize, usize, Vec<char>)]) -> Vec<char> {
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut text = source.to_vec();
    for (start, end, rep) in sorted {
        text.splice(start..end, rep);
    }
    text
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let found = sites(source);
    if found.is_empty() {
        return vec![];
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    if found.len() > 1 {
        let all: Vec<_> = found.iter().flatten().cloned().collect();
        out.push((cs(FAMILY), apply(source, &all)));
    }
    for site in &found {
        if out.len() >= LIMIT {
            break;
        }
        out.push((cs(FAMILY), apply(source, site)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flag_toggle_polarity.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn toggles_flip_together_then_one_by_one() {
        let src = "void f(void) {\n    if (a != 0) {\n        a = 0;\n    } else {\n        a = 1;\n    }\n    if (b != 0) {\n        b = 0;\n    } else {\n        b = 1;\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("if (a == 0) {\n        a = 1;\n    } else {\n        a = 0;\n    }"));
        assert!(out[0].contains("if (b == 0) {\n        b = 1;"));
        assert!(out[1].contains("if (a == 0)") && out[1].contains("if (b != 0)"));
    }

    #[test]
    fn back_to_not_equal_and_other_stores_are_left() {
        assert_eq!(run("void f(void) { if (a == 0) { a = 1; } else { a = 0; } }"),
                   vec!["void f(void) { if (a != 0) { a = 0; } else { a = 1; } }".to_string()]);
        assert!(run("void f(void) { if (a != 0) { b = 0; } else { a = 1; } }").is_empty());
        assert!(run("void f(void) { if (a != 0) { a = 0; } else { a = 2; } }").is_empty());
    }
}
