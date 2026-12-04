//! Rust-only repair: a stepped byte local `s8 v = E - 1; if (v == K) { v--; }` written as the load and the step the
//! game had: `s8 v = E; v--; if (v == K) { v--; }` (and the same with `+ 1` and `++`).
//!
//! With the step folded into the initializer CSE sees `v - 1` as `E - 2` and the skip arm reloads `E`
//! (`addiu $a0, $a1, -2` in a `beql` slot); with the step written apart the local keeps `E` and the stepped value
//! gets a register of its own (`addiu $a1, $a0, -1`, then `move $a0, $a1` in a `bne` slot). In a 5,800-instruction
//! N64 menu handler (SN GCC 2.8.1) the decrement inside a table-stepping macro took the judge from 6895 to 6330.
//!
//! The declaration may sit in the function or in a `#define` body (a macro the function expands); it must be
//! followed, in the same run of text, by `if (v == ...)` whose arm steps `v` the same way. One child per declaration.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "step_initializer_split",
    families: &["step_initializer_split"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "step_initializer_split";

fn text(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    // The function must be there; the declaration may be in it or in a macro above it.
    if view(source, name).is_none() {
        return vec![];
    }
    let clean = blank(source);
    let shape = re(r"\b((?:s8|u8|s16|u16|s32|u32|char|short|int)\s+)([A-Za-z_]\w*)\s*=\s*([^;=]+?)\s*([-+])\s*1\s*;");
    let mut out = vec![];
    for m in finditer(&shape, &clean, 0, clean.len()) {
        let local = text(group(&clean, &m, 2));
        let sign = text(group(&clean, &m, 4));
        let step = if sign == "-" { "--" } else { "++" };
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        // The test and the arm's step must follow within the next 200 characters.
        let window_end = (end + 200).min(clean.len());
        let follow = re(&format!(
            r"\bif\s*\(\s*{local}\s*==\s*[^)]+\)\s*\{{?\s*{local}\s*(?:{}|{}=\s*1)",
            regex_escape(step),
            regex_escape(&sign)
        ));
        if follow.search(&clean[..window_end], end).is_none() {
            continue;
        }
        let kind = text(group(source, &m, 1));
        let initial = text(group(source, &m, 3));
        let replacement = format!("{kind}{local} = {}; {local}{step};", initial.trim());
        let edits: Vec<Edit> = vec![(start, end, cs(&replacement))];
        let child = edit(source, &edits);
        if child != source {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

fn regex_escape(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() { c.to_string() } else { format!("\\{c}") }).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "step_initializer_split.variants" => {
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
    fn splits_the_step_in_a_macro_and_in_the_body() {
        let source = "#define DEC(t) { \\\n    u8 *p_ = &t; \\\n    s8 v_ = *p_ - 1; \\\n    if (v_ == 4) { v_--; } \\\n    *p_ = v_; }\nvoid f(void) {\n    s8 w = x + 1;\n    if (w == 4) { w++; }\n    DEC(y)\n}\n";
        let out = texts(source);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("    s8 v_ = *p_; v_--; \\\n"));
        assert!(out[1].contains("    s8 w = x; w++;\n"));
    }

    #[test]
    fn needs_the_stepping_test() {
        assert!(texts("void f(void) {\n    s8 w = x - 1;\n    g(w);\n}\n").is_empty());
    }
}
