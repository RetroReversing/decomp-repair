//! Inline a single-use alpha mask into the blue/alpha halfword store.
use std::collections::BTreeSet;

use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, rstrip, span};
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "inline_vertex_alpha_mask";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 138,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0xFF;") || !contains(source, "->ba = ") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&clean[..part.opening], &['\n'], &header].concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || [("u8", (8, false)), ("u16", (16, false)), ("u32", (32, false)), ("s16", (16, true)), ("s32", (32, true))]
            .into_iter().any(|(id, layout)| scalar(&cs(id), &context, Some(&arch), &[]) != Some(layout))
    {
        return vec![];
    }

    let definitions = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = definitions.find_all(&context).iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    let names = re(IDENT);
    let cursors = texture_cursors(source, clean, &header, part.opening, part.end);
    let vertex = re_m(&format!(concat!(
        r"^([ \t]*)({id}) = ({id}) & 0xFF;\r?\n",
        r"(\1({id})->rg = \(s16\) \(({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?\n)",
        r"\1\5->ba = \(s16\) \((\2) \+ ({id})\);",
    ), id = IDENT));
    let mut result = vec![];
    for hit in finditer(&vertex, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        let cursor: String = group(clean, &hit, 5).iter().collect();
        let temp = group(clean, &hit, 2);
        let alpha = group(clean, &hit, 3);
        if source[start..end] != clean[start..end]
            || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
            || !cursors.contains(&cursor)
            || names.find_all(&clean[start..end]).iter().any(|word| {
                macros.contains(group(&clean[start..end], word, 0))
            })
            || address_taken(part.body(), alpha)
        {
            continue;
        }
        let check_type = |var: &[char], ty| {
            declared(&part, var, start, &header).is_some_and(|(kind, stars)| kind == cs(ty) && stars.is_empty())
        };
        if !check_type(temp, "u32") || !check_type(alpha, "u8") {
            continue;
        }
        let Some(open) = enclosing_block(clean, start as isize, part.opening as isize)
            .and_then(|open| usize::try_from(open).ok()) else { continue };
        let Some(stop) = close(clean, open, '{', '}') else { continue };
        let temp: String = temp.iter().collect();
        let declaration = re_m(&format!(r"^[ \t]*u32[ \t]+{temp};[ \t]*\r?\n"));
        let found = finditer(&declaration, clean, open + 1, start);
        let [decl] = found.as_slice() else { continue };
        let (lo, hi) = span(decl, 0);
        if source[lo..hi] != clean[lo..hi]
            || enclosing_block(clean, lo as isize, part.opening as isize) != Some(open as isize)
            || finditer(&re(&format!(r"\b{temp}\b")), clean, open + 1, stop).len() != 3
        {
            continue;
        }
        // The intervening store writes a distinct vertex field and uses only
        // scalar arithmetic. The alpha input is an unescaped ordinary local.
        let alpha: String = alpha.iter().collect();
        let (use_start, use_end) = span(&hit, 8);
        let (rgb, _) = span(&hit, 4);
        result.push((cs(FAMILY), edit(source, &[
            (lo, hi, vec![]),
            (start, rgb, vec![]),
            (use_start, use_end, cs(&format!("((u32) ({alpha} & 0xFF))"))),
        ])));
        if result.len() == 12 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "inline_vertex_alpha_mask.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inlines_only_the_single_alpha_read_at_the_blue_alpha_store() {
        let header = cs("typedef signed short s16; typedef unsigned short u16; typedef unsigned int u32; typedef unsigned char u8; typedef int s32;");
        let input = concat!(
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;\n",
            "extern Output *out;\n",
            "void draw(u8 alpha, u16 red, u16 green, u16 blue) {\n",
            "    u32 low;\n",
            "    low = alpha & 0xFF;\n",
            "    out->rg = (s16) (green + ((s32) (red << 0x10) >> 8));\n",
            "    out->ba = (s16) (low + blue);\n}\n",
        );
        let run = |text: &str| variants(&cs(text), &cs("draw"), &header);
        let expected = input.replace("    u32 low;\n    low = alpha & 0xFF;\n", "")
            .replace("(low + blue)", "(((u32) (alpha & 0xFF)) + blue)");
        assert_eq!(run(input), vec![(cs(FAMILY), cs(&expected))]);
        for changed in [
            input.replace("u8 alpha", "volatile u8 alpha"),
            input.replace("u32 low;", "u32 low;\n    escape(&alpha);"),
            input.replace("out->ba", "other->ba"),
            input.replace("out->rg", "out->ba"),
            input.replace("+ blue);", "+ blue);\n    use(low);"),
            input.replace("    low = ", "    if (blue)\n    low = "),
            format!("#define alpha value\n{input}"),
        ] {
            assert!(run(&changed).is_empty(), "{changed}");
        }
    }
}
