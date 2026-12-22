//! Rust-only repair: every `p[i]` and `&p[i]` of one byte-pointer local written `*(u8 *)(i + (s32) p)` at once.
//!
//! cc1's pointer arithmetic puts the pointer operand first, so the target's `addu index, base` needs integer addition.
//! `byte_pointer_sum_int_first` rewrites the cast form only; a 147-instruction N64 command interpreter (KMC GCC 2.7.2)
//! needed all subscripts of its `u8 *base` together (27 -> 2; one alone did not improve).
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_subscript_int_first",
    families: &["byte_subscript_int_first"],
    needs: &["source", "name"],
    order: 174,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_subscript_int_first";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let mut out = vec![];
    for decl in re_m(r"^[ \t]*(u8|s8|char)\s*\*\s*([A-Za-z_]\w*)\s*;").find_all(body).iter().take(6) {
        let kind: String = body[decl[2].unwrap()..decl[3].unwrap()].iter().collect();
        let local: String = body[decl[4].unwrap()..decl[5].unwrap()].iter().collect();
        // `&p[i]` or `p[i]`, the index free of brackets and side effects, not itself subscripted further
        let use_re = re(&format!(r"(&\s*)?(?<![\w.>]){local}\[([^\[\]\n=]+)\](?![\[.]|->)"));
        let mut edits = vec![];
        for m in use_re.find_all(body) {
            let index: String = body[m[4].unwrap()..m[5].unwrap()].iter().collect();
            if index.contains("++") || index.contains("--") || index.trim().chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let index = if index.trim().chars().all(|c| c.is_alphanumeric() || c == '_') { index.trim().to_string() } else { format!("({})", index.trim()) };
            let sum = format!("({kind} *)({index} + (s32) {local})");
            let written = if m[2].is_some() { sum } else { format!("*{sum}") };
            edits.push((part.opening + m[0].unwrap(), part.opening + m[1].unwrap(), written));
        }
        if edits.len() < 2 {
            continue;
        }
        let mut text = source.to_vec();
        for (a, b, t) in edits.iter().rev() {
            text.splice(*a..*b, t.chars());
        }
        out.push((cs(FAMILY), text));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_subscript_int_first.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_subscript_of_the_local_changes_together() {
        let out = variants(&cs("void f(s32 i) {\n    u8 *base;\n\n    g(base[i]);\n    h(&base[i]);\n}\n"), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("g(*(u8 *)(i + (s32) base));") && text.contains("h((u8 *)(i + (s32) base));"), "{text}");
    }
}
