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

/// Whether the parameter is named again once the walk is over, outside the walk's sibling `else` arms: it would then
/// hold the walked address (an appender that wrote `*dst++` after copying the old string wrote past it).
fn read_after(body: &[char], from: usize, parameter: &str) -> bool {
    let word = re(&format!(r"(?<![\w.>]){parameter}\b"));
    let otherwise = re(r"\s*else\b");
    let mut rest = body.to_vec();
    let mut depth = 0;
    let mut at = from;
    while at < rest.len() {
        match rest[at] {
            '{' => depth += 1,
            '}' if depth > 0 => depth -= 1,
            // the copy's arm (or a block around it) ends: blank the arms that run instead of it
            '}' => {
                let mut end = at + 1;
                while let Some(m) = otherwise.match_at(&rest[end..], 0) {
                    let Some(open) = rest[end + m[1].unwrap()..].iter().position(|&c| c == '{') else { break };
                    let mut level = 0;
                    let mut close = end + m[1].unwrap() + open;
                    while close < rest.len() {
                        match rest[close] {
                            '{' => level += 1,
                            '}' => level -= 1,
                            _ => {}
                        }
                        if level == 0 && rest[close] == '}' {
                            break;
                        }
                        close += 1;
                    }
                    let stop = (close + 1).min(rest.len());
                    rest[end..stop].iter_mut().for_each(|c| *c = ' ');
                    end = stop;
                }
            }
            _ => {}
        }
        at += 1;
    }
    !word.find_all(&rest[from..]).is_empty()
}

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
        if others != 1 || read_after(body, last[1].unwrap(), &parameter) {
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
    fn a_parameter_read_after_the_walk_keeps_its_copy() {
        let source = "void f(u8 *a) {\n    u8 *q;\n\n    if (x) {\n        q = a + 1;\n        g(*q);\n        *a = 0;\n    }\n}\n";
        assert!(variants(&cs(source), &cs("f")).is_empty());
        let after = "void f(u8 *a) {\n    u8 *q;\n\n    if (x) {\n        q = a + 1;\n        g(*q);\n    }\n    g(a);\n}\n";
        assert!(variants(&cs(after), &cs("f")).is_empty());
    }

    #[test]
    fn the_parameter_steps() {
        let out = variants(&cs("void f(u8 *a) {\n    u8 *q;\n\n    if (x) {\n        q = a + 1;\n        g(*q);\n    } else {\n        g(a);\n    }\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(u8 *a) {\n\n    if (x) {\n        a += 1;\n        g(*a);\n    } else {\n        g(a);\n    }\n}\n");
    }
}
