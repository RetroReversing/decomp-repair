//! Keep the first two triangle depth inputs in their signed-halfword type.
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

    let shape = re_m(&format!(
        concat!(
            r"^[ \t]*({i})\s*=\s*({i})->({i});[ \t]*\r?\n",
            r"[ \t]*({i})\s*=\s*({i})->\3;[ \t]*\r?\n",
            r"[ \t]*({i})\s*=\s*({i})->\3;[ \t]*\r?\n",
            r"[ \t]*{i}\s*=\s*\1;[ \t]*\r?\n",
            r"[ \t]*{i}\s*=\s*\4;[ \t]*\r?\n",
            r"[ \t]*{i}\s*=\s*\([ \t]*\1[ \t]*\+[ \t]*\4[ \t]*\+[ \t]*\6[ \t]*\)[ \t]*/[ \t]*(?:12|0[xX][cC]);"
        ),
        i = IDENT
    ));
    let mut edits: Vec<Edit> = Vec::new();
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
        let (Some(first), Some(second)) = (binding(&a, before), binding(&b, before)) else {
            continue;
        };
        for location in [first, second] {
            edits.push((location.0, location.1, cs("s16")));
        }
    }
    if edits.is_empty() {
        vec![]
    } else {
        vec![(cs(FAMILY), edit(source, &edits))]
    }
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
        assert_eq!(children.len(), 1);
        let c = string(&children[0].1);
        assert!(c.contains("s16 first;") && c.contains("s16 second;") && c.contains("s32 third;"));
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
            assert!(variants(&cs(&c), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }
}
