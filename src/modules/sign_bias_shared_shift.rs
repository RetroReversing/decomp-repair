//! Split a signed quotient's conditional bias into two assignments followed by a shared shift.
//! SN GCC 2.7.2 can otherwise move an early shift into the sign test's delay
//! slot and repeat the shift on the negative path.

use super::integer_repair_support::{edit, integer, locals_for, view_with_defines, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sign_bias_shared_shift",
    families: &["sign_bias_shared_shift"],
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
    let declaration = locals_for(&part);
    let assign = re_m(&format!(
        r"^([ \t]+)({IDENT})\s*=\s*\(\s*\(\s*\(\s*({IDENT})\s*<\s*0\s*\)\s*\?\s*\3\s*\+\s*({NUMBER})\s*:\s*\3\s*\)\s*>>\s*({NUMBER})\s*\)\s*\+\s*({NUMBER})\s*;"
    ));
    let mut children = Vec::new();
    for hit in finditer(&assign, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        if clean[start..end] != source[start..end]
            || !matches!(
                clean[..start].iter().rev().find(|c| !c.is_whitespace()),
                Some(';' | '{' | '}')
            )
        {
            continue;
        }
        let get = |n| group(clean, &hit, n);
        let Some(shift) = integer(get(5)) else {
            continue;
        };
        if !(1..=30).contains(&shift) || integer(get(4)) != Some((1 << shift) - 1) {
            continue;
        }
        if [4, 5].iter().any(|&n| {
            let token = get(n);
            token.last().is_some_and(|ch| "ulUL".contains(*ch))
                || (token.len() > 1 && token[0] == '0' && !matches!(token[1], 'x' | 'X'))
        }) || ![get(2), get(3)].iter().all(|n| {
            declaration
                .iter()
                .any(|d| d.end < start && d.name(&part) == *n && d.type_(&part) == cs("s32"))
        }) {
            continue;
        }
        let str_ = |n| get(n).iter().collect::<String>();
        let (indent, dst, input, bias, shift, offset) =
            (str_(1), str_(2), str_(3), str_(4), str_(5), str_(6));
        let replacement = [
            format!("if ({input} >= 0) {{"),
            format!("    {dst} = {input};"),
            "} else {".to_string(),
            format!("    {dst} = {input} + {bias};"),
            "}".to_string(),
            format!("{dst} = ({dst} >> {shift}) + {offset};"),
        ]
        .iter()
        .map(|line| format!("{indent}{line}"))
        .collect::<Vec<_>>()
        .join("\n");
        children.push((
            cs(REPAIR_META.module),
            edit(source, &[(start, end, cs(&replacement))]),
        ));
        if children.len() == 6 {
            break;
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sign_bias_shared_shift.variants" => {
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

    const SOURCE: &str = "void draw(void) {
    s32 width;
    s32 quotient;
    width = row_width();
    if (shade()) {
        quotient = (((width < 0) ? width + 3 : width) >> 2) + 0x7FF;
        emit(quotient);
    }
}";

    fn run(s: &str) -> Vec<String> {
        variants(&cs(s), &cs("draw"))
            .into_iter()
            .map(|(_, c)| c.into_iter().collect())
            .collect()
    }

    #[test]
    fn both_sign_paths_share_the_shift() {
        let result = run(SOURCE);
        assert_eq!(result.len(), 1);
        assert!(result[0].contains("if (width >= 0) {"));
        assert!(result[0].contains("quotient = width;\n        } else {"));
        assert!(result[0].contains("quotient = width + 3;\n        }"));
        assert!(result[0].contains("quotient = (quotient >> 2) + 0x7FF;"));
    }

    #[test]
    fn skips_unsigned_values_and_an_unrelated_bias() {
        assert!(run(&SOURCE.replace("s32 width", "u32 width")).is_empty());
        assert!(run(&SOURCE.replace("width + 3", "width + 2")).is_empty());
    }
}
