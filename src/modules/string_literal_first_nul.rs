//! Rust-only repair: a string literal that runs past its terminator into the strings pooled after it, cut at its first
//! `\0`.
//!
//! m2c reads a symbol's bytes up to the next named symbol, so an unnamed stretch of .rodata gives one literal holding
//! several functions' strings; the judge then finds the data differing although every instruction matches (a
//! 130-instruction N64 function, 1 -> 0). A rule cannot say it: its sites see literals blanked.
use super::csource::hidden;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "string_literal_first_nul";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 165,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// Where the first `\0` escape of the literal stands, when text other than more `\0` follows it.
fn cut(literal: &[char]) -> Option<usize> {
    let end = literal.len().checked_sub(1)?;
    let mut i = 1;
    while i < end {
        if literal[i] != '\\' {
            i += 1;
            continue;
        }
        let zero = literal.get(i + 1) == Some(&'0') && !literal.get(i + 2).is_some_and(|c| ('0'..='7').contains(c));
        if zero {
            let mut rest = i;
            while rest + 1 < end && literal[rest] == '\\' && literal[rest + 1] == '0' {
                rest += 2;
            }
            return (rest < end).then_some(i);
        }
        i += 2;
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let edits: Vec<Edit> = hidden(source)
        .into_iter()
        .filter(|h| !h.comment && h.start > part.opening && h.end <= part.end && source[h.start] == '"')
        .filter_map(|h| cut(&source[h.start..h.end]).map(|at| (h.start + at, h.end - 1, vec![])))
        .collect();
    if edits.is_empty() {
        return vec![];
    }
    let mut out = vec![(cs(FAMILY), edit(source, &edits))];
    if edits.len() > 1 {
        out.extend(edits.iter().take(6).map(|one| (cs(FAMILY), edit(source, std::slice::from_ref(one)))));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "string_literal_first_nul.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_literal_ends_at_its_terminator() {
        let out = variants(&cs("void f(void) {\n    g(\"A\\0B\\0\", \"ok\\0\", \"\\012\");\n}\n"), &cs("f"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(void) {\n    g(\"A\", \"ok\\0\", \"\\012\");\n}\n");
    }
}
