//! Read a signed face run count directly into the loop's saved counter.
use std::collections::BTreeSet;

use super::c_scan::enclosing_block;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::reuse_disjoint_color_scalar::{arm_at, jumps_stay_in_arm, switch_arms, Scope};
use super::reuse_native_triangle_red_halfword::unbraced_arms;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "retain_signed_face_run_count";
const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 130,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(chars: &[char]) -> String {
    chars.iter().collect()
}

/// The cache counts cleared bytes up to a positive word just written through
/// the model pointer. Casting the comparison keeps its unsigned spelling.
fn cache_count_edits(
    clean: &[char],
    start: usize,
    first_arm: usize,
    count: &str,
) -> Option<(Vec<Edit>, Vec<(usize, usize)>)> {
    let clear = re_m(&format!(
        r"^[ \t]*if \(({IDENT}) < 0\) \{{\r?\n[ \t]*s32 ({IDENT}) = -\1;\r?\n[ \t]*{IDENT} = \(s16 \*\)\(\(u8 \*\){IDENT} \+ \2 \* 8\);\r?\n[ \t]*\*({IDENT}) = \2;\r?\n[ \t]*{IDENT} = \*({IDENT});\r?\n[ \t]*\+\+\4;\r?\n[ \t]*{IDENT} = \(u8 \*\)\4 \+ \2 \* 6 - \(\(\(\2 & 1\) \* 2\) - 2\);\r?\n[ \t]*{count} = 0;\r?\n[ \t]*if \(\2 != 0\) \{{\r?\n[ \t]*({IDENT}) = &{IDENT};\r?\n[ \t]*do \{{\r?\n[ \t]*\*\5\+\+ = 0;\r?\n[ \t]*\+\+{count};\r?\n[ \t]*\}} while \(({count}) < \(u32\)\*\3\);"
    ));
    let found = finditer(&clear, clean, start + 1, first_arm);
    let [hit] = found.as_slice() else {
        return found.is_empty().then(|| (vec![], vec![]));
    };
    let negative = spelling(group(clean, hit, 1));
    let input_word = re_m(&format!(r"^[ \t]*s32 {negative};\r?$"));
    let inputs = finditer(&input_word, clean, start, span(hit, 0).0);
    let [input] = inputs.as_slice() else { return None };
    if enclosing_block(clean, span(input, 0).0 as isize, start as isize)
        != Some(start as isize)
    {
        return None;
    }
    let model = spelling(group(clean, hit, 3));
    let parameter = re(&format!(r"\bs32\s*\*\s*{model}\s*[,\)]"));
    let signatures = finditer(&parameter, clean, 0, start);
    let [parameter] = signatures.as_slice() else { return None };
    let signature = span(parameter, 0).0;
    if clean[signature..start].iter().any(|c| matches!(c, ';' | '{' | '}')) {
        return None;
    }
    let (lo, hi) = span(hit, 6);
    Some((vec![(lo, hi, cs(&format!("(u32){count}")))], vec![span(hit, 0)]))
}

