//! Keep an allocator result in a word until the failure test and row offset.
//! Computing the byte address as an unsigned word can keep the signed index
//! in the destination register picked by older MIPS GCC.
use super::integer_repair_support::{edit, integer, view, view_cached, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_call_strided_address",
    families: &["narrow_call_strided_address"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Child = (Vec<char>, Vec<char>);
const STRIDE: &str = r"(?:0[xX][0-9A-Fa-f]+|[1-9][0-9]*)";
const MAX_CHILDREN: usize = 4;

pub fn variants(source: &[char], name: &[char]) -> Vec<Child> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    view_cached(&part, "narrow_call_strided_address", || {
        let declaration = re_m(&format!(r"^[ \t]*(s16)[ \t]+({IDENT})[ \t]*;"));
        finditer(&declaration, part.body(), 0, part.body().len())
            .iter()
            .filter_map(|decl| rewrite(&part, decl))
            .take(MAX_CHILDREN)
            .collect()
    })
}

fn rewrite(part: &View, decl: &[Option<usize>]) -> Option<Child> {
    let body = part.body();
    let index: String = group(body, decl, 2).iter().collect();
    // A single assignment, one guard and one stride use are the whole lifetime.
    if re(&format!(r"\b{index}\b")).find_all(body).len() != 4 {
        return None;
    }
    let assignment = re_m(&format!(
        r"^[ \t]*{index}[ \t]*=[ \t]*({IDENT})\s*\([^;{{}}]*\)\s*;\s*if\s*\(\s*({index})\s*==\s*-1\s*\)\s*\{{"
    ));
    let assigned = assignment.search(body, span(decl, 0).1)?;
    let callee: String = group(body, &assigned, 1).iter().collect();
    let prototype = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?s32[ \t]+{callee}\s*\([^;{{}}]*\)\s*;"
    ));
    prototype.search(&part.clean[..part.opening], 0)?;
    let address = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*(\(\s*{index}\s*\*\s*({STRIDE})\s*\)\s*\+\s*\(\s*u8\s*\*\s*\)\s*&\s*({IDENT}))\s*;"
    ));
    let address = address.search(body, span(&assigned, 0).1)?;
    let destination: String = group(body, &address, 1).iter().collect();
    let base: String = group(body, &address, 4).iter().collect();
    let stride_text = group(body, &address, 3);
    // Even the lowest signed halfword times this byte stride fits in s32.
    if !(1..=65536).contains(&integer(stride_text)?) {
        return None;
    }
    let stride: String = stride_text.iter().collect();
    re_m(&format!(r"^[ \t]*void\s*\*\s*{destination}\s*;"))
        .search(&body[..span(&assigned, 0).0], 0)?;
    re_m(&format!(r"^[ \t]*extern\s+(?:s32|u32)\s+{base}\s*;"))
        .search(&part.clean[..part.opening], 0)?;

    let offset = part.opening + 1;
    let (kind_start, kind_end) = span(decl, 1);
    let (guard_start, guard_end) = span(&assigned, 2);
    let (sum_start, sum_end) = span(&address, 2);
    if part.source[offset + sum_start..offset + sum_end] != body[sum_start..sum_end] {
        return None;
    }
    let rewritten = edit(
        &part.source,
        &[
            (offset + kind_start, offset + kind_end, cs("s32")),
            (
                offset + guard_start,
                offset + guard_end,
                cs(&format!("(s16){index}")),
            ),
            (
                offset + sum_start,
                offset + sum_end,
                cs(&format!(
                    "(void *)((u32)((s16){index} * {stride}) + (u32)&{base})"
                )),
            ),
        ],
    );
    Some((cs(REPAIR_META.module), rewritten))
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_call_strided_address.variants" => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| {
                tuple(&[s(family), s(child)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "s32 reserve(s32, s32);
extern s32 rows;
void f(s32 list) {
    s16 index;
    void *row;
    index = reserve(list, 1);
    if (index == -1) {
        cancel(list);
        return;
    }
    row = (index * 0x24) + (u8 *)&rows;
    write_row(row);
}";

    #[test]
    fn defers_narrowing_and_stages_the_unsigned_byte_address() {
        let children = variants(&cs(SOURCE), &cs("f"));
        assert_eq!(children.len(), 1);
        let expected = SOURCE
            .replace("s16 index;", "s32 index;")
            .replace("if (index == -1)", "if ((s16)index == -1)")
            .replace(
                "(index * 0x24) + (u8 *)&rows",
                "(void *)((u32)((s16)index * 0x24) + (u32)&rows)",
            );
        assert_eq!(children[0], (cs(REPAIR_META.module), cs(&expected)));
    }

    #[test]
    fn requires_the_expected_lifetime_and_a_safe_stride() {
        for source in [
            SOURCE.replace("write_row(row);", "write_row(row, index);"),
            SOURCE.replace("s32 reserve", "f32 reserve"),
            SOURCE.replace("0x24", "0x10001"),
            SOURCE.replace("(u8 *)&rows", "&rows"),
        ] {
            assert!(variants(&cs(&source), &cs("f")).is_empty());
        }
    }
}
