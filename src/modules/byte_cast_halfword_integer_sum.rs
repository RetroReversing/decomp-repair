//! Keep the byte offset first in the integer address of a halfword read.
use super::c_scan::enclosing_block;
use super::csource::blank;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::loaded_byte_repairs::declarators;
use super::pattern_repairs::{finditer, group, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "byte_cast_halfword_integer_sum";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 434,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let arch = cs("mips");
    for (name, layout) in [
        ("u8", (8, false)),
        ("u16", (16, false)),
        ("s32", (32, true)),
        ("u32", (32, false)),
    ] {
        if scalar(&cs(name), &context, Some(&arch), &[]) != Some(layout)
            || re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+{name}\b")).search(&context, 0).is_some()
        {
            return vec![];
        }
    }

    let load = re_m(&format!(
        r"^[ \t]*{IDENT} \+= \*\(u16 \*\)(\(\(u8 \*\)({IDENT}) \+ ({IDENT})\));\r?$",
    ));
    let clean = &part.clean;
    let mut children = Vec::new();
    for hit in finditer(&load, clean, part.opening, part.end) {
        let base = group(clean, &hit, 2);
        let offset = group(clean, &hit, 3);
        let base_name: String = base.iter().collect();
        let offset_name: String = offset.iter().collect();
        let prefix_end = context.len() - clean.len() + part.opening;
        let base_decl = re_m(&format!(r"^[ \t]*extern u16[ \t]*\*[ \t]*({base_name});\r?$"));
        let [base_decl] = &finditer(&base_decl, &context, 0, prefix_end)[..] else { continue };
        if declarators(&context, base) != [span(base_decl, 1).0] {
            continue;
        }
        let decl = re_m(&format!(r"^[ \t]*s32 ({offset_name});\r?$"));
        let [decl] = &finditer(&decl, clean, part.opening, span(&hit, 0).0)[..] else { continue };
        let at = span(decl, 1).0;
        if declarators(clean, offset) != [at]
            || enclosing_block(clean, at as isize, part.opening as isize) != Some(part.opening as isize)
        {
            continue;
        }
        let redefined = re_m(&format!(
            r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:{base_name}|{offset_name})\b",
        ));
        if redefined.search(&context, 0).is_some() {
            continue;
        }

        // MIPS uses a 32-bit byte address here. Integer addition exposes the
        // operand order to the compiler without changing the halfword load.
        let (lo, hi) = span(&hit, 1);
        let address = cs(&format!("((u32){offset_name} + (u32){base_name})"));
        children.push((cs(FAMILY), edit(source, &[(lo, hi, address)])));
        if children.len() == 8 {
            break;
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name_arg, header] = args else { return None };
    (name == "byte_cast_halfword_integer_sum.variants").then(|| {
        list(&variants(&text(source), &text(name_arg), &text(header)), |(family, child)| tuple(&[s(family), s(child)]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_byte_displacement_first_in_a_halfword_load() {
        let source = concat!(
            "extern u16 *table;\n",
            "void f(void) {\n",
            "s32 offset;\n",
            "offset = (s32)(palette & 31) * 2;\n",
            "bucket += *(u16 *)((u8 *)table + offset);\n",
            "}\n",
        );
        let types = cs("typedef unsigned char u8; typedef unsigned short u16; typedef int s32; typedef unsigned int u32;");
        let run = |input: &str| variants(&cs(input), &cs("f"), &types);
        let expected = source.replace("((u8 *)table + offset)", "((u32)offset + (u32)table)");
        assert_eq!(run(source), [(cs(FAMILY), cs(&expected))]);
        for invalid in [
            source.replace("(u8 *)table", "table"),
            source.replace("extern u16 *table;", "extern u16 **table;"),
            source.replace("f(void)", "f(u16 *table)"),
            source.replace("s32 offset;", "s32 *offset;"),
            source.replace("bucket +=", "{\ns32 offset;\nbucket +=").replace(";\n}\n", ";\n}\n}\n"),
            source.replace("void f", "#define table other\nvoid f"),
            source.replace("table + offset", "table + offset++"),
        ] {
            assert!(run(&invalid).is_empty());
        }
    }
}
