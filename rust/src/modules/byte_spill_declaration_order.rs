//! byte_spill_declaration_order: a byte-sized local (`u8 again;`) declared in another place among the function's
//! top-level scalar and pointer locals, one swap with an earlier or later declaration per child.
//!
//! reload gives spilled pseudos their stack slots in register-number order, and a local's pseudo is numbered when
//! its declaration is expanded, so the declaration order is the slot order (hypothesis from reload.c's spill loop,
//! measured below). `spill_declaration_order` swaps word and halfword locals only, so a spilled `u8` flag kept its
//! slot: on a KMC GCC 2.7.2 -O1 collision sweep (884 instructions, five spilled values) the flag sat at 0x77 and a
//! pointer at 0x6C where the target has 0x6F and 0x74; exchanging the flag's declaration with the pointer's took
//! the last nine `s` rows away (9 -> 0).
use super::{cs, RustRepairMeta};

const FAMILY: &str = "byte_spill_declaration_order";
const LIMIT: usize = 48;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 158,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const BYTE_TYPES: &[&str] = &["u8", "s8", "char", "unsigned char", "signed char", "UNK_TYPE1"];
const WORD_TYPES: &[&str] = &[
    "s32", "u32", "int", "unsigned int", "unsigned", "s16", "u16", "short", "unsigned short", "f32", "float",
];

/// One `TYPE name;` declaration line: (line start, line end incl. newline, is byte-sized).
fn declaration(line: &str) -> Option<bool> {
    let t = line.trim();
    let body = t.strip_suffix(';')?;
    if body.contains(['=', ',', '[', '(', '{', '}']) || body.starts_with("return") || body.starts_with("static") || body.contains("volatile") {
        return None;
    }
    let (ty, name) = body.rsplit_once(|c: char| c == ' ' || c == '*')?;
    let name = name.trim();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || name.chars().next()?.is_ascii_digit() {
        return None;
    }
    let ty = ty.trim();
    if body.contains('*') {
        return Some(false);
    }
    if BYTE_TYPES.contains(&ty) {
        return Some(true);
    }
    if WORD_TYPES.contains(&ty) {
        return Some(false);
    }
    // a typedef'd pointer or record is left alone
    None
}

/// `(family, child)`: each byte local's declaration exchanged with each other scalar or pointer declaration of the
/// function's opening block, nearest first, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some(head) = text.find(&format!("{name}(")) else { return vec![] };
    let Some(open) = text[head..].find('{').map(|p| p + head) else { return vec![] };
    // the declaration block: lines after `{` up to the first line that is not a declaration or blank
    let mut lines: Vec<(usize, usize, Option<bool>)> = vec![];
    let mut at = text[open..].find('\n').map_or(text.len(), |p| open + p + 1);
    while at < text.len() {
        let end = text[at..].find('\n').map_or(text.len(), |p| at + p + 1);
        let line = &text[at..end];
        if line.trim().is_empty() {
            at = end;
            continue;
        }
        let t = line.trim();
        let is_decl = t.ends_with(';') && !t.contains('=') && !t.contains('(') && t.split_whitespace().count() >= 2;
        if !is_decl {
            break;
        }
        lines.push((at, end, declaration(line)));
        at = end;
    }
    let found: Vec<(usize, usize, bool)> = lines.into_iter().filter_map(|(a, b, k)| k.map(|k| (a, b, k))).collect();
    let mut pairs: Vec<(usize, usize)> = vec![];
    for i in 0..found.len() {
        for j in i + 1..found.len() {
            if found[i].2 || found[j].2 {
                pairs.push((i, j));
            }
        }
    }
    pairs.sort_by_key(|&(i, j)| (j - i, i));
    let mut out = vec![];
    for (i, j) in pairs.into_iter().take(LIMIT) {
        let (a0, a1, _) = found[i];
        let (b0, b1, _) = found[j];
        let child = format!("{}{}{}{}{}", &text[..a0], &text[b0..b1], &text[a1..b0], &text[a0..a1], &text[b1..]);
        out.push((cs(FAMILY), cs(&child)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_spill_declaration_order.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn swaps_a_byte_local_with_a_pointer() {
        let src = "void f(void) {\n    s32 i;\n    Mesh *mesh;\n    u8 inBox;\n    u8 again;\n\n    g();\n}\n";
        let out = one(src);
        assert!(out.contains(&"void f(void) {\n    s32 i;\n    u8 again;\n    u8 inBox;\n    Mesh *mesh;\n\n    g();\n}\n".to_string()));
        // word-with-word swaps are spill_declaration_order's
        assert!(!out.contains(&"void f(void) {\n    Mesh *mesh;\n    s32 i;\n    u8 inBox;\n    u8 again;\n\n    g();\n}\n".to_string()));
    }

    #[test]
    fn needs_a_byte_local() {
        assert!(one("void f(void) {\n    s32 i;\n    Mesh *mesh;\n    g();\n}\n").is_empty());
        assert!(one("void f(void) {\n    u8 a = 1;\n    s32 i;\n}\n").is_empty());
    }
}
