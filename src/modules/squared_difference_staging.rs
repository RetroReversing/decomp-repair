//! Rust-only repair: `(A - B) * (A - B) + ...` staged as `L = A; L -= B;` through `f32` locals a later block assigns.
//!
//! Those locals are global pseudos, which breaks the local-alloc ties of each float chain. An N64 lighting loop on SN GCC
//! 2.7.2: 115 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "squared_difference_staging",
    families: &["squared_difference_staging"],
    needs: &["source", "name"],
    order: 196,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "squared_difference_staging";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let line = re_m(r"^([ \t]*)([A-Za-z_]\w*) = (\([^\n]*);[ \t]*\n");
    let term = re(r"\A\(([^()\n]+) - ([^()\n]+)\) \* \(\1 - \2\)\Z");
    let floats: Vec<String> = re_m(r"^[ \t]+f32 ([A-Za-z_]\w*(?:, *[A-Za-z_]\w*)*);")
        .find_all(body)
        .iter()
        .flat_map(|m| body[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>().split(',').map(|n| n.trim().to_string()).collect::<Vec<_>>())
        .collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for m in line.find_all(body).iter().take(24) {
        let group = |k: usize| body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
        let (indent, target, sum) = (group(1), group(2), group(3));
        let mut pairs: Vec<(String, String)> = vec![];
        // terms are separated by the `) + (` between two squares
        for piece in sum.split(") + (") {
            // each piece is `A - B) * (A - B`
            let mut text = piece.to_string();
            if text.matches('(').count() < 2 || text.matches(')').count() < 2 {
                if !text.starts_with('(') {
                    text.insert(0, '(');
                }
                if !text.ends_with(')') {
                    text.push(')');
                }
            }
            let t = cs(&text);
            let Some(found) = term.match_at(&t, 0) else {
                pairs.clear();
                break;
            };
            let part_of = |k: usize| t[found[2 * k].unwrap()..found[2 * k + 1].unwrap()].iter().collect::<String>();
            pairs.push((part_of(1), part_of(2)));
        }
        if pairs.len() < 2 {
            continue;
        }
        // locals assigned after this line, first use order; else new ones
        let after = &body[m[1].unwrap()..];
        let mut later: Vec<(usize, String)> = floats
            .iter()
            .filter(|f| **f != target)
            .filter_map(|f| re(&format!(r"(?<![\w.>]){f} = ")).search(after, 0).map(|s| (s[0].unwrap(), f.clone())))
            .collect();
        later.sort();
        let mut choices: Vec<Vec<String>> = vec![];
        if later.len() >= pairs.len() {
            choices.push(later.iter().take(pairs.len()).map(|l| l.1.clone()).collect());
        }
        choices.push((0..pairs.len()).map(|i| format!("delta{i}")).collect());
        for names in choices {
            let mut text = String::new();
            for (n, (a, b)) in names.iter().zip(&pairs) {
                text.push_str(&format!("{indent}{n} = {a};\n{indent}{n} -= {b};\n"));
            }
            let squares: Vec<String> = names.iter().map(|n| format!("{n} * {n}")).collect();
            text.push_str(&format!("{indent}{target} = {};\n", squares.join(" + ")));
            let mut child = source.to_vec();
            child.splice(part.opening + m[0].unwrap()..part.opening + m[1].unwrap(), text.chars());
            if names[0].starts_with("delta") {
                let Some(declarations) = re_m(r"^[ \t]*\n").search(body, 0) else { continue };
                let at = part.opening + declarations[0].unwrap();
                child.splice(at..at, names.iter().flat_map(|n| format!("    f32 {n};\n").chars().collect::<Vec<_>>()));
            }
            out.push((cs(FAMILY), child));
        }
    }
    out.truncate(8);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "squared_difference_staging.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_differences_go_through_later_locals() {
        let src = "void f(void) {\n    f32 d;\n    f32 p;\n    f32 q;\n\n    d = (a->x - px) * (a->x - px) + (a->y - py) * (a->y - py);\n    p = d;\n    q = d;\n}\n";
        let out = variants(&cs(src), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("p = a->x;\n    p -= px;\n    q = a->y;\n    q -= py;\n    d = p * p + q * q;"), "{text}");
    }
}
