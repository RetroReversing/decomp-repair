//! Commute an integer offset and a floating coordinate at an integer store.
//! GCC can choose different FP registers and schedule neighboring conversions
//! differently. The integer conversion makes a NaN result undefined either way.
use super::csource::blank;
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::mask_shift_for_byte_stores::macro_mentions;
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "commute_float_sum_before_integer_store";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 166,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(text: &[char]) -> String {
    text.iter().collect()
}

fn binding(body: &[char], name: &str) -> Option<(String, bool)> {
    let pattern = re(&format!(
        r"\b({IDENT}(?:[ \t]+{IDENT})*)[ \t]+(\*?[ \t]*){name}[ \t]*(?=[;=,\[])"
    ));
    let found = pattern.find_all(body);
    let [hit] = found.as_slice() else {
        return None;
    };
    Some((
        spelling(group(body, hit, 1)),
        group(body, hit, 2).contains(&'*'),
    ))
}

fn integer_member(context: &[char], record: &str, member: &str) -> bool {
    let alias = re(&format!(
        r"\btypedef\s+struct(?:\s+{IDENT})?\s*\{{([^{{}}]*)\}}\s*{record}\s*;"
    ));
    let aliases = alias.find_all(context);
    let [hit] = aliases.as_slice() else {
        return false;
    };
    let field = re(&format!(
        r"(?:^|;)\s*(?:s16|short|signed\s+short)\s+{member}\s*\[\s*[0-9]+\s*\]\s*;"
    ));
    field.search(group(context, hit, 1), 0).is_some()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = &part.clean[part.opening..part.end];
    let mut context = spelling(header);
    context.push('\n');
    context.extend(source.iter());
    let context = blank(&cs(&context.replace("\\\n", "")));
    if re_m(r"##|\b(?:asm|__asm__|volatile)\b|^[ \t]*#[ \t]*include\b")
        .search(&context, 0)
        .is_some()
    {
        return vec![];
    }
    let typedefs = re(r"\btypedef\s+[^;{}]+\b(?:f32|s16|s32)\s*;");
    if typedefs.find_all(&context).iter().any(|hit| {
        let text = spelling(group(&context, hit, 0));
        let plain = text.replace(';', " ;");
        let canonical = plain.split_whitespace().collect::<Vec<_>>().join(" ");
        !matches!(
            canonical.as_str(),
            "typedef float f32 ;"
                | "typedef short s16 ;"
                | "typedef signed short s16 ;"
                | "typedef int s32 ;"
                | "typedef signed int s32 ;"
        )
    }) {
        return vec![];
    }
    let locals = locals_for(&part);
    let atom = format!(r"{IDENT}(?:[ \t]*\[[ \t]*[0-9]+[ \t]*\])?");
    let sum = re_m(&format!(
        r"^[ \t]*({IDENT})->({IDENT})[ \t]*\[[ \t]*[0-9]+[ \t]*\][ \t]*=[ \t]*({atom})[ \t]*\+[ \t]*({atom})[ \t]*;"
    ));
    let indexed = re(&format!(r"^({IDENT})[ \t]*\["));
    let mut children = vec![];
    for hit in finditer(&sum, &part.clean, part.opening + 1, part.end) {
        let left = group(&part.clean, &hit, 3);
        let right = group(&part.clean, &hit, 4);
        let (coordinate, offset) = match (indexed.search(left, 0), indexed.search(right, 0)) {
            (Some(m), None) => (group(left, &m, 1), right),
            (None, Some(m)) => (group(right, &m, 1), left),
            _ => continue,
        };
        let (start, end) = span(&hit, 0);
        if !locals.iter().any(|decl| {
            decl.end < start
                && decl.name(&part) == offset
                && matches!(
                    spelling(decl.type_(&part)).as_str(),
                    "s32" | "int" | "signed int"
                )
        }) {
            continue;
        }

        let array = spelling(coordinate);
        let array_decl = re(&format!(
            r"\b(?:f32|float)[ \t]+{array}[ \t]*\[[ \t]*[0-9]+[ \t]*\][ \t]*;"
        ));
        if !matches!(binding(body, &array), Some((ty, false)) if ty == "f32" || ty == "float")
            || array_decl
                .search(&part.clean[part.opening..start], 0)
                .is_none()
        {
            continue;
        }
        let pointer = spelling(group(&part.clean, &hit, 1));
        let member = spelling(group(&part.clean, &hit, 2));
        let Some((record, true)) = binding(body, &pointer) else {
            continue;
        };
        if !integer_member(&context, &record, &member)
            || [&array, &spelling(offset), &pointer, &member, &record]
                .iter()
                .any(|word| macro_mentions(&context, word))
            || ["f32", "s16", "s32"]
                .iter()
                .any(|ty| macro_mentions(&context, ty))
        {
            continue;
        }

        let lhs = span(&hit, 3);
        let rhs = span(&hit, 4);
        let result = edit(
            source,
            &[
                (lhs.0, lhs.1, source[rhs.0..rhs.1].to_vec()),
                (rhs.0, rhs.1, source[lhs.0..lhs.1].to_vec()),
            ],
        );
        debug_assert!(end <= part.end);
        children.push((cs(FAMILY), result));
        if children.len() == 16 {
            break;
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "commute_float_sum_before_integer_store.variants" || args.len() != 3 {
        return None;
    }
    let children = variants(&text(args[0]), &text(args[1]), &text(args[2]));
    Some(list(&children, |(family, code)| {
        tuple(&[s(family), s(code)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "typedef struct { s16 ob[3]; } Vertex;\nvoid f(void) {\n    Vertex *v;\n    f32 p[3];\n    s32 offset;\n    v = getVertex();\n    p[1] = getPosition();\n    offset = getOffset();\n    v->ob[1] = offset + p[1];\n}\n";

    fn run(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &[])
    }

    #[test]
    fn commutes_a_pure_mixed_sum_at_an_integer_store() {
        let changed = SOURCE.replace("offset + p[1]", "p[1] + offset");
        assert_eq!(run(SOURCE), vec![(cs(FAMILY), cs(&changed))]);
        assert_eq!(run(&changed), vec![(cs(FAMILY), cs(SOURCE))]);
    }

    #[test]
    fn rejects_floating_destinations_shadows_and_operand_side_effects() {
        for source in [
            SOURCE.replace("s16 ob", "f32 ob"),
            format!("typedef float s16;\n{SOURCE}"),
            SOURCE.replace(
                "    offset = getOffset();",
                "    { float p[3]; }\n    offset = getOffset();",
            ),
            SOURCE.replace("offset + p[1]", "offset++ + p[1]"),
            SOURCE.replace("Vertex *v;", "volatile Vertex *v;"),
        ] {
            assert!(run(&source).is_empty(), "{source}");
        }
    }
}
