//! m2c's byte and word views of a scalar global (`M2C_FIELD(&g, u8 *, 3)`, `M2C_FIELD(&g, s32 *, 0)`) written as
//! plain reads of the global.
//!
//! A word global stored into a byte array (`buf[0] = g;`) is read by GCC as the low byte of the word, `lbu 3(base)`
//! on a big-endian machine, and m2c reads that back as a byte view `M2C_FIELD(&g, u8 *, 3)`; the same global's
//! `== 0` test becomes `M2C_FIELD(&g, s32 *, 0)`. Compiled as written, each view keeps its own address arithmetic
//! (an `addiu` base and a separate load), so the stretch's registers and order differ. Written as `g` (the store's
//! conversion truncates it, as the game's source did) the code is the target's: eight sites of an N64 game's menu
//! handler (5,820 instructions) took 6,465 points off with this change alone.
//!
//! A view is rewritten only when it is the global's low part: offset plus the view's size equal the global's size
//! (big-endian), or a full-width view at offset 0. A narrower view that is assigned to is left alone (a byte store is
//! not a word store). One child per global, and one with every global's views rewritten.

use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scalar_global_low_view",
    families: &["scalar_global_low_view"],
    needs: &["source", "name"],
    order: 179,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "scalar_global_low_view";

fn size(ty: &str) -> Option<usize> {
    match ty.split_whitespace().collect::<Vec<_>>().join(" ").as_str() {
        "s8" | "u8" | "char" | "unsigned char" | "signed char" => Some(1),
        "s16" | "u16" | "short" | "unsigned short" => Some(2),
        "s32" | "u32" | "int" | "unsigned int" | "M2C_UNK" | "unsigned" => Some(4),
        _ => None,
    }
}

/// Whether the text after a view starts an assignment to it (`=`, `op=`, `++`, `--`), not a comparison.
fn assigned(after: &[char]) -> bool {
    let rest: String = after.iter().take(4).collect::<String>();
    let rest = rest.trim_start();
    if rest.starts_with("++") || rest.starts_with("--") {
        return true;
    }
    let b: Vec<char> = rest.chars().collect();
    match (b.first(), b.get(1)) {
        (Some('='), Some('=')) => false,
        (Some('='), _) => true,
        (Some(c), Some('=')) if "+-*/%&|^".contains(*c) => true,
        (Some('<'), Some('<')) | (Some('>'), Some('>')) => b.get(2) == Some(&'='),
        _ => false,
    }
}

/// The scalar globals the file declares (`extern s32 g;` or `s32 g;` at the start of a line), with their sizes.
fn globals(source: &[char]) -> Vec<(String, usize)> {
    let decl = re_m(r"^(?:extern\s+)?((?:unsigned\s+|signed\s+)?[A-Za-z_]\w*)\s+([A-Za-z_]\w*)\s*;");
    let mut out = vec![];
    for m in finditer(&decl, source, 0, source.len()) {
        let ty: String = group(source, &m, 1).iter().collect();
        let name: String = group(source, &m, 2).iter().collect();
        if matches!(ty.as_str(), "return" | "goto" | "typedef") {
            continue;
        }
        if let Some(n) = size(&ty) {
            if !out.iter().any(|(g, _)| *g == name) {
                out.push((name, n));
            }
        }
    }
    out
}

fn rewrite(source: &[char], only: Option<&str>, known: &[(String, usize)]) -> Option<Vec<char>> {
    let view = re(r"M2C_FIELD\(\s*&\s*([A-Za-z_]\w*)\s*,\s*((?:unsigned\s+|signed\s+)?[A-Za-z_]\w*)\s*\*\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)");
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    for m in finditer(&view, source, 0, source.len()) {
        let g: String = group(source, &m, 1).iter().collect();
        if only.is_some_and(|o| o != g) {
            continue;
        }
        let Some(&(_, gsize)) = known.iter().find(|(n, _)| *n == g) else { continue };
        let ty: String = group(source, &m, 2).iter().collect();
        let Some(vsize) = size(&ty) else { continue };
        let off_text: String = group(source, &m, 3).iter().collect();
        let off = if let Some(h) = off_text.strip_prefix("0x") { usize::from_str_radix(h, 16).ok() } else { off_text.parse().ok() };
        let Some(off) = off else { continue };
        if vsize > gsize || off + vsize != gsize {
            continue;
        }
        let (start, end) = span(&m, 0);
        if vsize < gsize && assigned(&source[end..]) {
            continue;
        }
        edits.push((start, end, cs(&g)));
    }
    if edits.is_empty() {
        return None;
    }
    let mut text = source.to_vec();
    for (start, end, rep) in edits.into_iter().rev() {
        text.splice(start..end, rep);
    }
    Some(text)
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("M2C_FIELD(&") && !src.contains("M2C_FIELD( &") {
        return vec![];
    }
    let known = globals(source);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |text: Vec<char>, out: &mut Vec<(Vec<char>, Vec<char>)>| {
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(FAMILY), text));
        }
    };
    if let Some(all) = rewrite(source, None, &known) {
        push(all, &mut out);
    }
    for (g, _) in &known {
        if let Some(one) = rewrite(source, Some(g), &known) {
            push(one, &mut out);
        }
        if out.len() >= 8 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scalar_global_low_view.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn low_byte_and_word_views_become_the_global() {
        let src = "extern s32 g;\nextern u8 buf[];\nvoid f(void) {\n    buf[0] = M2C_FIELD(&g, u8 *, 3);\n    if (M2C_FIELD(&g, s32 *, 0) == 0) {\n        h();\n    }\n}\n";
        let out = run(src);
        assert!(!out.is_empty());
        assert!(out[0].contains("buf[0] = g;"));
        assert!(out[0].contains("if (g == 0)"));
        assert!(!out[0].contains("M2C_FIELD"));
    }

    #[test]
    fn high_byte_and_narrow_stores_are_kept() {
        let src = "extern s32 g;\nvoid f(void) {\n    x = M2C_FIELD(&g, u8 *, 0);\n    M2C_FIELD(&g, u8 *, 3) = 1;\n}\n";
        assert!(run(src).is_empty());
    }

    #[test]
    fn full_width_store_is_rewritten() {
        let src = "extern s32 g;\nvoid f(void) {\n    M2C_FIELD(&g, u32 *, 0) = 1;\n}\n";
        let out = run(src);
        assert!(out[0].contains("    g = 1;"));
    }
}
