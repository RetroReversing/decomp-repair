//! Keep the first two triangle depth inputs in their signed-halfword type, or publish the average before the bounds.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "narrow_triangle_depth_inputs";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 126,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(text: &[char]) -> String {
    text.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "/ 12") && !contains(source, "/ 0xC") && !contains(source, "/12") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = part.body();
    if re(r"\b(?:sizeof|__alignof__|_Alignof|typeof|__typeof__|_Generic|asm|__asm__)\b")
        .search(body, 0)
        .is_some()
    {
        return vec![];
    }

    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    let typedef = re(&format!(
        r"\btypedef\s+struct(?:\s+{IDENT})?\s*\{{([^{{}}]*)\}}[ \t\r\n]*({IDENT})\s*;"
    ));
    let members = re(&format!(
        r"^\s*(?:s16|short|signed\s+short)\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*$"
    ));
    let pointers = |object: &str| {
        re_m(&format!(
            r"^[ \t]*extern\s+(?:const\s+)?({IDENT})\s*\*\s*{object}\s*;"
        ))
    };
    let macro_mentions = |word: &str| {
        let pattern = re_m(&format!(r"^[ \t]*#[ \t]*define\b[^\n]*\b{word}\b"));
        pattern.search(&context, 0).is_some() || pattern.search(body, 0).is_some()
    };
    let owner = |object: &str, field: &str| -> Option<String> {
        if macro_mentions(object)
            || !super::loaded_byte_repairs::declarators(body, &cs(object)).is_empty()
        {
            return None;
        }
        let declarations = pointers(object).find_all(&context);
        let [decl] = declarations.as_slice() else {
            return None;
        };
        // The named pointer must be declared at file scope, even when other
        // records have an unrelated field with the same spelling.
        let declared_at = span(decl, 0).0;
        if crate::scan::brace_balance(&context, 0, declared_at as isize) != Some(0) {
            return None;
        }
        let type_name = group(&context, decl, 1);
        let records: Vec<_> = typedef
            .find_all(&context)
            .into_iter()
            .filter(|hit| group(&context, hit, 2) == type_name)
            .collect();
        let [record] = records.as_slice() else {
            return None;
        };
        let fields = group(&context, record, 1);
        if fields.contains(&'#') {
            return None;
        }
        let is_halfword = fields.split(|&ch| ch == ';').any(|line| {
            members.search(line, 0).is_some_and(|member| {
                string(group(line, &member, 1))
                    .split(',')
                    .any(|word| word.trim() == field)
            })
        });
        (is_halfword && !macro_mentions(&string(type_name))).then(|| string(type_name))
    };
    let binding = |word: &str, first_use: usize| -> Option<(usize, usize)> {
        let declaration = re_m(&format!(
            r"^[ \t]*(s32|int|signed[ \t]+int)[ \t]+{word}[ \t]*;"
        ));
        let seen = finditer(&declaration, clean, part.opening + 1, first_use);
        let [decl] = seen.as_slice() else { return None };
        let use_count = re(&format!(r"(?<![\w.>]){word}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)"))
            .find_all(body)
            .len();
        let changed = re(&format!(
            r"(?:\+\+|--)\s*\b{word}\b|\b{word}\b\s*(?:\+\+|--)|(?<!&)&(?!&)\s*(?:\(\s*)*\b{word}\b"
        ));
        let at = span(decl, 0).0;
        if use_count != 1
            || changed.search(body, 0).is_some()
            || macro_mentions(word)
            || crate::scan::brace_balance(clean, part.opening as isize, at as isize) != Some(1)
            || super::loaded_byte_repairs::declarators(body, &cs(word)).len() != 1
            || super::loaded_byte_repairs::complex_declarator(body, &cs(word))
        {
            return None;
        }
        Some(span(decl, 1))
    };

    let plain_local = |word: &str, before: usize| {
        if macro_mentions(word)
            || super::loaded_byte_repairs::declarators(body, &cs(word)).len() != 1
            || super::loaded_byte_repairs::complex_declarator(&clean[part.opening + 1..before], &cs(word))
        {
            return false;
        }
        let declaration = re_m(&format!(
            r"^[ \t]*(?:s16|s32|short|int|signed[ \t]+(?:short|int))[ \t]+{word}[ \t]*;"
        ));
        let escaped = re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*\b{word}\b"));
        let seen = finditer(&declaration, clean, part.opening + 1, before);
        seen.len() == 1
            && crate::scan::brace_balance(clean, part.opening as isize, span(&seen[0], 0).0 as isize) == Some(1)
            && escaped.search(body, 0).is_none()
    };

    let shape = re_m(&format!(
        concat!(
            r"^[ \t]*({i})\s*=\s*({i})->({i});[ \t]*\r?\n",
            r"[ \t]*({i})\s*=\s*({i})->\3;[ \t]*\r?\n",
            r"[ \t]*({i})\s*=\s*({i})->\3;[ \t]*\r?\n",
            r"([ \t]*({i})\s*=\s*\1;[ \t]*\r?\n",
            r"[ \t]*({i})\s*=\s*\4;[ \t]*\r?\n)",
            r"([ \t]*({i})\s*=\s*\([ \t]*\1[ \t]*\+[ \t]*\4[ \t]*\+[ \t]*\6[ \t]*\)[ \t]*/[ \t]*(?:12|0[xX][cC]);)"
        ),
        i = IDENT
    ));
    let mut narrower: Vec<Edit> = Vec::new();
    let mut earlier: Vec<Edit> = Vec::new();
    for hit in finditer(&shape, clean, part.opening + 1, part.end) {
        let word = |n| string(group(clean, &hit, n));
        let (a, b, c, field) = (word(1), word(4), word(6), word(3));
        if a == b || a == c || b == c || macro_mentions(&field) {
            continue;
        }
        let Some(ty) = owner(&word(2), &field) else {
            continue;
        };
        if owner(&word(5), &field).as_ref() != Some(&ty)
            || owner(&word(7), &field).as_ref() != Some(&ty)
        {
            continue;
        }
        let before = span(&hit, 0).0;
        if let (Some(first), Some(second)) = (binding(&a, before), binding(&b, before)) {
            for (lo, hi) in [first, second] {
                narrower.push((lo, hi, cs("s16")));
            }
        }
        let locals = [&a, &b, &c, &word(9), &word(10), &word(12)];
        if locals.iter().collect::<std::collections::BTreeSet<_>>().len() != locals.len()
            || !locals.iter().all(|local| plain_local(local, before))
        {
            continue;
        }
        let (setup_start, setup_end) = span(&hit, 8);
        let (average_start, average_end) = span(&hit, 11);
        let Some(newline) = clean[average_end..part.end].iter().position(|&ch| ch == '\n') else { continue };
        let tail = &source[average_end..average_end + newline];
        if !tail.iter().all(|ch| ch.is_whitespace()) {
            continue;
        }
        let end = average_end + newline + 1;
        let mut moved = source[average_start..end].to_vec();
        moved.extend_from_slice(&source[setup_start..setup_end]);
        earlier.push((setup_start, end, moved));
    }
    [narrower, earlier].into_iter().filter(|edits| !edits.is_empty())
        .map(|edits| (cs(FAMILY), edit(source, &edits))).collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "narrow_triangle_depth_inputs.variants" {
        return None;
    };
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, code)| tuple(&[s(family), s(code)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef struct { s32 z; } World;\ntypedef struct { s16 x, y, z; int color; } Vertex;\n        extern Vertex *v0;\nextern Vertex *v1;\nextern Vertex *v2;";
    const SOURCE: &str = "void draw(void) {\n        s32 first;\n    s32 second;\n    s32 third;\n    s32 lo;\n    s32 hi;\n    s32 average;\n        first = v0->z;\n    second = v1->z;\n    third = v2->z;\n    lo = first;\n    hi = second;\n        average = (first + second + third) / 12;\n    emit(lo, hi, average);\n}";

    #[test]
    fn narrows_the_two_bounds_as_one_candidate() {
        let children = variants(&cs(SOURCE), &cs("draw"), &cs(HEADER));
        assert_eq!(children.len(), 2);
        let c = string(&children[0].1);
        assert!(c.contains("s16 first;") && c.contains("s16 second;") && c.contains("s32 third;"));
    }

    #[test]
    fn publishes_the_average_before_independent_bounds() {
        let expected = SOURCE.replace(
            "    lo = first;\n    hi = second;\n        average = (first + second + third) / 12;",
            "        average = (first + second + third) / 12;\n    lo = first;\n    hi = second;",
        );
        assert!(variants(&cs(SOURCE), &cs("draw"), &cs(HEADER)).contains(&(cs(FAMILY), cs(&expected))));
        for (a, b) in [("lo = first;", "average = first;"), ("emit(lo", "emit(&lo")] {
            let changed = SOURCE.replace(a, b);
            let declined = expected.replace(a, b);
            assert!(!variants(&cs(&changed), &cs("draw"), &cs(HEADER)).contains(&(cs(FAMILY), cs(&declined))));
        }
    }

    #[test]
    fn respects_member_owner_and_only_changes_value_preserving_locals() {
        let header = HEADER.replace(
            "extern Vertex *v1;",
            "typedef struct { s32 z; } Other;\nextern Other *v1;",
        );
        assert!(variants(&cs(SOURCE), &cs("draw"), &cs(&header)).is_empty());
        for replacement in [
            "emit(&first, hi, average);",
            "first = 0x10000;",
            "emit(sizeof first, hi, average);",
        ] {
            let c = SOURCE.replace("emit(lo, hi, average);", replacement);
            let candidates = variants(&cs(&c), &cs("draw"), &cs(HEADER));
            assert!(!candidates.iter().any(|(_, candidate)| string(candidate).contains("s16 first;")));
        }
    }
}
