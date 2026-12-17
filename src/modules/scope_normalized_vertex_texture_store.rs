//! Give individual vertex stores or adjacent texture and color writes their own scopes.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "scope_normalized_vertex_texture_store";
const UNWRAP: &str = "unwrap_normalized_vertex_texture_store";
const UNWRAP_PAYLOAD: &str = "unwrap_overlay_payload_stores";
const SCOPE_SCALAR_PAIR: &str = "scope_adjacent_vertex_texture_halfwords";
const SCOPE_DEPTH: &str = "scope_vertex_depth_before_texture";
const SIMPLIFY: &str = "simplify_shift_texture_normalizer";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, SIMPLIFY, UNWRAP, UNWRAP_PAYLOAD, SCOPE_SCALAR_PAIR, SCOPE_DEPTH],
    needs: &["source", "name", "header"],
    order: 110,
    lanes: &["local", "beam"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !(contains(source, "->s = ") && contains(source, "->t = ")
        || contains(source, "+ 8) =") && contains(source, "+ 10) ="))
    {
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
    if !macros.contains(&cs("u16"))
        && re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b").search(&context, 0).is_none()
        && super::integer_abi::scalar(&cs("u16"), &context, Some(&cs("mips")), &[])
            == Some((16, false))
    {
        use super::reorder_vertex_texture_halfwords::{normalizers, shift_normalizer_pattern};
        let known = normalizers(&context, &macros);
        let source_start = header.len() + 1;
        for definition in shift_normalizer_pattern().find_all(&context) {
            let helper = group(&context, &definition, 1);
            let (lo, hi) = span(&definition, 3);
            let full = group(&context, &definition, 0);
            if lo < source_start || !known.contains(helper)
                || tokens.find_all(full).iter().any(|word| macros.contains(group(full, word, 0)))
                || source[lo - source_start..hi - source_start] != context[lo..hi]
            {
                continue;
            }
            let helper: String = helper.iter().collect();
            let texture = re(&format!(r"\b{IDENT}->s\s*=\s*{helper}\s*\("));
            if texture.search(function.body(), 0).is_none() {
                continue;
            }
            let arg: String = group(&context, &definition, 2).iter().collect();
            let cast = cs(&format!("return (s16)(u16){arg};"));
            children.push((cs(SIMPLIFY), edit(source, &[(lo - source_start, hi - source_start, cast)])));
        }
    }
    // A single write can stay at the same point in the vertex sequence
    // without the wrapper. The original helper call still occurs once.
    if re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b").search(&context, 0).is_none() {
        let enclosed = re_m(&format!(
            concat!(
                r"^[ \t]*(?P<cursor>{id})->y[ \t]*=[^;{{}}\r\n]+;\r?\n",
                r"(?:[ \t]*{id} = \(s16\) (?:-\(s16\) )?\(u16\) {id}->z;\r?\n)?",
                r"(?P<wrapper>[ \t]*do[ \t]*\{{\r?\n",
                r"(?P<write>[ \t]*(?P=cursor)->s[ \t]*=[ \t]*(?P<helper>{id})\([ \t]*{id}[ \t]*\);\r?\n)",
                r"[ \t]*\}}[ \t]*while[ \t]*\([ \t]*0[ \t]*\);\r?\n)",
                r"[ \t]*(?P=cursor)->t[ \t]*=[ \t]*(?:\(s16\)[ \t]*)?{id};"
            ),
            id = IDENT,
        ));
        for hit in finditer(&enclosed, clean, function.opening + 1, function.end).into_iter().take(24) {
            let helper = group(clean, &hit, 4);
            let (lo, hi) = span(&hit, 2);
            let wrapped = &clean[lo..hi];
            if !definition(helper) || wrapped != &source[lo..hi]
                || tokens.find_all(wrapped).iter().any(|m| macros.contains(group(wrapped, m, 0)))
            {
                continue;
            }
            children.push((cs(UNWRAP), edit(source, &[(lo, hi, group(clean, &hit, 3).to_vec())])));
        }
    }
    if re(r"\b(?:__LINE__|__COUNTER__)\b|(?m:^[ \t]*#)").search(function.body(), 0).is_none()
        && re_m(r"\b(?:__LINE__|__COUNTER__)\b|^[ \t]*#[ \t]*(?:include|undef)\b|##")
            .search(&context, 0).is_none()
    {
        let payload = re_m(&format!(concat!(
            r"^[ \t]*do \{{\r?\n([ \t]*do \{{\r?\n)?",
            r"([ \t]*({id})->s = (?:\(s16\)[ \t]*)?{id};\r?\n)",
            r"([ \t]*\}} while \(0\);\r?\n)?[ \t]*\}} while \(0\);\r?\n",
            r"[ \t]*do \{{\r?\n([ \t]*\3->t = (?:\(s16\)[ \t]*)?{id};\r?\n)",
            r"[ \t]*\}} while \(0\);\r?\n",
            r"[ \t]*do \{{\r?\n([ \t]*{id} = {id};\r?\n)",
            r"([ \t]*\3->rg = \(s16\) [^;{{}}\r\n]+;\r?\n)",
            r"[ \t]*\}} while \(0\);\r?\n",
            r"([ \t]*\3->ba = \(s16\) [^;{{}}\r\n]+;\r?$)"
        ), id = IDENT));
        for hit in finditer(&payload, clean, function.opening + 1, function.end).iter().take(8) {
            let (start, stop) = span(hit, 0);
            let body = &clean[start..stop];
            if group(clean, hit, 1).is_empty() != group(clean, hit, 4).is_empty()
                || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                || source[start..stop] != *body
                || tokens.find_all(body).iter().any(|word| macros.contains(group(body, word, 0)))
            {
                continue;
            }
            // These blocks contain assignments only, so opening them keeps
            // their evaluation order and introduces no declarations.
            let start_ba = span(hit, 8).0;
            let replacement = [2, 5, 6, 7].iter()
                .flat_map(|&i| group(clean, hit, i).iter().copied()).collect();
            children.push((cs(UNWRAP_PAYLOAD), edit(source, &[(start, start_ba, replacement)])));
        }
    }
    // A scalar S/T pair can have its own scope while both stores stay at
    // the same point in the vertex publication.
    let scalar_pair = re_m(&format!(
        concat!(
            r"^[ \t]*({id})->z = \(s16\) -\(s16\) \(u16\) {id}->z;\r?\n",
            r"(([ \t]*)\*\(s16 \*\)\(\(u8 \*\)\1 \+ 8\) = {id};(\r?\n)",
            r"[ \t]*\*\(s16 \*\)\(\(u8 \*\)\1 \+ 10\) = {id};)(\r?\n)",
            r"(?:[ \t]*\{{\r?\n[ \t]*s32 {id} = [^;{{}}\r\n]+;\r?\n)?",
            r"[ \t]*\1->rg = \(s16\) [^;{{}}\r\n]+;"
        ),
        id = IDENT,
    ));
    let depth_scope_safe = re_m(r"\b(?:__LINE__|__COUNTER__)\b|^[ \t]*#[ \t]*(?:include|undef)\b|##")
        .search(&context, 0).is_none()
        && re_m(r"\b(?:__LINE__|__COUNTER__)\b|^[ \t]*#")
            .search(function.body(), 0).is_none();
    let mut extra = 0;
    for hit in finditer(&scalar_pair, clean, function.opening + 1, function.end) {
        let (lo, hi) = span(&hit, 0);
        if source[lo..hi] != clean[lo..hi]
            || tokens.find_all(&clean[lo..hi]).iter()
                .any(|m| macros.contains(group(&clean[lo..hi], m, 0)))
        {
            continue;
        }
        let (start, end) = span(&hit, 2);
        let indent = group(clean, &hit, 3);
        let newline = group(clean, &hit, 4);
        let replacement = [
            indent,
            &cs("do {"),
            newline,
            &source[start..end],
            newline,
            indent,
            &cs("} while (0);"),
        ]
        .concat();
        children.push((cs(SCOPE_SCALAR_PAIR), edit(source, &[(start, end, replacement)])));
        if depth_scope_safe {
            // Keep the negated depth store in source order, independently of the
            // following S/T pair. The one-shot scope changes its scheduling.
            let depth_end = start - 1 - usize::from(source[start - 2] == '\r');
            let depth_newline = &source[depth_end..start];
            let depth = &source[lo..depth_end];
            let indent_len = depth.iter().take_while(|&&ch| ch == ' ' || ch == '\t').count();
            let indent = &depth[..indent_len];
            let replacement = [
                indent, &cs("do {"), depth_newline, depth, depth_newline, indent, &cs("} while (0);"),
            ].concat();
            children.push((cs(SCOPE_DEPTH), edit(source, &[(lo, depth_end, replacement)])));
        }
        extra += 1;
        if extra == 8 {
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

    #[test]
    fn unwraps_the_normalized_s_write_without_moving_the_depth_or_t_write() {
        let input = concat!(
            "static __inline__ s16 normalize(s32 x) { return (s16)(u16)x; }\n",
            "void draw(void) {\n",
            "out->y = y;\nz = (s16) (u16) in->z;\n",
            "do {\nout->s = normalize(coord);\n} while (0);\n",
            "out->t = other;\nout->z = z;\n}\n",
        );
        let unwrap = |text: &str, header: &str| {
            variants(&cs(text), &cs("draw"), &cs(header)).into_iter()
                .filter(|(family, _)| family == &cs(UNWRAP)).collect::<Vec<_>>()
        };
        assert_eq!(unwrap(input, ""), [(cs(UNWRAP), cs(&input.replace("do {\n", "").replace("} while (0);\n", "")))]);
        for invalid in [
            input.replace("while (0)", "while (again)"),
            input.replace("out->s = ", "break;\nout->s = "),
            input.replace("out->t = ", "otherOut->t = "),
            input.replace("do {", "do { /* keep this */"),
            input.replace("static __inline__ ", ""),
        ] {
            assert!(unwrap(&invalid, "").is_empty(), "{invalid}");
        }
        assert!(unwrap(input, "#define coord complexExpression\n").is_empty());
    }


    #[test]
    fn replaces_a_known_shift_normalizer_with_a_signed_halfword_cast() {
        let header = cs("typedef short s16; typedef unsigned short u16; typedef int s32; typedef unsigned int u32;");
        let source = SAMPLE.replace(
            "return (s16)value;",
            "value = (s32)((u32)value << 16);\nvalue >>= 16;\nreturn value;",
        );
        let expected = SAMPLE.replace("return (s16)value;", "return (s16)(u16)value;");
        assert!(variants(&cs(&source), &cs("f"), &header).contains(&(cs(SIMPLIFY), cs(&expected))));
        assert!(super::super::reorder_vertex_texture_halfwords::normalizers(
            &[header.as_slice(), &cs(&expected)].concat(), &BTreeSet::new(),
        ).contains(&cs("normalize")));
        for changed in [
            source.replace("value >>= 16;", "value >>= 15;"),
            source.replace("out->s = normalize(coord);", "out->s = coord;"),
            format!("#define u16 s32\n{source}"),
        ] {
            assert!(variants(&cs(&changed), &cs("f"), &header)
                .iter().all(|(family, _)| *family != cs(SIMPLIFY)));
        }
    }


    const SAMPLE: &str = "
static __inline__ s16 normalize(s32 value) { return (s16)value; }
void f(Vertex *out, s16 y, s32 coord, s16 other) {
    out->y = y;
    out->s = normalize(coord);
    out->t = other;
}
";

    #[test]
    fn opens_the_adjacent_overlay_payload_assignments_together() {
        let source = concat!(
            "void f(void) {\n",
            "do {\ndo {\nout->s = (s16) s;\n} while (0);\n} while (0);\n",
            "do {\nout->t = t;\n} while (0);\n",
            "do {\nnext = input;\nout->rg = (s16) (r + g);\n} while (0);\n",
            "out->ba = (s16) (b + a);\n}\n"
        );
        let expected = source.replace("do {\n", "").replace("} while (0);\n", "");
        assert_eq!(variants(&cs(source), &cs("f"), &[]),
                   [(cs(UNWRAP_PAYLOAD), cs(&expected))]);
        for invalid in [
            source.replace("do {\ndo {", "if (enabled)\ndo {\ndo {"),
            source.replace("next = input;", "s32 next = input;"),
            source.replace("next = input;", "continue;\nnext = input;"),
            source.replace("out->t = t;", "other->t = t;"),
            source.replace("} while (0);", "} while (enabled);"),
        ] {
            assert!(variants(&cs(&invalid), &cs("f"), &[]).is_empty());
        }
        assert!(variants(&cs(source), &cs("f"), &cs("#define input side_effect()")).is_empty());
    }


    #[test]
    fn scopes_both_scalar_texture_halfwords_between_depth_and_color() {
        let input = r#"void f(void) {
out->z = (s16) -(s16) (u16) in->z;
*(s16 *)((u8 *)out + 8) = s;
*(s16 *)((u8 *)out + 10) = t;
{
s32 high = ((s32) ((u32)red << 0x10) >> 8);
out->rg = (s16) (green + high);
}
}
"#;
        let expected = input
            .replace("*(s16 *)((u8 *)out + 8)", "do {\n*(s16 *)((u8 *)out + 8)")
            .replace("+ 10) = t;", "+ 10) = t;\n} while (0);");
        let select = |input: &str, header: &str| {
            variants(&cs(input), &cs("f"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(SCOPE_SCALAR_PAIR))
                .collect::<Vec<_>>()
        };
        assert_eq!(select(input, ""), [(cs(SCOPE_SCALAR_PAIR), cs(&expected))]);
        assert!(select(input, "#define t get_t()").is_empty());
        assert!(select(&input.replace("out + 10", "other + 10"), "").is_empty());
        assert!(select(&input.replace("= t;", "= t();"), "").is_empty());
    }

    #[test]
    fn scopes_only_the_negated_depth_before_scalar_texture_stores() {
        let input = concat!(
            "void draw(void) {\n",
            "  out->z = (s16) -(s16) (u16) in->z;\n",
            "  *(s16 *)((u8 *)out + 8) = s;\n",
            "  *(s16 *)((u8 *)out + 10) = t;\n",
            "  out->rg = (s16) packed;\n",
            "}\n",
        );
        let select = |source: &str, header: &str| {
            variants(&cs(source), &cs("draw"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(SCOPE_DEPTH))
                .collect::<Vec<_>>()
        };
        let expected = input.replace(
            "  out->z = (s16) -(s16) (u16) in->z;",
            "  do {\n  out->z = (s16) -(s16) (u16) in->z;\n  } while (0);",
        );
        assert_eq!(select(input, ""), [(cs(SCOPE_DEPTH), cs(&expected))]);
        let crlf = |s: &str| s.replace('\n', "\r\n");
        assert_eq!(select(&crlf(input), ""), [(cs(SCOPE_DEPTH), cs(&crlf(&expected)))]);
        let mixed_endings = input.replace("= s;\n", "= s;\r\n");
        let mixed_expected = expected.replace("= s;\n", "= s;\r\n");
        assert_eq!(select(&mixed_endings, ""), [(cs(SCOPE_DEPTH), cs(&mixed_expected))]);
        assert!(select(&expected, "").is_empty());
        assert!(select(input, "#define in next_vertex()").is_empty());
        assert!(select(input, "#define packed __LINE__").is_empty());
        assert!(select(input, "#include \"layout.h\"").is_empty());
        assert!(select(&input.replace("out + 10", "other + 10"), "").is_empty());
        assert!(select(&input.replace("packed;", "__LINE__;"), "").is_empty());
    }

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