fn signed_count_edits(
    clean: &[char],
    start: usize,
    end: usize,
    arms: &[Scope],
    count: &str,
    cursor: &str,
) -> Option<Vec<Edit>> {
    // A signed local is safe only when its decrement follows a positive
    // signed entry check on the same halfword, on every path that uses it.
    if clean[start..end].contains(&'#') {
        return None;
    }
    let declaration = re_m(&format!(r"^[ \t]*(u32) {count};\r?$"));
    let declarations = finditer(&declaration, clean, start, end);
    let [decl] = declarations.as_slice() else { return None };
    let declared = span(decl, 0);
    let (ty_start, ty_end) = span(decl, 1);
    let first_arm = arms.iter().map(|arm| arm.0).min()?;
    let (mut edits, mut covered) = cache_count_edits(clean, start, first_arm, count)?;
    edits.push((ty_start, ty_end, cs("s32")));
    covered.push(declared);
    let token = re(&format!(r"\b{count}\b"));
    let direct = re_m(&format!(
        r"^[ \t]*{count} = \(u32\)\(M2C_FIELD\({cursor}, s16 \*, 2\)\);\r?\n[ \t]*{cursor} \+= 4;\r?\n"
    ));
    let staged = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\({cursor}, s16 \*, 2\);\r?\n[ \t]*{cursor} \+= 4;\r?\n[ \t]*{count} = \(u32\) \1;\r?\n"
    ));
    let tail = re_m(&format!(
        r"^[ \t]*({IDENT}) = {count} - 1;\r?\n(?:[ \t]*{cursor} \+= (?:0xC|0x10);\r?\n)?[ \t]*{count} = \1;\r?\n[ \t]*\}} while \(\1 > 0\);"
    ));
    for &arm in arms {
        if finditer(&token, clean, arm.0, arm.1).is_empty() {
            continue;
        }
        let direct = finditer(&direct, clean, arm.0, arm.1);
        let staged = finditer(&staged, clean, arm.0, arm.1);
        let (load, comparison, staged_guard) = match (direct.as_slice(), staged.as_slice()) {
            ([direct], []) => (span(direct, 0), format!("(\\(s32\\)){count}"), false),
            ([], [staged]) => {
                let temporary = spelling(group(clean, staged, 1));
                let declaration = re_m(&format!(r"^[ \t]*s32 {temporary};\r?$"));
                let temporary_uses = re(&format!(r"\b{temporary}\b"));
                if finditer(&declaration, clean, start, arm.0).len() != 1
                    || finditer(&temporary_uses, clean, start, end).len() != 4
                {
                    return None;
                }
                (span(staged, 0), temporary, true)
            }
            _ => return None,
        };
        let guard = re_m(&format!(
            r"^[ \t]*if \({comparison} > 0\) \{{\r?\n(?:[ \t]*{IDENT} = {IDENT} \* 2;\r?\n)?[ \t]*do (\{{)\r?\n"
        ));
        let guards = finditer(&guard, clean, load.1, arm.1);
        let [test] = guards.as_slice() else { return None };
        let test_span = span(test, 0);
        let nested = re(r"\b(?:goto|return|break|continue|if|while|for|switch)\b|[{}:]");
        if nested.search(&clean[load.1..test_span.0], 0).is_some() {
            return None;
        }
        let body_group = if staged_guard { 1 } else { 2 };
        let open = span(test, body_group).0;
        let close = close(clean, open, '{', '}')?;
        let endings = finditer(&tail, clean, open + 1, arm.1);
        let [finish] = endings.as_slice() else { return None };
        let finish_span = span(finish, 0);
        let inner_case = re_m(r"^[ \t]*(?:case\b|default\s*:)");
        if inner_case.search(&clean[open..close], 0).is_some()
            || close < finish_span.0
            || close >= finish_span.1
            || enclosing_block(clean, finish_span.0 as isize, start as isize)
                != Some(open as isize)
            || !jumps_stay_in_arm(
                clean, start, end, arms, &BTreeSet::new(), arm, &[(load.0, finish_span.1)],
            )
        {
            return None;
        }
        if !staged_guard {
            let (lo, hi) = span(test, 1);
            edits.push((lo, hi, vec![]));
        }
        covered.extend([load, finish_span]);
        if !staged_guard {
            // Only the count in the actual comparison may change type.
            covered.push((span(test, 1).1, span(test, 1).1 + count.chars().count()));
        }
    }
    if finditer(&token, clean, start, end)
        .iter()
        .any(|hit| {
            let at = span(hit, 0).0;
            !covered.iter().any(|&(lo, hi)| lo <= at && at < hi)
        })
    {
        return None;
    }
    Some(edits)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "s16 *, 2)") || !contains(source, " += 4;") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    let mut definitions = spelling(header);
    definitions.push('\n');
    definitions.push_str(&spelling(&clean[..start]));
    let matches: Vec<_> = definitions
        .lines()
        .filter(|line| line.contains("define M2C_FIELD"))
        .collect();
    if matches.is_empty()
        || matches.iter().any(|line| line.trim() != FIELD)
        || definitions
            .lines()
            .any(|line| line.contains("undef M2C_FIELD"))
    {
        return vec![];
    }
    let Some(mut arms) = switch_arms(clean, start, end) else {
        return vec![];
    };
    arms.extend(unbraced_arms(clean, start, end));
    let incoming_count = re_m(&format!(
        r"^([ \t]*)({IDENT}) = (M2C_FIELD\(({IDENT}), s16 \*, 2\));\r?\n[ \t]*\4 \+= 4;\r?\n[ \t]*({IDENT}) = \(u32\) \2;\r?\n"
    ));
    let quad_cursor = re_m(&format!(r"^[ \t]*{IDENT} = \(const u16 \*\){IDENT} \+ 5;$"));
    let triangle_cursor = re_m(&format!(
        r"^[ \t]*const u16 \*{IDENT} = \(\(const {IDENT} \*\){IDENT}\)->encoded \+ 3;$"
    ));
    let mut out = Vec::new();
    let mut quad = Vec::new();
    let mut triangle = Vec::new();
    let mut projected = Vec::new();
    for hit in finditer(&incoming_count, clean, start, end) {
        let (lo, hi) = span(&hit, 0);
        let Some(arm) = arm_at(&arms, lo) else {
            continue;
        };
        let indent = spelling(group(clean, &hit, 1));
        let temporary = spelling(group(clean, &hit, 2));
        let field = spelling(group(clean, &hit, 3));
        let cursor = spelling(group(clean, &hit, 4));
        let count = spelling(group(clean, &hit, 5));
        if count == cursor
            || count == temporary
            || cursor == temporary
            || address_taken(function.body(), &cs(&cursor))
            || address_taken(function.body(), &cs(&count))
        {
            continue;
        }
        let declaration = re_m(&format!(r"^[ \t]*s32 {temporary};\r?\n"));
        let declarations = finditer(&declaration, clean, start, arm.0);
        let [decl] = declarations.as_slice() else {
            continue;
        };
        let (decl_start, decl_end) = span(decl, 0);
        let local = re_m(&format!(r"^[ \t]*u32 {count};\r?$"));
        let locals = finditer(&local, clean, start, arm.0);
        let [saved] = locals.as_slice() else { continue };
        let saved_start = span(saved, 0).0;
        let byte_cursor = re_m(&format!(r"^[ \t]*u8 \*{cursor};\r?$"));
        let cursors = finditer(&byte_cursor, clean, start, arm.0);
        let [cursor_decl] = cursors.as_slice() else {
            continue;
        };
        let cursor_at = span(cursor_decl, 0).0;
        if enclosing_block(clean, cursor_at as isize, start as isize) != Some(start as isize) {
            continue;
        }
        let temporary_token = re(&format!(r"\b{temporary}\b"));
        if finditer(&temporary_token, clean, start, end).len() != 4
            || enclosing_block(clean, decl_start as isize, start as isize) != Some(start as isize)
            || enclosing_block(clean, saved_start as isize, start as isize) != Some(start as isize)
        {
            continue;
        }
        let guard = re_m(&format!(
            r"^[ \t]*if \(({temporary} > 0)\) \{{\r?\n[ \t]*do \{{\r?\n"
        ));
        let tests = finditer(&guard, clean, hi, arm.1);
        let [test] = tests.as_slice() else { continue };
        let (test_start, test_end) = span(test, 1);
        let slot_token = re(&format!(r"\b{count}\b"));
        let straight = re(r"\b(?:goto|return|break|continue|if|while|for|switch)\b|[{}:]");
        if slot_token.search(&clean[hi..test_start], 0).is_some()
            || straight.search(&clean[hi..span(test, 0).0], 0).is_some()
            || !jumps_stay_in_arm(
                clean,
                start,
                end,
                &arms,
                &BTreeSet::new(),
                arm,
                &[(lo, test_end)],
            )
        {
            continue;
        }
        let projected_triangle = re_m(&format!(
            r"^[ \t]*({IDENT}) \*{IDENT} = \(\1 \*\){cursor};\r?$"
        ));
        let triangle_step = re_m(&format!(r"^[ \t]*{cursor} \+= 0xC;\r?$"));
        if !finditer(&projected_triangle, clean, test_end, arm.1).is_empty()
            && !finditer(&triangle_step, clean, test_end, arm.1).is_empty()
        {
            projected.push((
                count.clone(),
                cursor.clone(),
                vec![
                    (decl_start, decl_end, vec![]),
                    (lo, hi, cs(&format!(
                        "{indent}{count} = {field};\n{indent}{cursor} += 4;\n"
                    ))),
                    (test_start, test_end, cs(&format!("{count} > 0"))),
                ],
            ));
        }
        let edits = vec![
            (decl_start, decl_end, vec![]),
            (
                lo,
                hi,
                cs(&format!(
                    "{indent}{count} = (u32)({field});\n{indent}{cursor} += 4;\n"
                )),
            ),
            (test_start, test_end, cs(&format!("(s32){count} > 0"))),
        ];
        out.push((cs(FAMILY), edit(source, &edits)));
        if !finditer(&quad_cursor, clean, test_end, arm.1).is_empty() {
            quad.push(edits);
        } else if !finditer(&triangle_cursor, clean, test_end, arm.1).is_empty() {
            triangle.push(edits);
        }
    }
    let mut combined = vec![];
    for group in [quad, triangle] {
        if group.len() != 2 {
            continue;
        }
        let edits: Vec<Edit> = group.into_iter().flatten().collect();
        out.push((cs(FAMILY), edit(source, &edits)));
        combined.extend(edits);
    }
    if combined.len() == 12 {
        out.push((cs(FAMILY), edit(source, &combined)));
    }
    if let [(first, cursor, first_edits), (second, second_cursor, second_edits)] =
        projected.as_slice()
    {
        if first == second && cursor == second_cursor {
            if let Some(mut edits) = signed_count_edits(clean, start, end, &arms, first, cursor) {
                edits.extend(first_edits.iter().cloned());
                edits.extend(second_edits.iter().cloned());
                out.push((cs(FAMILY), edit(source, &edits)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "retain_signed_face_run_count.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &text(args[2])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = concat!(
        "void f(int kind) {\nu8 *cursor;\nu32 saved;\ns32 count;\n",
        "switch (kind) {\ncase 1:\n{\n",
        "count = M2C_FIELD(cursor, s16 *, 2);\ncursor += 4;\nsaved = (u32) count;\n",
        "localFlags = tag & 0x60;\nif (count > 0) {\ndo {\nuse(cursor);\n",
        "} while (--saved > 0);\n}\n}\nbreak;\n}\n}",
    );

    const PROJECTED: &str = concat!(
        "void f(s32 *model) {\nu8 *cursor;\nu8 *cache;\ns16 *extra;\n",
        "u32 remaining;\ns32 total;\ns32 countA;\ns32 countB;\ns32 nextA;\ns32 nextB;\n",
        "if (total < 0) {\n    s32 length = -total;\n",
        "    extra = (s16 *)((u8 *)cursor + length * 8);\n    *model = length;\n",
        "    factor = *extra;\n    ++extra;\n",
        "    cursor = (u8 *)extra + length * 6 - (((length & 1) * 2) - 2);\n",
        "    remaining = 0;\n    if (length != 0) {\n        cache = &cacheStart;\n",
        "        do {\n            *cache++ = 0;\n            ++remaining;\n",
        "        } while (remaining < (u32)*model);\n    }\n}\n",
        "switch (kind) {\ncase 1:\n{\n",
        "countA = M2C_FIELD(cursor, s16 *, 2);\ncursor += 4;\nremaining = (u32) countA;\n",
        "if (countA > 0) {\ndo {\nFace *a = (Face *)cursor;\nuse(a);\n",
        "cursor += 0xC;\nnextA = remaining - 1;\nremaining = nextA;\n",
        "} while (nextA > 0);\n}\n}\nbreak;\ncase 2:\n{\n",
        "countB = M2C_FIELD(cursor, s16 *, 2);\ncursor += 4;\nremaining = (u32) countB;\n",
        "if (countB > 0) {\ndo {\nFace *b = (Face *)cursor;\nuse(b);\n",
        "cursor += 0xC;\nnextB = remaining - 1;\nremaining = nextB;\n",
        "} while (nextB > 0);\n}\n}\nbreak;\n}\n}\n",
    );

    fn signed_projected(source: &str) -> Option<String> {
        variants(&cs(source), &cs("f"), &cs(FIELD))
            .into_iter()
            .map(|(_, child)| spelling(&child))
            .find(|child| child.contains("\ns32 remaining;"))
    }

    #[test]
    fn uses_the_signed_count_in_both_projected_runs() {
        let result = signed_projected(PROJECTED).expect("signed shared count");
        assert_eq!(result.matches("if (remaining > 0)").count(), 2);
        assert_eq!(
            result.matches("remaining = M2C_FIELD(cursor, s16 *, 2);").count(),
            2,
        );
        assert!(result.contains("while ((u32)remaining < (u32)*model)"));
        assert!(!result.contains("s32 countA;"));
        assert!(!result.contains("s32 countB;"));
    }

    #[test]
    fn keeps_unsigned_storage_when_count_bounds_are_unproved() {
        for source in [
            PROJECTED.replace("use(a);", "use(a, remaining);"),
            PROJECTED.replace("++remaining;", "remaining += 2;"),
            PROJECTED.replace("s32 total;", "s64 total;"),
            PROJECTED.replace("} while (nextA > 0);", "} while (nextA != 0);"),
            PROJECTED.replace("if (countA > 0)", "if (countA >= 0)"),
            PROJECTED.replace("use(a);", "case 10:\nuse(a);"),
            PROJECTED.replace("u8 *cache;", "u8 *cache;\ngoto inner;")
                .replace("use(a);", "inner:\nuse(a);"),
        ] {
            assert!(signed_projected(&source).is_none(), "{source}");
        }
    }

    #[test]
    fn retains_the_header_count_with_its_signed_entry_check() {
        let children = variants(&cs(SOURCE), &cs("f"), &cs(FIELD));
        assert_eq!(children.len(), 1);
        let result = spelling(&children[0].1);
        assert!(result.contains("saved = (u32)(M2C_FIELD(cursor, s16 *, 2));\ncursor += 4;"));
        assert!(result.contains("if ((s32)saved > 0)"));
        assert!(!result.contains("s32 count;"));
        let volatile_cursor = SOURCE.replace("u8 *cursor;", "u8 *volatile cursor;");
        let count_used = SOURCE.replace("use(cursor);", "use(cursor, count);");
        for bad in [volatile_cursor, count_used] {
            assert!(variants(&cs(&bad), &cs("f"), &cs(FIELD)).is_empty());
        }
    }
}
