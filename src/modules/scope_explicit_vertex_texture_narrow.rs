//! Spell out a verified halfword normalizer when scoping a projected texture store.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "scope_explicit_vertex_texture_narrow";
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
    let prefix = &clean[..function.opening];
    let context = [header, &['\n'], prefix].concat();
    let macros: BTreeSet<_> = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"))
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    if [
        "s16",
        "s32",
        "u32",
        "static",
        "__inline__",
        "return",
        "do",
        "while",
    ]
    .iter()
    .any(|token| macros.contains(&cs(token)))
    {
        return vec![];
    }
    let definitions = re(&format!(
        concat!(
            r"\bstatic\s+__inline__\s+s16\s+({id})\s*\(\s*s32\s+({id})\s*\)\s*\{{",
            r"\s*\2 = \(s32\)\(\(u32\)\2 << 16\);\s*\2 >>= 16;\s*return \2;\s*\}}"
        ),
        id = IDENT,
    ));
    let Some((signature, _)) = super::csource::find(source, name) else {
        return vec![];
    };
    let scope = &clean[signature..function.end];
    if re(r"\btypedef\b[^;{}]*\bs16\b").search(scope, 0).is_some() {
        return vec![];
    }
    let mut helpers = BTreeSet::new();
    for hit in definitions.find_all(prefix) {
        let helper = group(prefix, &hit, 1);
        let parameter = group(prefix, &hit, 2);
        if macros.contains(helper) || macros.contains(parameter) {
            continue;
        }
        let helper_name: String = helper.iter().collect();
        // A local or parameter with the same name can turn the call into a
        // function pointer dispatch. Require every use to be a direct call.
        let mentions = re(&format!(r"\b{helper_name}\b")).find_all(scope);
        let calls = re(&format!(r"\b{helper_name}\s*\(")).find_all(scope);
        if mentions.len() == calls.len() {
            helpers.insert(helper.to_vec());
        }
    }
    if helpers.is_empty() {
        return vec![];
    }

    let sites = re_m(&format!(
        concat!(
            r"^[ \t]*({id})->y[ \t]*=[^;{{}}\r\n]+;\r?\n",
            r"[ \t]*{id} = \(s16\) -\(s16\) \(u16\) {id}->z;\r?\n",
            r"(?:[ \t]*do \{{\r?\n)?",
            r"(([ \t]*)\1->s = ({id})\(({id})\);)(\r?\n)",
            r"(?:[ \t]*\}} while \(0\);\r?\n)?",
            r"(?:[ \t]*do \{{\r?\n)?[ \t]*\1->t = "
        ),
        id = IDENT,
    ));
    let tokens = re(IDENT);
    let mut children = Vec::new();
    for hit in finditer(&sites, clean, function.opening + 1, function.end) {
        let helper = group(clean, &hit, 4);
        let argument = group(clean, &hit, 5);
        let (start, end) = span(&hit, 2);
        let (site_start, site_end) = span(&hit, 0);
        if !helpers.contains(helper)
            || source[site_start..site_end] != clean[site_start..site_end]
            || tokens
                .find_all(&clean[site_start..site_end])
                .iter()
                .any(|token| macros.contains(group(&clean[site_start..site_end], token, 0)))
        {
            continue;
        }

        let indent = group(clean, &hit, 3);
        let newline = group(clean, &hit, 6);
        // The existing scope can carry independent stores. Keep it intact
        // and put the replacement inside its own single-statement scope.
        let replacement = [
            indent,
            &cs("do {"),
            newline,
            indent,
            group(clean, &hit, 1),
            &cs("->s = (s16)"),
            argument,
            &cs(";"),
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
    if name != "scope_explicit_vertex_texture_narrow.variants" {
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

    const SAMPLE: &str = "\
static __inline__ s16 narrow(s32 x) {
    x = (s32)((u32)x << 16);
    x >>= 16;
    return x;
}
void draw(Vertex *out, Screen *in, s32 u, s16 v) {
    s16 depth;
    out->y = in->y;
    depth = (s16) -(s16) (u16) in->z;
    out->s = narrow(u);
    out->t = v;
    out->z = depth;
}
";

    fn propose(source: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("draw"), &cs(header))
            .into_iter()
            .map(|(_, child)| child.iter().collect())
            .collect()
    }

    #[test]
    fn scopes_explicit_narrowing_at_the_projected_texture_store() {
        let expected = SAMPLE.replace(
            "    out->s = narrow(u);",
            "    do {\n    out->s = (s16)u;\n    } while (0);",
        );
        assert_eq!(propose(SAMPLE, ""), [expected]);
    }

    #[test]
    fn preserves_a_scope_that_was_already_present() {
        let nested = SAMPLE.replace(
            "    out->s = narrow(u);",
            "    do {\n    out->s = narrow(u);\n    } while (0);",
        );
        let expected = nested.replace(
            "    out->s = narrow(u);",
            "    do {\n    out->s = (s16)u;\n    } while (0);",
        );
        assert_eq!(propose(&nested, ""), [expected]);
    }

    #[test]
    fn checks_the_helper_implementation_and_its_binding() {
        for source in [
            SAMPLE.replace("return x;", "return x + 1;"),
            SAMPLE.replace("s16 depth;", "s16 depth;\n    s16 (*narrow)(s32) = other;"),
            SAMPLE.replace("s16 v)", "s16 v, s16 (*narrow)(s32))"),
            SAMPLE.replace("s16 depth;", "s16 depth;\n    typedef u16 s16;"),
            SAMPLE.replace("out->s =", "out->s /* keep */ ="),
        ] {
            assert!(propose(&source, "").is_empty());
        }
        for header in ["#define s16 u16", "#define x other", "#define narrow other"] {
            assert!(propose(SAMPLE, header).is_empty());
        }
    }
}
