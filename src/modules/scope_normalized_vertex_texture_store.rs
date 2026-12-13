//! Scope a normalized texture store between the position and neighboring texture writes.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "scope_normalized_vertex_texture_store";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 110,
    lanes: &["local", "beam"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->s = ") || !contains(source, "->t = ") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let context = [header, &['\n'], &clean[..function.opening]].concat();
    let define = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b"));
    let macros: BTreeSet<Text> = define
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    if macros.contains(&cs("do")) || macros.contains(&cs("while")) {
        return vec![];
    }

    let stores = re_m(&format!(
        concat!(
            r"^[ \t]*({id})->y[ \t]*=[^;{{}}\r\n]+;\r?\n",
            r"(([ \t]*)\1->s[ \t]*=[ \t]*({id})\([ \t]*({id})[ \t]*\);)(\r?\n)",
            r"[ \t]*\1->t[ \t]*=[ \t]*(?:\(s16\)[ \t]*)?{id};\r?\n"
        ),
        id = IDENT,
    ));
    let tokens = re(IDENT);
    let definition = |helper: &[char]| {
        let helper: String = helper.iter().collect();
        re(&format!(
            r"\bstatic\s+(?:__inline__|inline)\s+s16\s+{helper}\s*\(\s*(?:s16|s32)\s+{IDENT}\s*\)\s*\{{"
        ))
        .search(&context, 0)
        .is_some()
    };
    let mut children = Vec::new();
    for hit in finditer(&stores, clean, function.opening + 1, function.end) {
        let (start, end) = span(&hit, 2);
        let store = &source[start..end];
        let helper = group(clean, &hit, 4);
        if store != &clean[start..end]
            || !definition(helper)
            || tokens
                .find_all(store)
                .iter()
                .any(|m| macros.contains(group(store, m, 0)))
        {
            continue;
        }
        let indent = group(clean, &hit, 3);
        let newline = group(clean, &hit, 6);
        let replacement = [
            indent,
            &cs("do {"),
            newline,
            store,
            newline,
            indent,
            &cs("} while (0);"),
        ]
        .concat();
        children.push((cs(FAMILY), edit(source, &[(start, end, replacement)])));
        if children.len() == 24 {
            break;
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "scope_normalized_vertex_texture_store.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "
static __inline__ s16 normalize(s32 value) { return (s16)value; }
void f(Vertex *out, s16 y, s32 coord, s16 other) {
    out->y = y;
    out->s = normalize(coord);
    out->t = other;
}
";

    #[test]
    fn scopes_only_the_normalized_texture_store() {
        let children = variants(&cs(SAMPLE), &cs("f"), &[]);
        let [(_, candidate)] = children.as_slice() else {
            panic!("expected one child")
        };
        let candidate: String = candidate.iter().collect();
        assert!(candidate.contains("out->y = y;\n    do {\n    out->s = normalize(coord);\n    } while (0);\n    out->t = other;"));
    }

    #[test]
    fn leaves_macro_stores_and_unverified_helpers_alone() {
        for header in [
            "#define coord stop_now",
            "#define normalize(x) break",
            "#define s t",
        ] {
            assert!(variants(&cs(SAMPLE), &cs("f"), &cs(header)).is_empty());
        }
        let without_definition = SAMPLE.replace("static __inline__ s16", "extern s16");
        assert!(variants(&cs(&without_definition), &cs("f"), &[]).is_empty());
    }
}
