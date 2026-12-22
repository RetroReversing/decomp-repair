//! Rust-only repair: an arm's pointer copy `q = p + K` renamed to the parameter, which only the other arms read.
//!
//! An N64 string skipper on KMC GCC 2.7.2.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_copy_into_parameter",
    families: &["arm_copy_into_parameter"],
    needs: &["source", "name"],
    order: 205,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_copy_into_parameter";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let mut out: Vec<(Text, Text)> = vec![];
    for m in re_m(r"^[ \t]*([A-Za-z_]\w*) = ([A-Za-z_]\w*) \+ (0x[0-9A-Fa-f]+|\d+);[ \t]*\n").find_all(body) {
        let (copy, parameter, step) = (text(m[2].unwrap(), m[3].unwrap()), text(m[4].unwrap(), m[5].unwrap()), text(m[6].unwrap(), m[7].unwrap()));
        let Some(declaration) = re_m(&format!(r"^[ \t]*[A-Za-z_]\w* \*\s*{copy};[^\n]*\n")).search(body, 0) else { continue };
        let word = re(&format!(r"(?<![\w.>]){copy}\b"));
        let uses: Vec<_> = word.find_all(body).into_iter().filter(|u| u[0].unwrap() >= declaration[1].unwrap()).collect();
        // the parameter is not read while the copy lives
        let (Some(first), Some(last)) = (uses.first(), uses.last()) else { continue };
        let span = text(first[0].unwrap(), last[1].unwrap());
        let others = re(&format!(r"(?<![\w.>]){parameter}\b")).find_all(&cs(&span)).len();
        if others != 1 {
            continue;
        }
        let mut edits: Vec<(usize, usize, String)> = uses.iter().skip(1).map(|u| (u[0].unwrap(), u[1].unwrap(), parameter.clone())).collect();
        edits.push((first[0].unwrap(), m[1].unwrap() - 1, format!("{parameter} += {step};")));
        edits.push((declaration[0].unwrap(), declaration[1].unwrap(), String::new()));
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut child = source.to_vec();
        for (a, b, new) in edits {
            child.splice(part.opening + a..part.opening + b, new.chars());
        }
        out.push((cs(FAMILY), child));
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_copy_into_parameter.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parameter_steps() {
        let out = variants(&cs("void f(u8 *a) {\n    u8 *q;\n\n    if (x) {\n        q = a + 1;\n        g(*q);\n    } else {\n        g(a);\n    }\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(u8 *a) {\n\n    if (x) {\n        a += 1;\n        g(*a);\n    } else {\n        g(a);\n    }\n}\n");
    }
}
