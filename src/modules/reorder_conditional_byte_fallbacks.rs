//! Exchange adjacent scalar byte initializations in a mixed scalar/record fallback.
//! A shared literal can still change the order and lifetime of GCC's allocated outputs.
use std::collections::BTreeSet;

use super::integer_repair_support::{edit, locals_for, view, IDENT, NUMBER};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "reorder_conditional_byte_fallbacks";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 110,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(function) = view(source, name) else { return vec![] };
    if !contains(function.body(), "} else if") {
        return vec![];
    }
    let header = super::csource::blank(header);
    let clean = &function.clean;
    let context = [&header[..], &['\n'], &clean[..]].concat();
    if contains(&context, "##") || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some() {
        return vec![];
    }
    let macro_names = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = macro_names.find_all(&context).iter()
        .map(|hit| group(&context, hit, 1).to_vec()).collect();
    let byte_aliases = re(r"\btypedef\b[^;{}]*\bu8\s*;").find_all(&context);
    if macros.contains(&cs("u8")) || byte_aliases.len() != 1
        || re(r"\btypedef\s+unsigned\s+char\s+u8\s*;").search(&context, 0).is_none()
    {
        return vec![];
    }
    let block = re_m(&format!(concat!(
        r"^[ \t]*\}}[ \t]*else[ \t]+if[ \t]*\([^\n]+\)[ \t]*\{{[ \t]*\r?\n",
        r"((?:[ \t]*{id}(?:\.{id})?[ \t]*=[ \t]*{num};[ \t]*\r?\n){{4}})",
        r"[ \t]*\}}"
    ), id = IDENT, num = NUMBER));
    let write = re_m(&format!(r"^[ \t]*({IDENT})(?:\.({IDENT}))?[ \t]*=[ \t]*({NUMBER});[ \t]*\r?\n"));
    let mut candidates = vec![];
    for site in finditer(&block, clean, function.opening + 1, function.end) {
        let (start, end) = span(&site, 1);
        if source[start..end] != clean[start..end] {
            continue;
        }
        let writes = finditer(&write, clean, start, end);
        let [first, second, third, fourth] = writes.as_slice() else { continue };
        let objects: BTreeSet<_> = writes.iter().map(|hit| group(clean, hit, 1)).collect();
        let literal = group(clean, first, 3);
        if objects.len() != 4 || writes.iter().any(|hit| group(clean, hit, 3) != literal)
            || writes.iter().filter(|hit| hit[4].is_some()).count() != 2
        {
            continue;
        }
        let scalar_pair = [[first, second], [second, third], [third, fourth]].into_iter()
            .find(|pair| pair.iter().all(|hit| hit[4].is_none()));
        let Some([left, right]) = scalar_pair else { continue };
        if ![left, right].into_iter().all(|hit| {
            let token = group(clean, hit, 1);
            let identifier: String = token.iter().collect();
            // Reject other declaration spellings for either moved destination.
            let declarations = re(&format!(
                r"\b{IDENT}[ \t]+\**[ \t]*{identifier}[ \t]*(?=[;=,\[])"
            ));
            let multiple = re_m(&format!(
                r"^[ \t]*{IDENT}[ \t]+[^;(){{}}\n]*,[ \t]*\**[ \t]*{identifier}[ \t]*(?=[;=,\[])"
            ));
            !macros.contains(token) && multiple.search(function.body(), 0).is_none()
                && locals_for(&function).iter().any(|decl| {
                    decl.start < start && decl.name(&function) == token && decl.type_(&function) == cs("u8")
                        && clean[function.opening + 1..decl.start].iter().fold(0i32, |depth, c| {
                            depth + i32::from(*c == '{') - i32::from(*c == '}')
                        }) == 0
                })
                && declarations.find_all(function.body()).len() == 1
        }) {
            continue;
        }
        let (lo, mid) = span(left, 0);
        let (right_start, hi) = span(right, 0);
        assert_eq!(mid, right_start);
        let swapped = source[mid..hi].iter().chain(&source[lo..mid]).copied().collect();
        candidates.push((cs(FAMILY), edit(source, &[(lo, hi, swapped)])));
    }
    candidates
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "reorder_conditional_byte_fallbacks.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: &str = concat!(
        "void draw(int mode, int depth) {\n",
        "u8 a;\nu8 b;\nstruct { u8 value; } c;\nstruct { u8 value; } d;\n",
        "if (depth) {\nread(&c, &d);\n} else if (mode) {\n",
        "a = 176;\nb = 176;\nc.value = 176;\nd.value = 176;\n}\n",
        "consume(a, b, c.value, d.value);\n}\n",
    );

    fn run(source: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("draw"), &cs(&format!("typedef unsigned char u8;\n{header}")))
    }

    #[test]
    fn swaps_only_adjacent_scalar_byte_stores() {
        let result = run(INPUT, "");
        assert_eq!(result, vec![(cs(FAMILY), cs(&INPUT.replace("a = 176;\nb = 176;", "b = 176;\na = 176;")))]);
    }

    #[test]
    fn requires_independent_ordinary_byte_destinations_and_one_literal() {
        for (old, new) in [
            ("u8 a;", "volatile u8 a;"),
            ("u8 a;", "static u8 a;"),
            ("a = 176;", "a = 1;"),
            ("b = 176;", "a = 176;"),
            ("read(&c, &d);", "read(&a, &d);"),
            ("if (depth)", "volatile int a;\nif (depth)"),
        ] {
            assert!(run(&INPUT.replace(old, new), "").is_empty(), "{new}");
        }
        assert!(run(INPUT, "#define a write_through_pointer").is_empty());
        assert!(run(INPUT, "typedef volatile unsigned char u8;").is_empty());
    }
}
