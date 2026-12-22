//! Rust-only repair: a `void *` parameter only copied into a typed cursor takes the cursor's type, the copy gone.
//!
//! An N64 string copy on IDO -O1.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "untyped_parameter_takes_cursor_type",
    families: &["untyped_parameter_takes_cursor_type"],
    needs: &["source", "name"],
    order: 235,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "untyped_parameter_takes_cursor_type";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let clean = &part.clean;
    let body = &clean[part.opening..end];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let Some(open) = clean[..part.opening].iter().rposition(|&c| c == '(') else { return vec![] };
    let list: Text = clean[open..part.opening].to_vec();
    let mut out: Vec<(Text, Text)> = vec![];
    for p in re(r"void \*([A-Za-z_]\w*)").find_all(&list) {
        let parameter: String = list[p[2].unwrap()..p[3].unwrap()].iter().collect();
        let Some(copy) = re_m(&format!(r"^[ \t]*([A-Za-z_]\w*) = {parameter};[ \t]*\n")).search(body, 0) else { continue };
        let cursor = text(copy[2].unwrap(), copy[3].unwrap());
        if re(&format!(r"(?<![\w.>]){parameter}\b")).find_all(body).len() != 1 {
            continue;
        }
        let Some(declaration) = re_m(&format!(r"^[ \t]*([A-Za-z_]\w*) \*\s*{cursor};[ \t]*\n")).search(body, 0) else { continue };
        let kind = text(declaration[2].unwrap(), declaration[3].unwrap());
        let mut edits: Vec<(usize, usize, String)> = re(&format!(r"(?<![\w.>]){cursor}\b"))
            .find_all(body)
            .into_iter()
            .filter(|u| u[0].unwrap() >= copy[1].unwrap())
            .map(|u| (u[0].unwrap(), u[1].unwrap(), parameter.clone()))
            .collect();
        edits.push((copy[0].unwrap(), copy[1].unwrap(), String::new()));
        edits.push((declaration[0].unwrap(), declaration[1].unwrap(), String::new()));
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut child = source.to_vec();
        for (a, b, new) in edits {
            child.splice(part.opening + a..part.opening + b, new.chars());
        }
        child.splice(open + p[0].unwrap()..open + p[0].unwrap() + 4, kind.chars());
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "untyped_parameter_takes_cursor_type.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parameter_is_the_cursor() {
        let out = variants(&cs("void f(void *a) {\n    u8 *v;\n\n    v = a;\n    *v = 0;\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(u8 *a) {\n\n    *a = 0;\n}\n");
    }
}
