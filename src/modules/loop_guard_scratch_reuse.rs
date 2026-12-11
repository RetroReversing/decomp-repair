//! Keep the entry copy separate from the sign-extended loop carrier by exchanging
//! the index and sentinel roles of two scratch locals at the loop boundary.
use super::integer_repair_support::{edit, view, view_cached, View, IDENT};
use super::pattern_repairs::{close, group, py_int, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_guard_scratch_reuse",
    families: &["loop_guard_scratch_reuse"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const SHIFT: &str = r"(?:16|0[xX]10)";
const NEGATIVE: &str = r"-(?:0[xX][0-9A-Fa-f]+|[1-9][0-9]*)";
type Child = (Vec<char>, Vec<char>);

pub fn variants(source: &[char], name: &[char]) -> Vec<Child> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    view_cached(&part, "loop_guard_scratch_reuse", || {
        rewrite(&part).into_iter().collect()
    })
}

fn rewrite(part: &View) -> Option<Child> {
    let body = part.body();
    let head = re_m(&format!(
        r"^([ \t]+)({IDENT})\s*=\s*(\(s32\)\s*\(\s*\(u32\)\s*({IDENT})\s*<<\s*{SHIFT}\s*\))\s*;\s*({IDENT})\s*=\s*\2\s*;\s*\2\s*>>=\s*{SHIFT}\s*;\s*if\s*\(\s*\2\s*!=\s*({NEGATIVE})\s*\)\s*\{{\s*do\s*\{{"
    ));
    let matched = head.search(body, 0)?;
    let (head_start, head_end) = span(&matched, 0);
    if !matches!(
        body[..head_start].iter().rev().find(|c| !c.is_whitespace()),
        Some(';' | '{' | '}')
    ) {
        return None;
    }
    let capture = |n| group(body, &matched, n).iter().collect::<String>();
    let indent = capture(1);
    let entry = capture(2);
    let shifted = capture(3);
    let index = capture(4);
    let carrier = capture(5);
    let sentinel = capture(6);
    let base = if sentinel.starts_with("-0x") || sentinel.starts_with("-0X") {
        16
    } else {
        10
    };
    i16::try_from(py_int(group(body, &matched, 6), base)?).ok()?;
    if entry == carrier || entry == index || carrier == index {
        return None;
    }
    let occurrences = |name: &str| re(&format!(r"\b{name}\b")).find_all(body).len();
    if occurrences(&entry) != 5 || occurrences(&carrier) != 5 {
        return None;
    }
    let entry_decl =
        re_m(&format!(r"^([ \t]+)s32\s+{entry}\s*;")).search(&body[..head_start], 0)?;
    re_m(&format!(r"^[ \t]+s32\s+{carrier}\s*;")).search(&body[..head_start], 0)?;
    let loop_end = close(body, head_end - 1, '{', '}')?.checked_sub(1)?;
    if re(r"\bgoto\b").search(&body[..head_end], 0).is_some()
        || re(r"\bgoto\b").search(&body[loop_end..], 0).is_some()
        || re(r"\bcontinue\b")
            .search(&body[head_end..loop_end], 0)
            .is_some()
    {
        return None;
    }

    let address = re(&format!(
        r"^\s*\n([ \t]+){IDENT}\s*=\s*(?:\(u8\s*\*\))\s*&\s*{IDENT}\s*\+\s*\(\s*\(\s*({carrier}\s*>>\s*{SHIFT})\s*\)\s*\*\s*(?:0[xX][0-9A-Fa-f]+|[1-9][0-9]*)\s*\)\s*;"
    )).match_at(&body[head_end..loop_end], 0)?;
    let update = re_m(&format!(
        r"^([ \t]+)({carrier}\s*=\s*\(s32\)\s*\(\s*\(u32\)\s*{index}\s*<<\s*{SHIFT}\s*\)\s*;)\s*\Z"
    ));
    let update = update.search(&body[head_end..loop_end], 0)?;
    let tail_indent: String = group(&body[head_end..loop_end], &update, 1)
        .iter()
        .collect();
    let tail = re(&format!(
        r"^\}}\s*while\s*\(\s*(\(\s*{carrier}\s*>>\s*{SHIFT}\s*\)\s*!=\s*{sentinel})\s*\)\s*;"
    ))
    .match_at(&body[loop_end..], 0)?;

    let fresh = ["guardWord", "loopGuardWord"]
        .into_iter()
        .find(|name| re(&format!(r"\b{name}\b")).search(&part.clean, 0).is_none())?;
    let offset = part.opening + 1;
    let decl_end = span(&entry_decl, 0).1;
    let decl_indent: String = group(body, &entry_decl, 1).iter().collect();
    let (address_line, _) = span(&address, 1);
    let address_indent: String = group(&body[head_end..loop_end], &address, 1)
        .iter()
        .collect();
    let (address_read_start, address_read_end) = span(&address, 2);
    let (test_start, test_end) = span(&tail, 1);
    let insert_tail = head_end + span(&update, 2).1;
    for (start, end) in [
        (head_start, head_end),
        (head_end + address_read_start, head_end + address_read_end),
        (loop_end + test_start, loop_end + test_end),
    ] {
        if part.source[offset + start..offset + end] != body[start..end] {
            return None;
        }
    }

    let rewritten = edit(&part.source, &[
        (offset + decl_end, offset + decl_end, cs(&format!("\n{decl_indent}s32 {fresh};"))),
        (offset + head_start, offset + head_end, cs(&format!(
            "{indent}{fresh} = {shifted};\n{indent}{carrier} = {fresh};\n{indent}{fresh} >>= 16;\n{indent}{entry} = {sentinel};\n{indent}if ({fresh} != {entry}) {{ do {{"
        ))),
        (offset + head_end + address_line, offset + head_end + address_line, cs(&format!(
            "{address_indent}{entry} = {carrier} >> 16;\n"
        ))),
        (offset + head_end + address_read_start, offset + head_end + address_read_end, cs(&entry)),
        (offset + insert_tail, offset + insert_tail, cs(&format!(
            "\n{tail_indent}{entry} = {carrier} >> 16;\n{tail_indent}{fresh} = {sentinel};"
        ))),
        (offset + loop_end + test_start, offset + loop_end + test_end, cs(&format!("{entry} != {fresh}"))),
    ]);
    Some((cs(REPAIR_META.module), rewritten))
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_guard_scratch_reuse.variants" => {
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

    const SOURCE: &str = "void walk(void) {
    s32 entry;
    s32 carrier;
    u16 index;
    u8 *row;
    index = first;
    entry = (s32)((u32)index << 16);
    carrier = entry;
    entry >>= 16;
    if (entry != -2) {
        do {
            row = (u8 *)&items + ((carrier >> 16) * 12);
            if (!*row) goto next;
            visit(row);
next:
            index = next_index(index);
            carrier = (s32)((u32)index << 16);
        } while ((carrier >> 16) != -2);
    }
}";

    #[test]
    fn exchanges_the_guard_scratch_roles() {
        let result = variants(&cs(SOURCE), &cs("walk"));
        assert_eq!(result.len(), 1);
        let child: String = result[0].1.iter().collect();
        assert!(child.contains("s32 entry;\n    s32 guardWord;"));
        assert!(child.contains(
            "guardWord = (s32)((u32)index << 16);\n    carrier = guardWord;\n    guardWord >>= 16;\n    entry = -2;\n    if (guardWord != entry)"
        ));
        assert!(child
            .contains("entry = carrier >> 16;\n            row = (u8 *)&items + ((entry) * 12);"));
        assert!(child.contains("entry = carrier >> 16;\n            guardWord = -2;\n        } while (entry != guardWord);"));
    }

    #[test]
    fn skips_bypassed_updates_or_other_uses_of_the_entry_local() {
        let conditional = SOURCE.replace("if (!*row) goto next;", "if (!*row) continue;");
        let reused = SOURCE.replace("visit(row);", "visit(row, entry);");
        let mismatched = SOURCE.replace(
            "while ((carrier >> 16) != -2)",
            "while ((carrier >> 16) != -1)",
        );
        let too_wide = SOURCE.replace("-2", "-0x100000002");
        for source in [conditional, reused, mismatched, too_wide] {
            assert!(variants(&cs(&source), &cs("walk")).is_empty());
        }
    }
}
