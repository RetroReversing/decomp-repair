//! Read the first two UV pairs before writing the later halfwords of the scratch record.
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "interleave_projected_texture_bytes";
const FIELD_ACCESS: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 115,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u16 *, 6)") || !contains(source, "u8 *, 3)") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let context = [&clean[..part.opening], &['\n'], &super::csource::blank(header)].concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b").search(&context, 0).is_some()
        || [("u16", (16, false)), ("u8", (8, false)), ("s8", (8, true))]
            .into_iter()
            .any(|(name, layout)| scalar(&cs(name), &context, Some(&arch), &[]) != Some(layout))
    {
        return vec![];
    }
    let macro_rx = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b[^\r\n]*"));
    let macros = macro_rx.find_all(&context);
    let access: Vec<_> = macros.iter()
        .filter(|m| group(&context, m, 1) == cs("M2C_FIELD"))
        .collect();
    if access.len() != 1 || group(&context, access[0], 0) != cs(FIELD_ACCESS) {
        return vec![];
    }
    let macros: BTreeSet<_> = macros.iter()
        .map(|m| group(&context, m, 1).to_vec())
        .filter(|word| word != &cs("M2C_FIELD"))
        .collect();

    let writes = re_m(&format!(concat!(
        r"^[ \t]*M2C_FIELD\(({id}), u16 \*, 2\) = \(u16\) \(\(({id}) \*\)({id})\)->texture\[[0-3]\];\r?\n",
        r"((?:[ \t]*M2C_FIELD\(\1, u16 \*, [46]\) = \(u16\) \(\(\2 \*\)\3\)->texture\[[0-3]\];\r?\n){{2}})"
    ), id = IDENT));
    let later_offsets = re(r"u16 \*, 4\).*?\n[ \t]*M2C_FIELD\(\w+, u16 \*, 6\)");
    let words = re(IDENT);
    let mut out = Vec::new();
    for hit in finditer(&writes, clean, part.opening, part.end) {
        let (start, end) = span(&hit, 0);
        let (later_start, later_end) = span(&hit, 4);
        if later_offsets.search(&clean[later_start..later_end], 0).is_none()
            || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
        {
            continue;
        }
        let buffer: String = group(clean, &hit, 1).iter().collect();
        let input = group(clean, &hit, 3);
        let read = re(&format!(
            r"[ \t]*({IDENT}) = M2C_FIELD\({buffer}, u8 \*, ([0-3])\) \* (?:0x10|16);\r?\n"
        ));
        let mut cursor = end;
        let mut offsets = BTreeSet::new();
        for _ in 0..4 {
            let Some(line) = read.match_at(clean, cursor) else { break };
            let value = group(clean, &line, 1);
            if value == group(clean, &hit, 1)
                || value == input
                || address_taken(part.body(), value)
                || !declared(&part, value, cursor, header).is_some_and(|(kind, stars)| {
                    stars.is_empty()
                        && scalar(&kind, &context, Some(&arch), &[])
                            .is_some_and(|(bits, _)| bits >= 16)
                })
            {
                break;
            }
            offsets.insert(group(clean, &line, 2)[0]);
            cursor = span(&line, 0).1;
        }
        let region = &clean[start..cursor];
        if offsets.len() != 4 || source[start..cursor] != *region
            || words.find_all(region).iter().any(|m| macros.contains(group(region, m, 0)))
        {
            continue;
        }
        let replacement = [&source[end..cursor], &source[later_start..later_end]].concat();
        out.push((cs(FAMILY), edit(source, &[(later_start, cursor, replacement)])));
        if out.len() == 8 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "interleave_projected_texture_bytes.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "
typedef signed char s8;
typedef unsigned char u8;
typedef unsigned short u16;
typedef signed short s16;
";

    const WRITES: &str = concat!(
        "M2C_FIELD(scratch, u16 *, 4) = (u16) ((Face *)face)->texture[0];\n",
        "M2C_FIELD(scratch, u16 *, 6) = (u16) ((Face *)face)->texture[1];\n"
    );
    const READS: &str = concat!(
        "s0 = M2C_FIELD(scratch, u8 *, 0) * 0x10;\n",
        "t0 = M2C_FIELD(scratch, u8 *, 1) * 0x10;\n",
        "s1 = M2C_FIELD(scratch, u8 *, 2) * 0x10;\n",
        "t1 = M2C_FIELD(scratch, u8 *, 3) * 0x10;\n"
    );

    fn fixture(stores: &str) -> String {
        format!(concat!(
            "{}\nvoid draw(void) {{\ns16 s0;\ns16 t0;\ns16 s1;\ns16 t1;\n",
            "M2C_FIELD(scratch, u16 *, 2) = (u16) ((Face *)face)->texture[2];\n",
            "{}\n}}"
        ), FIELD_ACCESS, stores)
    }

    #[test]
    fn interleaves_only_disjoint_offsets() {
        let source = fixture(&format!("{WRITES}{READS}"));
        let expected = fixture(&format!("{READS}{WRITES}"));
        let result = variants(&cs(&source), &cs("draw"), &cs(HEADER));
        assert_eq!(result, vec![(cs(FAMILY), cs(&expected))]);
    }

    #[test]
    fn rejects_a_crossing_read_or_a_changed_field_macro() {
        for source in [
            fixture(&format!("{WRITES}{}", READS.replace("u8 *, 2", "u8 *, 4"))),
            fixture(&format!("{WRITES}{READS}")).replace("+ (offset)", "- (offset)"),
            fixture(&format!("{WRITES}{READS}")).replace("s16 s0;", "s16 s0;\nescape(&s0);"),
        ] {
            assert!(variants(&cs(&source), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }
}
