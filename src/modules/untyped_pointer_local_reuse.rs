//! Rust-only repair: a `void *` local merged into a typed pointer local whose life does not overlap.
//!
//! The target walks two lists in one register. An N64 pool sweep on KMC GCC 2.7.2: 65 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "untyped_pointer_local_reuse",
    families: &["untyped_pointer_local_reuse"],
    needs: &["source", "name"],
    order: 199,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "untyped_pointer_local_reuse";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let mut out: Vec<(Text, Text)> = vec![];
    let typed: Vec<(usize, String)> = re_m(r"^[ \t]+(?!void )[A-Za-z_]\w* \*\s*([A-Za-z_]\w*);")
        .find_all(body)
        .iter()
        .map(|m| (m[1].unwrap(), body[m[2].unwrap()..m[3].unwrap()].iter().collect()))
        .collect();
    let uses = |local: &str, past: usize| -> Vec<(usize, usize)> {
        re(&format!(r"(?<![\w.>]){local}\b")).find_all(body).iter().map(|u| (u[0].unwrap(), u[1].unwrap())).filter(|u| u.0 >= past).collect()
    };
    for d in re_m(r"^[ \t]+void \*\s*([A-Za-z_]\w*);[^\n]*\n").find_all(body) {
        let local: String = body[d[2].unwrap()..d[3].unwrap()].iter().collect();
        let own = uses(&local, d[1].unwrap());
        let (Some(first), Some(last)) = (own.first(), own.last()) else { continue };
        for (declared, other) in &typed {
            let theirs = uses(other, *declared);
            let (Some(start), Some(stop)) = (theirs.first(), theirs.last()) else { continue };
            if !(last.1 <= start.0 || stop.1 <= first.0) {
                continue;
            }
            let mut child = source.to_vec();
            for u in own.iter().rev() {
                child.splice(part.opening + u.0..part.opening + u.1, other.chars());
            }
            child.drain(part.opening + d[0].unwrap()..part.opening + d[1].unwrap());
            out.push((cs(FAMILY), child));
        }
    }
    out.truncate(12);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "untyped_pointer_local_reuse.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_untyped_walk_takes_the_typed_name() {
        let out = variants(&cs("void f(void) {\n    void *a;\n    Node *b;\n\n    a = L;\n    g(a);\n    b = P;\n    h(b);\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(void) {\n    Node *b;\n\n    b = L;\n    g(b);\n    b = P;\n    h(b);\n}\n");
    }
}
