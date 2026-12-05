//! Split the sign extension of the second halfword around a single-pass
//! multiply. Legacy GCC can schedule the two halves across the HI/LO read.
use super::csource::blank;
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stage_multiply_sign_extension";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 169,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(text: &[char]) -> String {
    text.iter().collect()
}

fn top_level(text: &[char]) -> bool {
    text.iter().filter(|&&ch| ch == '{').count() == text.iter().filter(|&&ch| ch == '}').count()
}

fn fresh(context: &[char], prefix: &str) -> String {
    (0..)
        .map(|index| {
            if index == 0 {
                prefix.to_owned()
            } else {
                format!("{prefix}{index}")
            }
        })
        .find(|name| re(&format!(r"\b{name}\b")).search(context, 0).is_none())
        .unwrap()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let start = part.opening + 1;
    let body = part.body();
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    if re_m(r"\b(?:goto|asm|__asm|__asm__)\b|^[ \t]*#\s*include\b")
        .search(&context, 0)
        .is_some()
    {
        return vec![];
    }
    let definitions = re_m(&format!(r"^[ \t]*#\s*define[ \t]+({IDENT})")).find_all(&context);
    let macros: Vec<_> = definitions
        .iter()
        .map(|hit| group(&context, hit, 1))
        .collect();
    let locals = locals_for(&part);
    let assignment = re_m(&format!(
        r"^([ \t]+)({IDENT})[ \t]*=[ \t]*({IDENT})\([^;{{}}\n]*\);[ \t]*\n([ \t]+)for[ \t]*\([ \t]*;[ \t]*;[ \t]*\)[ \t]*\{{[ \t]*({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*\*[ \t]*({IDENT});[ \t]*break;[ \t]*\}}[ \t]*\n([ \t]+)({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*\*[ \t]*({IDENT});"
    ));
    let bits = fresh(&context, "signBits");
    let value = fresh(&context, "signedWord");
    let mut output = Vec::new();
    for hit in assignment.find_all(body) {
        let get = |index| group(body, &hit, index);
        let at = start + span(&hit, 0).0;
        let half = get(2);
        if !top_level(&part.clean[start..at])
            || half != get(11)
            || get(6) != get(10)
            || [get(5), get(6), get(7)].contains(&half)
            || [get(2), get(3), get(5), get(6), get(7), get(9)]
                .iter()
                .any(|word| macros.contains(word))
            || macros
                .iter()
                .any(|name| *name == cs("int") || *name == cs("unsigned"))
        {
            continue;
        }
        let Some(decl) = locals.iter().find(|d| {
            d.name(&part) == half
                && d.end < at
                && top_level(&part.clean[start..d.start])
                && re(r"\A(?:s16|short|signed\s+short)\Z")
                    .search(d.type_(&part), 0)
                    .is_some()
        }) else {
            continue;
        };
        // Do not infer the width of a shadowed or explicitly qualified local.
        let declaration = string(&part.clean[start..decl.start]);
        let before = declaration
            .rsplit([';', '{', '}'])
            .next()
            .unwrap_or("")
            .trim();
        if !before.is_empty() || macros.contains(&decl.type_(&part)) {
            continue;
        }
        let indent = string(get(1));
        let loop_start = start + span(&hit, 4).0;
        let second_start = start + span(&hit, 8).0;
        let (use_start, use_end) = span(&hit, 11);
        let declaration = cs(&format!(
            "\n{indent}unsigned int {bits};\n{indent}int {value};"
        ));
        let prefix = cs(&format!(
            "{indent}{bits} = (unsigned int){} << 16;\n",
            string(half)
        ));
        let suffix = cs(&format!("{indent}{value} = (int){bits} >> 16;\n"));
        output.push((
            cs(FAMILY),
            edit(
                source,
                &[
                    (decl.end, decl.end, declaration),
                    (loop_start, loop_start, prefix),
                    (second_start, second_start, suffix),
                    (start + use_start, start + use_end, cs(&value)),
                ],
            ),
        ));
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stage_multiply_sign_extension.variants" if args.len() == 3 => {
            let children = variants(&text(args[0]), &text(args[1]), &text(args[2]));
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

    const SOURCE: &str = "int f(int extent) {\n    s16 half;\n    int a, b, other;\n    other = first();\n    half = second();\n    for (;;) { a = extent * other; break; }\n    b = extent * half;\n    return b - a;\n}\n";

    #[test]
    fn stages_the_signed_halfword_around_the_independent_product() {
        let result = variants(&cs(SOURCE), &cs("f"), &[]);
        assert_eq!(result.len(), 1);
        assert!(string(&result[0].1).contains(
            "signBits = (unsigned int)half << 16;\n    for (;;) { a = extent * other; break; }\n    signedWord = (int)signBits >> 16;\n    b = extent * signedWord;"
        ));
    }

    #[test]
    fn rejects_unsigned_mutated_qualified_or_macro_operands() {
        for source in [
            SOURCE.replace("s16 half", "u16 half"),
            SOURCE.replace("s16 half", "volatile s16 half"),
            SOURCE.replace("a = extent * other", "half = extent * other"),
            SOURCE.replace("extent * other", "extent * half"),
        ] {
            assert!(variants(&cs(&source), &cs("f"), &[]).is_empty(), "{source}");
        }
        assert!(variants(
            &cs(SOURCE),
            &cs("f"),
            &cs("#define second() something_else()")
        )
        .is_empty());
    }
}
