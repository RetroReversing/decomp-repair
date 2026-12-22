//! Rust-only repair: a search loop's index read through a copy taken at the test, the copy passed on after the loop.
//!
//! `while (t[k].x != 0) ...; f(k);` was `t[kk = k]` and `f(kk)`: the target extends the narrow index once per test.
//! An N64 function on SN GCC 2.7.2: 790 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "search_index_head_copy",
    families: &["search_index_head_copy"],
    needs: &["source", "name"],
    order: 191,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "search_index_head_copy";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let Some(declarations) = re_m(r"^[ \t]*\n").search(body, 0) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    for m in re_m(r"^([ \t]*)while \([^\n;]*\[([A-Za-z_]\w*)\][^\n;]*\) \{[ \t]*\n").find_all(body).iter().take(6) {
        let group = |k: usize| body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
        let (indent, index) = (group(1), group(2));
        // the first line past the loop that mentions the index
        let Some(close) = re_m(&format!(r"^{indent}\}}[ \t]*\n")).search(body, m[1].unwrap()) else { continue };
        let next_end = body[close[1].unwrap()..].iter().position(|&c| c == '\n').map_or(body.len(), |p| close[1].unwrap() + p);
        let word = re(&format!(r"(?<![\w.>]){index}\b"));
        let after = close[1].unwrap();
        let uses = word.find_all(&body[after..next_end]);
        if uses.is_empty() {
            continue;
        }
        let mut child = source.to_vec();
        for u in uses.iter().rev() {
            child.splice(part.opening + after + u[0].unwrap()..part.opening + after + u[1].unwrap(), "copy".chars());
        }
        child.splice(part.opening + m[4].unwrap()..part.opening + m[5].unwrap(), format!("copy = {index}").chars());
        let at = part.opening + declarations[0].unwrap();
        child.splice(at..at, "    s32 copy;\n".chars());
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "search_index_head_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_reaches_the_call() {
        let out = variants(&cs("void f(void) {\n    s16 k;\n\n    while (p->t[k].x != 0) {\n        k++;\n    }\n    g(p, k);\n}\n"), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("s32 copy;") && text.contains("p->t[copy = k].x != 0") && text.contains("g(p, copy);"), "{text}");
    }
}
