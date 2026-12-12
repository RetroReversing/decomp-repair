//! Read three whole packed screen coordinates through their scalar type.
//! The direct reads keep the byte offsets shared with the preceding vertex stores on SN GCC.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "packed_screen_word_loads";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn as_string(chars: &[char]) -> String {
    chars.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->") {
        return vec![];
    }
    let Some((start, end)) = find(source, name) else {
        return vec![];
    };
    let clean = blank(source);
    let declarations = [&clean[..start], &blank(header)].concat();
    if !contains(&declarations, "union") {
        return vec![];
    }
    let triple = re(&format!(
        concat!(
            r"\b({i})\s*\(\s*",
            r"\(\(\s*({i})\s*\*\s*\)\s*\(\s*({i})\s*\+\s*\(\s*u8\s*\*\s*\)\s*&\s*({i})\s*\)\s*\)\s*->\s*({i})\s*,\s*",
            r"\(\(\s*\2\s*\*\s*\)\s*\(\s*({i})\s*\+\s*\(\s*u8\s*\*\s*\)\s*&\s*\4\s*\)\s*\)\s*->\s*\5\s*,\s*",
            r"\(\(\s*\2\s*\*\s*\)\s*\(\s*({i})\s*\+\s*\(\s*u8\s*\*\s*\)\s*&\s*\4\s*\)\s*\)\s*->\s*\5\s*\)\s*>\s*0\b"
        ),
        i = IDENT,
    ));
    finditer(&triple, &clean, start, end)
        .into_iter()
        .filter_map(|hit| {
            let callee = as_string(group(&clean, &hit, 1));
            let union = as_string(group(&clean, &hit, 2));
            let base = as_string(group(&clean, &hit, 4));
            let member = as_string(group(&clean, &hit, 5));
            let definition = re(&format!(
                r"\btypedef\s+union\s*(?:{IDENT}\s*)?\{{\s*(s32|u32)\s+{member}\s*;(?:[^{{}}]|\{{[^{{}}]*\}})*\}}\s*{union}\s*;"
            ));
            let plain_extern = re(&format!(r"\bextern\s+{union}\s+{base}\s*;"));
            let macro_callee = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{callee}\b"));
            if plain_extern.search(&declarations, 0).is_none()
                || macro_callee.search(header, 0).is_some()
                || macro_callee.search(source, 0).is_some()
            {
                return None;
            }
            let union_def = definition.search(&declarations, 0)?;
            let word = as_string(group(&declarations, &union_def, 1));
            let args = [3, 6, 7].map(|offset| {
                let name = as_string(group(&clean, &hit, offset));
                format!("*({word} *)((u8 *)&{base} + {name})")
            });
            let (lo, hi) = span(&hit, 0);
            let new = format!("{callee}({}) > 0", args.join(", "));
            Some((cs(FAMILY), edit(source, &[(lo, hi, cs(&new))])))
        })
        .take(4)
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "packed_screen_word_loads.variants" {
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

    const DECLARATIONS: &str =
        "typedef union { s32 value; struct { s16 x, y; } pair; } Screen;         extern Screen points;";
    const SOURCE: &str = concat!(
        "int draw(int a, int b, int c) { return ",
        "winding(((Screen *)(a + (u8 *)&points))->value, ",
        "((Screen *)(b + (u8 *)&points))->value, ",
        "((Screen *)(c + (u8 *)&points))->value) > 0; }"
    );

    fn candidates(input: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(input), &cs("draw"), &cs(header))
    }

    #[test]
    fn rewrites_one_complete_argument_group() {
        let results = candidates(SOURCE, DECLARATIONS);
        assert_eq!(results.len(), 1);
        assert_eq!(
            as_string(&results[0].1),
            concat!(
                "int draw(int a, int b, int c) { return winding(",
                "*(s32 *)((u8 *)&points + a), *(s32 *)((u8 *)&points + b), ",
                "*(s32 *)((u8 *)&points + c)) > 0; }"
            )
        );
    }

    #[test]
    fn also_reads_a_typedef_in_the_candidate() {
        assert_eq!(candidates(&format!("{DECLARATIONS}\n{SOURCE}"), "").len(), 1);
    }

    #[test]
    fn preserves_the_unsigned_word_type() {
        let results = candidates(SOURCE, &DECLARATIONS.replace("s32", "u32"));
        assert!(as_string(&results[0].1).contains("*(u32 *)"));
    }

    #[test]
    fn requires_the_same_confirmed_union_and_base_for_all_arguments() {
        let mixed = SOURCE.replacen("&points", "&other", 1);
        assert!(candidates(&mixed, DECLARATIONS).is_empty());
        for wrong in [
            DECLARATIONS.replace("union", "struct"),
            DECLARATIONS.replace("s32 value", "s16 value"),
            DECLARATIONS.replace("extern Screen points", "extern volatile Screen points"),
        ] {
            assert!(candidates(SOURCE, &wrong).is_empty());
        }
    }

    #[test]
    fn skips_preprocessor_callees() {
        let header = format!("{DECLARATIONS}\n#define winding(a,b,c) helper(a,b,c)");
        assert!(candidates(SOURCE, &header).is_empty());
    }
}
