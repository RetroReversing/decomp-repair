//! Rust-only repair: every `do { } while (0);` of a function opened in one child, and nothing else changed.
//!
//! A search's fences tune register priorities for the shape it was searching; once another rewrite changes that shape
//! they all have to go at once. `one_shot_unwrap` removes one level per child, each neutral or worse, so no greedy chain
//! opens four levels and then applies the rewrite: a 205-instruction N64 function sat at 90, and its two rules took it
//! to 0 only from the unfenced form. `scaffold_strip` also rewrites other scaffolding in its one child.
use super::{cs, scaffold_strip, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fence_strip",
    families: &["fence_strip"],
    needs: &["source", "name"],
    order: 169,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    scaffold_strip::unfence(source, name).into_iter().map(|x| (cs("fence_strip"), x)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fence_strip.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_fences_open_together() {
        let out = variants(&cs("void f(int x) {\n    do { do { g = x; } while (0); } while (0);\n}\n"), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(!text.contains("while (0)") && text.contains("g = x;"), "{text}");
    }
}
