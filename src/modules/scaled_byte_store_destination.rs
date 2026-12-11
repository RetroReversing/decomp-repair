//! Compute a scaled byte offset before adding an array base in place.
//! SN GCC can then reuse the register that holds the scaled index for the
//! completed address of a byte store.

use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scaled_byte_store_destination",
    families: &["scaled_byte_store_destination"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";
const BYTE: &str = r"(?:u8|s8|char)";
const MACRO: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

fn text(s: &[char]) -> String {
    s.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((start, _)) = find(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let prefix = &clean[..start];
    let macro_line = cs(MACRO);
    if !prefix.split(|&c| c == '\n').any(|line| line == macro_line) {
        return vec![];
    }
    let destination = ["destination", "staged_byte_destination"]
        .into_iter()
        .find(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_none());
    let Some(destination) = destination else {
        return vec![];
    };
    let pattern = re_m(&format!(
        r"^([ \t]*)M2C_FIELD\s*\(\s*\(\s*\(\s*({IDENT})\s*\*\s*({NUMBER})\s*\)\s*\+\s*({IDENT})\s*\)\s*,\s*({BYTE})\s*\*\s*,\s*({NUMBER})\s*\)\s*=\s*\*\s*({IDENT})\s*;"
    ));
    let mut result = vec![];
    for m in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (from, to) = span(&m, 0);
        if !matches!(
            rstrip(&clean[part.opening..from]).last(),
            Some(';' | '}' | '{')
        ) {
            continue;
        }
        let base = text(group(clean, &m, 4));
        let index = text(group(clean, &m, 2));
        let byte = text(group(clean, &m, 5));
        let rhs = text(group(clean, &m, 7));
        let base_decl = re_m(&format!(r"^[ \t]*extern\s+{BYTE}\s+{base}\s*\[\s*\]\s*;"));
        let index_decl = re_m(&format!(r"^[ \t]*extern\s+s32\s+{index}\s*;"));
        if base_decl.search(prefix, 0).is_none() || index_decl.search(prefix, 0).is_none() {
            continue;
        }
        // The pointer on the right is already held in a local. A plain read
        // stays a read, with no side effects that could change the index.
        let pointer_decl = re_m(&format!(r"^([ \t]*){BYTE}\s*\*\s*{rhs}\s*;"));
        let Some(decl) = finditer(&pointer_decl, clean, part.opening + 1, from)
            .into_iter()
            .find(|decl| {
                let point = span(decl, 0).0;
                let braces = &clean[part.opening..point];
                braces.iter().filter(|&&c| c == '{').count()
                    == braces.iter().filter(|&&c| c == '}').count() + 1
            })
        else {
            continue;
        };
        let local_shadow = re_m(&format!(
            r"^[ \t]*{IDENT}[ \t]+(?:\*[ \t]*)*(?:{base}|{index})\s*(?:;|=|\[)"
        ));
        if local_shadow.search(&clean[start..part.end], 0).is_some() {
            continue;
        }
        let decl_end = span(&decl, 0).1;
        let decl_indent = text(group(clean, &decl, 1));
        let indent = text(group(clean, &m, 1));
        let scale = text(group(clean, &m, 3));
        let offset = text(group(clean, &m, 6));
        let staged = format!(
            "{indent}{destination} = {index} * {scale};\n{indent}{destination} += (s32){base};\n{indent}M2C_FIELD((void *){destination}, {byte} *, {offset}) = *{rhs};"
        );
        let edits = [
            (
                decl_end,
                decl_end,
                cs(&format!("\n{decl_indent}s32 {destination};")),
            ),
            (from, to, cs(&staged)),
        ];
        result.push((cs(REPAIR_META.module), edit(source, &edits)));
        if result.len() == 8 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scaled_byte_store_destination.variants" => {
            let v = variants(&text(args[0]), &text(args[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed() -> String {
        format!("{MACRO}\nextern char output[];\nextern s32 slot;\nextern u8 value;\nvoid f(void) {{\n    u8 *held;\n    held = &value;\n    M2C_FIELD(((slot * 12) + output), u8 *, 5) = *held;\n}}\n")
    }

    fn children(source: &str) -> Vec<(Vec<char>, Vec<char>)> {
        variants(&cs(source), &cs("f"))
    }

    #[test]
    fn stages_the_offset_and_adds_the_byte_base() {
        let out = children(&seed());
        assert_eq!(out.len(), 1);
        assert!(text(&out[0].1).contains("    s32 destination;\n    held = &value;\n    destination = slot * 12;\n    destination += (s32)output;\n    M2C_FIELD((void *)destination, u8 *, 5) = *held;"));
    }

    #[test]
    fn leaves_wide_arrays_and_side_effecting_values_alone() {
        assert!(children(&seed().replace("char output", "s32 output")).is_empty());
        assert!(children(&seed().replace("= *held;", "= read(held);")).is_empty());
        assert!(
            children(&seed().replace("    M2C_FIELD", "    if (slot)\n        M2C_FIELD"))
                .is_empty()
        );
    }
}
