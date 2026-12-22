//! Rust-only repair: a local caching a float field read, written as the field at every use.
//!
//! The target reloads it after stores to the record's other members. An N64 function on KMC GCC 2.7.2: 515 -> 380.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cached_field_read_inline",
    families: &["cached_field_read_inline"],
    needs: &["source", "name"],
    order: 206,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cached_field_read_inline";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let load = re_m(r"^[ \t]*([A-Za-z_]\w*) = (\(\*\(f32 \*\)\(\(s8 \*\)\w+ \+ \w+\)\));[ \t]*\n");
    // (name, field, edits) of each cached read
    let mut caches: Vec<(String, Vec<(usize, usize, String)>)> = vec![];
    for m in load.find_all(body) {
        let local: String = body[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let field: String = body[m[4].unwrap()..m[5].unwrap()].iter().collect();
        let word = re(&format!(r"(?<![\w.>]){local}\b"));
        let Some(declaration) = re_m(&format!(r"^[ \t]*f32 {local};[^\n]*\n")).search(body, 0) else { continue };
        let uses: Vec<_> = word.find_all(body).into_iter().filter(|u| u[0].unwrap() >= m[1].unwrap()).collect();
        if uses.is_empty() || word.find_all(body).len() != uses.len() + 2 {
            continue;
        }
        let mut edits: Vec<(usize, usize, String)> = uses.iter().map(|u| (u[0].unwrap(), u[1].unwrap(), field.clone())).collect();
        edits.push((m[0].unwrap(), m[1].unwrap(), String::new()));
        edits.push((declaration[0].unwrap(), declaration[1].unwrap(), String::new()));
        caches.push((local, edits));
    }
    let written = |mut edits: Vec<(usize, usize, String)>| {
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut child = source.to_vec();
        for (a, b, new) in edits {
            child.splice(part.opening + a..part.opening + b, new.chars());
        }
        (cs(FAMILY), child)
    };
    let mut out: Vec<(Text, Text)> = vec![];
    if caches.len() > 1 {
        out.push(written(caches.iter().flat_map(|c| c.1.clone()).collect()));
    }
    // each alone, and pairs of the same field's caches
    for c in caches.iter().take(8) {
        out.push(written(c.1.clone()));
    }
    for (i, a) in caches.iter().take(8).enumerate() {
        for b in caches.iter().take(8).skip(i + 1) {
            out.push(written(a.1.iter().chain(&b.1).cloned().collect()));
        }
    }
    out.truncate(40);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cached_field_read_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_is_read_where_it_is_used() {
        let out = variants(&cs("void f(void *a) {\n    f32 t;\n\n    t = (*(f32 *)((s8 *)a + 0x10));\n    g(t);\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(void *a) {\n\n    g((*(f32 *)((s8 *)a + 0x10)));\n}\n");
    }
}
