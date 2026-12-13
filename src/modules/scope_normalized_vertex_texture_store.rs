//! Scope a normalized texture store or its contiguous texture and color writes.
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
            r"(?:[ \t]*{id} = \(s16\) -\(s16\) \(u16\) {id}->z;\r?\n)?",
            r"(([ \t]*)\1->s[ \t]*=[ \t]*({id})\([ \t]*({id})[ \t]*\);)(\r?\n)",
            r"(([ \t]*)\1->t[ \t]*=[ \t]*(?:\(s16\)[ \t]*)?{id};)(\r?\n)",
            r"(?:(([ \t]*)\1->rg[ \t]*=[ \t]*\(s16\) [^;{{}}\r\n]+;)(\r?\n))?"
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
        let helper = group(clean, &hit, 4);
        if !definition(helper) {
            continue;
        }
        let scope_store = |store_group, indent_group, newline_group| {
            let (start, end) = span(&hit, store_group);
            let store = &source[start..end];
            if store != &clean[start..end]
                || tokens
                    .find_all(store)
                    .iter()
                    .any(|m| macros.contains(group(store, m, 0)))
            {
                return None;
            }
            let indent = group(clean, &hit, indent_group);
            let newline = group(clean, &hit, newline_group);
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
            Some((start, end, replacement))
        };
        let Some(s) = scope_store(2, 3, 6) else {
            continue;
        };
        children.push((cs(FAMILY), edit(source, std::slice::from_ref(&s))));
        // Each write remains in source order. Giving all three their own
        // scope can change scheduling where opening one scope alone does not.
        if children.len() < 24 && hit.get(20).copied().flatten().is_some() {
            if let (Some(t), Some(rg)) = (scope_store(7, 8, 9), scope_store(10, 11, 12)) {
                children.push((cs(FAMILY), edit(source, &[s, t, rg])));
            }
        }
        if children.len() >= 24 {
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
    fn scopes_texture_and_color_as_separate_writes_after_staging_depth() {
        let source = SAMPLE
            .replace(
                "    out->s =",
                "    depth = (s16) -(s16) (u16) screen->z;\n    out->s =",
            )
            .replace(
                "    out->t = other;",
                "    out->t = other;\n    out->rg = (s16) (red + green);\n    out->z = depth;",
            );
        let children = variants(&cs(&source), &cs("f"), &[]);
        assert_eq!(children.len(), 2);
        let grouped: String = children[1].1.iter().collect();
        assert!(grouped.contains(concat!(
            "    depth = (s16) -(s16) (u16) screen->z;\n",
            "    do {\n    out->s = normalize(coord);\n    } while (0);\n",
            "    do {\n    out->t = other;\n    } while (0);\n",
            "    do {\n    out->rg = (s16) (red + green);\n    } while (0);\n",
            "    out->z = depth;"
        )));
        assert_eq!(
            variants(&cs(&source), &cs("f"), &cs("#define green rewrite")).len(),
            1
        );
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
