//! Lower an indexed byte-record view to a scaled address. On MIPS GCC, spelling
//! out the address can change where the compiler adds the record member offset.
//! A single-use pointer also lets us leave that offset at its eventual load.

use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use crate::index;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_record_address_lowering",
    families: &["byte_record_address_lowering"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|[1-9][0-9]*)";
const MACRO: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

fn number(s: &str) -> Option<u32> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

fn capture(input: &[char], m: &[Option<usize>], n: usize) -> String {
    group(input, m, n).iter().collect()
}

fn lowered(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = &part.clean[part.opening..part.end];
    let prefix = &part.clean[..part.opening];
    let field_address = re_m(&format!(
        r"^[ \t]*({ID})\s*=\s*((?&)\s*\(\s*\(\s*\(\s*({ID})\s*\*\s*\)\s*({ID})\s*\)\s*->\s*({ID})\s*\[\s*({ID})\s*\]\s*\))\s*;"
    ));
    let macro_definition = cs(MACRO);
    let has_macro = prefix
        .split(|&c| c == '\n')
        .any(|line| line == macro_definition);
    let mut result = Vec::new();
    for m in finditer(&field_address, body, 0, body.len()) {
        if result.len() >= 12 {
            break;
        }
        let temp = capture(body, &m, 1);
        let record = capture(body, &m, 3);
        let base = capture(body, &m, 4);
        let member = capture(body, &m, 5);
        let index = capture(body, &m, 6);
        // Both fields are byte arrays (one inside an anonymous struct), so the
        // layout has no implicit padding to account for.
        let layout = re(&format!(
            r"\btypedef\s+struct\s*\{{\s*(?:u8|s8|char)\s+{ID}\s*\[\s*({NUM})\s*\]\s*;\s*struct\s*\{{\s*(?:u8|s8|char)\s+{ID}\s*\[\s*({NUM})\s*\]\s*;\s*\}}\s*{member}\s*\[\s*1\s*\]\s*;\s*\}}\s*{record}\s*;"
        ));
        let Some(layout_match) = layout.search(prefix, 0) else {
            continue;
        };
        let Some(offset) = number(&capture(prefix, &layout_match, 1)) else {
            continue;
        };
        let Some(stride) = number(&capture(prefix, &layout_match, 2)) else {
            continue;
        };

        if offset == 0 || stride == 0 || offset > i32::MAX as u32 || stride > i32::MAX as u32 {
            continue;
        }

        let declaration = re_m(&format!(r"^[ \t]*(s32|u32|f32)\s*\*\s*{temp}\s*;[ \t]*$"));
        let Some(decl) = declaration.search(body, 0) else {
            continue;
        };
        let ty = capture(body, &decl, 1);

        let (start, end) = span(&m, 2);
        let start = part.opening + start;
        let end = part.opening + end;
        let rewrite = |address: &str| [&source[..start], &cs(address), &source[end..]].concat();
        result.push(rewrite(&format!(
            "({ty} *) ((u8 *) {base} + ({index} * {stride}) + 0x{offset:X})"
        )));

        // Changing the staged pointer itself is safe only if every use is
        // known. Leave the original declaration and load position in place.
        let mentions = re(&format!(r"\b{temp}\b"));
        if !has_macro || finditer(&mentions, body, 0, body.len()).len() != 3 {
            continue;
        }
        let load = re(&format!(r"\(\s*\*\s*{temp}\s*\)"));
        let Some(load_match) = load.search(body, span(&m, 0).1) else {
            continue;
        };
        let (read_start, read_end) = span(&load_match, 0);
        let read_start = part.opening + read_start;
        let read_end = part.opening + read_end;
        let candidate = [
            &source[..start],
            &cs(&format!("({ty} *) ((s32) {base} + ({index} * {stride}))")),
            &source[end..read_start],
            &cs(&format!("M2C_FIELD({temp}, {ty} *, 0x{offset:X})")),
            &source[read_end..],
        ]
        .concat();
        result.push(candidate);
    }
    result
        .into_iter()
        .take(12)
        .map(|child| (cs(REPAIR_META.module), child))
        .collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let key = format!(
        "byte_record_address_lowering.variants\0{}",
        name.iter().collect::<String>()
    );
    index::cached(source, &key, || lowered(source, name))
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_record_address_lowering.variants" => {
            let v = variants(&text(args[0]), &text(args[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str =
        "typedef struct { u8 pad[0x14]; struct { u8 bytes[0x4]; } cells[1]; } Table;
s32 read(void *base, s32 index) {
    s32 *cell;
    cell = &(((Table *) base)->cells[index]);
    return (*cell);
}
";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("read"))
            .into_iter()
            .map(|(_, child)| child.iter().collect())
            .collect()
    }

    #[test]
    fn lowers_address_with_either_offset_placement() {
        let out = children(&format!("{MACRO}\n{SOURCE}"));
        assert_eq!(out.len(), 2);
        assert!(out[0]
            .contains("cell = (s32 *) ((u8 *) base + (index * 4) + 0x14);\n    return (*cell);"));
        assert!(out[1].contains(
            "cell = (s32 *) ((s32) base + (index * 4));\n    return M2C_FIELD(cell, s32 *, 0x14);"
        ));
    }

    #[test]
    fn leaves_offset_in_shared_addresses_and_requires_known_layout() {
        assert_eq!(children(SOURCE).len(), 1);
        let shared = SOURCE.replace("return (*cell);", "publish(cell);\n    return (*cell);");
        assert_eq!(children(&format!("{MACRO}\n{shared}")).len(), 1);
        let aligned = SOURCE.replace("u8 bytes[0x4]", "s32 words[0x4]");
        assert!(children(&aligned).is_empty());
    }
}
