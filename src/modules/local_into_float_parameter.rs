//! Rust-only repair: an `f32` local merged into a float parameter.
//!
//! A loop's next value lives in the call-saved register the parameter came in on: the source reused the parameter once it
//! was dead. An N64 function on SN GCC 2.7.2: 55 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "local_into_float_parameter",
    families: &["local_into_float_parameter"],
    needs: &["source", "name"],
    order: 195,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "local_into_float_parameter";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let clean = &part.clean;
    let body = &clean[part.opening..end];
    // the parameter list right before the body
    let Some(open) = clean[..part.opening].iter().rposition(|&c| c == '(') else { return vec![] };
    let list: String = clean[open..part.opening].iter().collect();
    let parameters: Vec<String> = list
        .trim_end_matches([')', ' ', '\n', '{'])
        .trim_start_matches('(')
        .split(',')
        .filter_map(|p| p.trim().strip_prefix("f32 ").map(|n| n.trim().to_string()))
        .filter(|n| n.chars().all(|c| c.is_alphanumeric() || c == '_'))
        .collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for d in re_m(r"^[ \t]+f32 ([A-Za-z_]\w*);[ \t]*\n").find_all(body) {
        let local: String = body[d[2].unwrap()..d[3].unwrap()].iter().collect();
        let word = re(&format!(r"(?<![\w.>]){local}\b"));
        let uses: Vec<_> = word.find_all(body).into_iter().filter(|u| u[0].unwrap() >= d[1].unwrap()).collect();
        if uses.is_empty() {
            continue;
        }
        for parameter in &parameters {
            // not while the local's own range reads the parameter
            let (first, last) = (uses[0][0].unwrap(), uses[uses.len() - 1][1].unwrap());
            if !re(&format!(r"(?<![\w.>]){parameter}\b")).find_all(&body[first..last]).is_empty() {
                continue;
            }
            let mut child = source.to_vec();
            for u in uses.iter().rev() {
                child.splice(part.opening + u[0].unwrap()..part.opening + u[1].unwrap(), parameter.chars());
            }
            child.drain(part.opening + d[0].unwrap()..part.opening + d[1].unwrap());
            out.push((cs(FAMILY), child));
        }
    }
    out.truncate(40);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_into_float_parameter.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parameter_takes_the_value() {
        let out = variants(&cs("void f(f32 a, f32 b) {\n    f32 next;\n\n    g(b - a);\n    next = a + 1.0f;\n    g(next);\n}\n"), &cs("f"));
        assert!(out.iter().any(|(_, t)| t.iter().collect::<String>().contains("b = a + 1.0f;\n    g(b);")), "{}", out.len());
    }
}
