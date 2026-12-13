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
        rewrite(&part)
            .or_else(|| rewrite_local(&part))
            .into_iter()
            .collect()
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

// A draft can extract the signed index into its own word before indexing a
// typed array. Reuse that word in the first test and as the backedge sentinel.
// A separate read at each edge can still feed the same shifted carrier.
fn rewrite_local(part: &View) -> Option<Child> {
    let body = part.body();
    let head = re_m(&format!(
        r"^([ \t]+)({IDENT})\s*=\s*(\(s32\)\s*\(\s*\(u32\)\s*{IDENT}\s*<<\s*{SHIFT}\s*\))\s*;\s*({IDENT})\s*=\s*\2\s*;\s*\2\s*>>=\s*{SHIFT}\s*;\s*if\s*\(\s*\2\s*!=\s*({NEGATIVE})\s*\)\s*\{{\s*do\s*\{{"
    ));
    let hit = head.search(body, 0)?;
    let (start, head_end) = span(&hit, 0);
    if !statement_boundary(body, start) {
        return None;
    }
    let grab = |n| group(body, &hit, n).iter().collect::<String>();
    let (indent, guard, initial, carrier, sentinel) = (grab(1), grab(2), grab(3), grab(4), grab(5));
    let base = if sentinel.starts_with("-0x") || sentinel.starts_with("-0X") {
        16
    } else {
        10
    };
    i16::try_from(py_int(group(body, &hit, 5), base)?).ok()?;
    let end = close(body, head_end - 1, '{', '}')?.checked_sub(1)?;
    let inner = &body[head_end..end];
    let first = re(&format!(
        r"^\s*({IDENT})\s*=\s*{carrier}\s*>>\s*{SHIFT}\s*;"
    ));
    let write = first.match_at(inner, 0)?;
    let cursor = group(inner, &write, 1).iter().collect::<String>();
    if cursor == guard || cursor == carrier || guard == carrier {
        return None;
    }

    for var in [&cursor, &guard, &carrier] {
        re_m(&format!(r"^[ \t]+s32\s+{var}\s*;")).search(&body[..start], 0)?;
        if re(&format!(r"(?&)\s*{var}\b")).search(body, 0).is_some() {
            return None;
        }
    }
    let uses = |var: &str, text: &[char]| re(&format!(r"\b{var}\b")).find_all(text).len();
    // These totals include the declarations and the sites being rewritten.
    if uses(&guard, body) != 7 || uses(&carrier, body) != 5 {
        return None;
    }

    let tail = re_m(&format!(
        r"^([ \t]+)({carrier}\s*=\s*\(s32\)\s*\(\s*\(u32\)\s*{IDENT}\s*<<\s*{SHIFT}\s*\)\s*;)\s*{guard}\s*=\s*{carrier}\s*>>\s*{SHIFT}\s*;\s*\Z"
    ));
    let back = tail.search(inner, 0)?;
    let (back_start, _) = span(&back, 0);
    if !statement_boundary(inner, back_start) {
        return None;
    }
    let condition = re(&format!(
        r"^\}}\s*while\s*\(\s*({guard}\s*!=\s*{sentinel})\s*\)\s*;\s*\}}"
    ));
    let test = condition.match_at(&body[end..], 0)?;
    let (cond_start, cond_end) = span(&test, 1);
    let (_, guarded_end) = span(&test, 0);
    if uses(&cursor, &body[end + guarded_end..]) != 0
        || re(r"\b(?:goto|continue|case|default|volatile|__asm__|asm)\b|(?m:^[ \t]*#)")
            .search(body, 0)
            .is_some()
    {
        return None;
    }

    let tail_indent = group(inner, &back, 1).iter().collect::<String>();
    let insert = body[..end].iter().rposition(|&c| c == '\n')? + 1;
    if !body[insert..end].iter().all(|c| c.is_whitespace()) {
        return None;
    }
    let offset = part.opening + 1;
    let result = edit(&part.source, &[
        (offset + start, offset + head_end, cs(&format!(
            "{indent}{cursor} = {initial};\n{indent}{carrier} = {cursor};\n{indent}{cursor} >>= 16;\n{indent}{guard} = {sentinel};\n{indent}if ({cursor} != {guard}) {{\n{indent}    do {{"
        ))),
        (offset + insert, offset + insert, cs(&format!("{tail_indent}{cursor} = {sentinel};\n"))),
        (offset + end + cond_start, offset + end + cond_end, cs(&format!("{guard} != {cursor}"))),
    ]);
    Some((cs(REPAIR_META.module), result))
}

fn statement_boundary(text: &[char], start: usize) -> bool {
    matches!(
        text[..start].iter().rev().find(|c| !c.is_whitespace()),
        Some(';' | '{' | '}')
    )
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

    const LOCAL_INDEX: &str = "void walk(void) {
    s32 cursor;
    s32 guard;
    s32 carrier;
    u32 first;
    u32 next;
    first = head();
    guard = (s32)((u32)first << 16);
    carrier = guard;
    guard >>= 16;
    if (guard != -2) {
        do {
            cursor = carrier >> 16;
            visit(rows[cursor]);
            next = links[cursor];
            carrier = (s32)((u32)next << 16);
            guard = carrier >> 16;
        } while (guard != -2);
    }
}";

    #[test]
    fn uses_the_body_index_in_the_first_test_and_as_the_tail_sentinel() {
        let result = variants(&cs(LOCAL_INDEX), &cs("walk"));
        assert_eq!(result.len(), 1);
        let child: String = result[0].1.iter().collect();
        assert!(child.contains("cursor = (s32)((u32)first << 16);"));
        assert!(child.contains("guard = -2;\n    if (cursor != guard)"));
        assert!(child.contains("cursor = carrier >> 16;\n            visit(rows[cursor]);"));
        assert!(child.contains(
            "guard = carrier >> 16;\n            cursor = -2;\n        } while (guard != cursor);"
        ));
    }

    #[test]
    fn leaves_an_index_live_after_the_loop_alone() {
        let source = LOCAL_INDEX.replace("    }\n}", "    }\n    observe(cursor);\n}");
        assert!(variants(&cs(&source), &cs("walk")).is_empty());
        assert!(variants(&cs(&LOCAL_INDEX.replace("-2", "-4294967298")), &cs("walk")).is_empty());
    }
}
