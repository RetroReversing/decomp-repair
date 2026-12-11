//! Give a single-precision quotient and converted factor distinct temporaries.
//! SN GCC 2.7.2 can assign both source registers independently from the
//! product destination when the two operands enter the multiply as locals.

use super::compound_operand_split::split;
use super::integer_repair_support::{edit, locals_for, view_with_defines, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use crate::scan::unwrap_parens;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_quotient_product_operands",
    families: &["float_quotient_product_operands"],
    needs: &["source", "name"],
    order: 124,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

type Child = (Vec<char>, Vec<char>);

pub fn variants(source: &[char], name: &[char]) -> Vec<Child> {
    let Some((part, _)) = view_with_defines(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let names = ["productQuotient", "productFactor"];
    if names
        .iter()
        .any(|n| re(&format!(r"\b{n}\b")).search(source, 0).is_some())
    {
        return vec![];
    }
    let decl = re_m(&format!(r"^([ \t]*)(f32|float)\s+({IDENT})\s*;"));
    let floats = finditer(&decl, clean, part.opening + 1, part.end);
    let ints = locals_for(&part);
    let assign = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*([^;{{}}=]+);"));
    let cast = r"\(\s*(?:f32|float)\s*\)\s*";
    let cast_id = re(&format!(r"^{cast}({IDENT})$"));
    let cast_parenthesized = re(&format!(r"^{cast}\("));
    let mut children = Vec::new();

    for hit in finditer(&assign, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        if !matches!(
            clean[..start].iter().rev().find(|c| !c.is_whitespace()),
            Some(';' | '{' | '}')
        ) {
            continue;
        }
        let dest = group(clean, &hit, 2);
        let Some(dest_decl) = floats
            .iter()
            .find(|m| span(m, 0).1 < start && group(clean, m, 3) == dest)
        else {
            continue;
        };
        let expression = group(clean, &hit, 3);
        if expression != group(source, &hit, 3) {
            continue;
        }
        let Some((left, '*', factor)) = split(&unwrap_parens(expression)) else {
            continue;
        };
        let Some(factor_kind) = cast_id.match_at(&factor, 0) else {
            continue;
        };
        if !ints
            .iter()
            .any(|d| d.end < start && d.name(&part) == group(&factor, &factor_kind, 1))
        {
            continue;
        }
        let quotient = unwrap_parens(&left);
        let Some((numerator, '/', denominator)) = split(&quotient) else {
            continue;
        };
        if cast_parenthesized.match_at(&numerator, 0).is_none()
            || !floats
                .iter()
                .any(|m| span(m, 0).1 < start && group(clean, m, 3) == denominator)
        {
            continue;
        }

        let text = |t: &[char]| t.iter().collect::<String>();
        let indent = text(group(clean, &hit, 1));
        let decl_indent = text(group(clean, dest_decl, 1));
        let ty = text(group(clean, dest_decl, 2));
        let (quotient, factor, dest) = (text(&quotient), text(&factor), text(dest));
        let [q, f] = names;
        let declare = format!("\n{decl_indent}{ty} {q};\n{decl_indent}{ty} {f};");
        let block = format!(
            "{indent}{q} = {quotient};\n{indent}{f} = {factor};\n{indent}{dest} = {q} * {f};"
        );
        let declare_at = span(dest_decl, 0).1;
        let code = edit(
            source,
            &[
                (declare_at, declare_at, cs(&declare)),
                (start, end, cs(&block)),
            ],
        );
        children.push((cs(REPAIR_META.module), code));
        if children.len() == 8 {
            break;
        }
    }

    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_quotient_product_operands.variants" => {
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

    const SOURCE: &str = "void render(void) {
    f32 result;
    f32 scale;
    s32 direction;
    direction = step();
    scale = zoom();
    if (needed()) {
        result = ((f32) ((items[0] + items[1]) * 2) / scale) * (f32) direction;
        draw(result);
    }
}";

    fn run(s: &str) -> Vec<String> {
        variants(&cs(s), &cs("render"))
            .into_iter()
            .map(|(_, c)| c.into_iter().collect())
            .collect()
    }

    #[test]
    fn stages_independent_float_operands() {
        let out = run(SOURCE);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("f32 result;\n    f32 productQuotient;\n    f32 productFactor;"));
        assert!(out[0].contains("productQuotient = (f32) ((items[0] + items[1]) * 2) / scale;"));
        assert!(out[0].contains("productFactor = (f32) direction;"));
        assert!(out[0].contains("result = productQuotient * productFactor;"));
    }

    #[test]
    fn accepts_local_object_aliases() {
        let source = SOURCE
            .replace(
                "    scale = zoom();",
                "#define fontWidth items[0]\n    scale = zoom();",
            )
            .replace("items[0] + items[1]", "fontWidth + items[1]");
        assert_eq!(run(&source).len(), 1);
    }

    #[test]
    fn skips_double_arithmetic_and_unbraced_controlling_statements() {
        assert!(run(&SOURCE.replace("f32 scale", "f64 scale")).is_empty());
        let unbraced = SOURCE
            .replace("if (needed()) {", "if (needed())")
            .replace("    }\n}", "}");
        assert!(run(&unbraced).is_empty());
    }
}
