//! Rust-only repair: two values loaded at the end of a block only to be subtracted after it, loaded by the return.
//!
//! m2c's join block loads a tail's operands on one path. An N64 string compare on KMC GCC 2.7.2: 340 -> 20.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "join_loads_into_tail",
    families: &["join_loads_into_tail"],
    needs: &["source", "name"],
    order: 222,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "join_loads_into_tail";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let shape = re_m(r"^([ \t]*)([A-Za-z_]\w*) = (\*[A-Za-z_]\w*);[ \t]*\n[ \t]*([A-Za-z_]\w*) = (\*[A-Za-z_]\w*);[ \t]*\n((?:[ \t]*\}[ \t]*\n)*[ \t]*return )\2 - \4;");
    let Some(m) = shape.search(body, 0) else { return vec![] };
    let group = |k: usize| text(m[2 * k].unwrap(), m[2 * k + 1].unwrap());
    let mut edits = vec![(m[0].unwrap(), m[1].unwrap(), format!("{}{}{} - {};", group(1) + ";\n", group(6), group(3), group(5)))];
    for local in [group(2), group(4)] {
        // a local nothing else reads loses its declaration
        if re(&format!(r"(?<![\w.>]){local}\b")).find_all(body).len() == 3 {
            let declaration = re_m(&format!(r"^[ \t]*[A-Za-z_]\w* {local};[ \t]*\n"));
            edits.extend(declaration.search(body, 0).map(|d| (d[0].unwrap(), d[1].unwrap(), String::new())));
        }
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut child = source.to_vec();
    for (a, b, new) in edits {
        child.splice(part.opening + a..part.opening + b, new.chars());
    }
    vec![(cs(FAMILY), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_loads_into_tail.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_return_loads_them() {
        let out = variants(&cs("s32 f(u8 *p, u8 *q) {\n    u8 a;\n    u8 b;\n\n    if (x) {\n        a = *p;\n        b = *q;\n    }\n    return a - b;\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "s32 f(u8 *p, u8 *q) {\n\n    if (x) {\n        ;\n    }\n    return *p - *q;\n}\n");
    }
}
