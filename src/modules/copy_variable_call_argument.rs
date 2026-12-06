//! Rust-only repair: a call argument read from the variable that was copied from it, instead of the original.
//!
//! m2c copies a value into a second variable (`var_s1 = temp_v0_2;`) and keeps naming the first (`func(temp_v0_2, ...)`)
//! in the calls after it. The game passed the copy (`func(var_s1, ...)`): the register allocator then ties the call
//! argument to the variable that lives across the call, and the `move $a0, $v0` is no longer scheduled one slot early.
//! Case: an N64 object-spawn function (IDO 7.1 -O2) went from 60 to 0 by naming the copy in one call.
//!
//! For each statement `A = B;` of two plain variables, each later call argument that is exactly `B` (before `A` or `B` is
//! assigned again) gives one child that names `A` there. At most `LIMIT` children.
use super::aero_text::{match_close, split_top, text, trim_span};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "copy_variable_call_argument",
    families: &["copy_variable_call_argument"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "copy_variable_call_argument";
const LIMIT: usize = 8;
const NOT_CALLS: [&str; 8] = ["if", "while", "switch", "for", "return", "sizeof", "M2C_FIELD", "M2C_BITWISE"];

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    let copy = re(r"([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*;");
    for c in finditer(&copy, clean, part.opening, part.end) {
        let before = clean[..c[0].unwrap()].iter().rposition(|x| !x.is_whitespace()).map(|p| clean[p]);
        if !matches!(before, Some(';' | '{' | '}')) {
            continue;
        }
        let (a, b) = (text(clean, c[2].unwrap(), c[3].unwrap()), text(clean, c[4].unwrap(), c[5].unwrap()));
        if a == b {
            continue;
        }
        // until either is assigned again
        let reassigned = re(&format!(r"\b(?:{a}|{b})\s*(?:[-+*/|&^]|<<|>>)?=[^=]"));
        let stop = finditer(&reassigned, clean, c[1].unwrap(), part.end).first().map_or(part.end, |m| m[0].unwrap());
        for call in finditer(&re(r"\b([A-Za-z_]\w*)\s*\("), clean, c[1].unwrap(), stop) {
            if NOT_CALLS.contains(&text(clean, call[2].unwrap(), call[3].unwrap()).as_str()) {
                continue;
            }
            let open = call[1].unwrap() - 1;
            let Some(close) = match_close(clean, open) else { continue };
            for (s, e) in split_top(clean, open + 1, close, ",") {
                let (s, e) = trim_span(clean, s, e);
                if text(clean, s, e) == b && out.len() < LIMIT {
                    out.push((cs(FAMILY), edit(source, &[(s, e, cs(&a))])));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "copy_variable_call_argument.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_names_the_copy() {
        let src = cs("void f(s32 x) {\n    void *a;\n    void *b;\n    b = a;\n    if (a != NULL) {\n        g(a, x);\n    }\n}\n");
        let r = variants(&src, &cs("f"));
        assert_eq!(r.len(), 1);
        assert!(r[0].1.iter().collect::<String>().contains("g(b, x);"));
    }

    #[test]
    fn a_reassigned_copy_stops_the_search() {
        let src = cs("void f(s32 x) {\n    void *a;\n    void *b;\n    b = a;\n    b = h();\n    g(a, x);\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
