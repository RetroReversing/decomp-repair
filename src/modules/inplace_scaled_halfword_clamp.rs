//! Saturate fixed-point scaling through the stored halfword.
use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, macro_argument_mentions, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "inplace_scaled_halfword_clamp";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 134,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "/ 4096") || !contains(source, "while (0)") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let pattern = re_m(&format!(
        concat!(
            r"^([ \t]*)do \{{\r?\n[ \t]*({id}) = \(s32\) \(\(s16\) ({id}) \* ({id})\) / 4096;\r?\n",
            r"[ \t]*\}} while \(0\);\r?\n[ \t]*({id}) = \(s16\) \2;\r?\n",
            r"[ \t]*if \(\(s16\) \2 >= 0x100\) \{{\r?\n[ \t]*\5 = 0xFF;\r?\n[ \t]*\}}"
        ),
        id = IDENT,
    ));
    let sites = finditer(&pattern, clean, part.opening + 1, part.end);
    if sites.is_empty() {
        return vec![];
    }
    let context = [
        &super::csource::blank(header)[..],
        &['\n'],
        &clean[..part.opening],
    ]
    .concat();
    let directives = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b[^\r\n]*");
    let definitions = directives.find_all(&context);
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b")
            .search(&context, 0)
            .is_some()
        || re(r"\b(?:asm|__asm|__asm__)\s*\(")
            .search(part.body(), 0)
            .is_some()
        || [("s16", 16), ("s32", 32)].iter().any(|(ty, bits)| {
            scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((*bits, true))
        })
    {
        return vec![];
    }
    let locals = locals_for(&part);
    let unsigned = scalar(&cs("u16"), &context, Some(&cs("mips")), &[]) == Some((16, false));
    let qualified_typedef = re(r"\btypedef\b[^;{}]*\b(?:volatile|_Atomic)\b[^;{}]*\b(?:s16|s32|u16)\s*;")
        .search(&context, 0)
        .is_some();
    let mut out = Vec::new();
    let mut distinct_stores = Vec::new();
    for site in sites {
        let (a, b) = span(&site, 0);
        if source[a..b] != clean[a..b] {
            continue;
        }
        let temp = group(clean, &site, 2);
        let input = group(clean, &site, 3);
        let scale = group(clean, &site, 4);
        let shade = group(clean, &site, 5);
        if temp == input || temp == shade || temp == scale || scale == input || scale == shade {
            continue;
        }
        let typed = |value: &[char], ty: &str| {
            locals.iter().any(|d| {
                d.end < a
                    && d.name(&part) == value
                    && d.type_(&part) == cs(ty)
                    && enclosing_block(clean, d.start as isize, part.opening as isize)
                        == Some(part.opening as isize)
            })
        };
        let halfword_type = |value: &[char]| {
            if typed(value, "s16") {
                Some("s16")
            } else if unsigned && typed(value, "u16") {
                Some("u16")
            } else {
                None
            }
        };
        let Some(storage) = halfword_type(shade) else { continue };
        let legacy = shade == input && storage == "s16";
        if !typed(temp, "s32") || !typed(scale, "s32") || halfword_type(input).is_none() {
            continue;
        }
        if !legacy
            && (qualified_typedef
                || !matches!(super::pattern_repairs::rstrip(&clean[..a]).last(), Some(';' | '{' | '}')))
        {
            continue;
        }
        let names = [temp, input, scale, shade].map(|value| value.iter().collect::<String>());
        let affected = re(&format!(r"\b(?:{}|{}|{}|{})\b", names[0], names[1], names[2], names[3]));
        let type_macros = if legacy { "(?:s16|s32)" } else { "(?:s16|s32|u16)" };
        let type_define = re(&format!(r"^\s*#\s*(?:define|undef)\s+{type_macros}\b"));
        if definitions.iter().any(|m| {
            let (start, end) = span(m, 0);
            affected.search(&context[start..end], 0).is_some()
                || type_define.search(&context[start..end], 0).is_some()
        }) || macro_argument_mentions(&context, part.body(), &affected)
        {
            continue;
        }

        let temp_ref = re(&format!(r"\b{}\b", names[0]));
        if temp_ref.search(&clean[b..part.end], 0).is_some() {
            continue;
        }
        // Earlier reads are safe only when every entry reaches the first
        // earlier assignment. A jump back into the middle could observe the
        // old store after the replacement omits it.
        let prefix = &clean[part.opening + 1..a];
        let earlier = temp_ref.find_all(prefix);
        if let Some(first) = earlier.get(1) {
            let (start, end) = span(first, 0);
            let leading = &prefix[..start];
            let stmt = re(r"(?:^|[;{}])\s*(do\s*\{\s*)?$").search(leading, 0);
            let Some(stmt) = stmt else { continue };
            let operation = stmt[2].unwrap_or(start) + part.opening + 1;
            let Some(rhs_end) = prefix[end..].iter().position(|&ch| ch == ';') else {
                continue;
            };
            if enclosing_block(clean, operation as isize, part.opening as isize)
                != enclosing_block(clean, a as isize, part.opening as isize)
                || re(r"^\s*=(?!=)").search(&prefix[end..], 0).is_none()
                || temp_ref.search(&prefix[end..end + rhs_end], 0).is_some()
                || re_m(r"(?:^|[;{}])\s*(?:case\b[^:]*|[A-Za-z_]\w*)\s*:")
                    .search(&prefix[start..], 0)
                    .is_some()
            {
                continue;
            }
        }
        let indent: String = group(clean, &site, 1).iter().collect();
        let newline = if contains(&source[a..b], "\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let [_, input, scale, shade] = names;
        let replacement = format!(
            "{indent}{shade} = ({storage}) (((s32) ((s16) {input} * {scale})) / 4096);{newline}\
             {indent}if ((s16) {shade} >= 0x100) {{{newline}\
             {indent}{shade} = 0xFF;{newline}{indent}}}"
        );
        let children = if legacy { &mut out } else { &mut distinct_stores };
        if children.len() < 12 {
            children.push((cs(FAMILY), edit(source, &[(a, b, cs(&replacement))])));
        }
        if out.len() == 12 && distinct_stores.len() == 12 {
            break;
        }
    }
    out.extend(distinct_stores);
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "inplace_scaled_halfword_clamp.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, candidate)| tuple(&[s(family), s(candidate)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    const HEADER: &str = "typedef short s16;\ntypedef int s32;\n";
    const BODY: &str = concat!(
        "s16 draw(void) {\ns32 scale;\ns16 shade;\ns32 wide;\n",
        "shade = 90;\nscale = 8192;\n",
        "do {\nwide = (s32) ((s16) shade * scale) / 4096;\n} while (0);\n",
        "shade = (s16) wide;\nif ((s16) wide >= 0x100) {\nshade = 0xFF;\n}\nreturn shade;\n}\n",
    );

    fn run(body: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(body), &cs("draw"), &cs(header))
    }

    #[test]
    fn reuses_the_stored_signed_halfword() {
        let child = run(BODY, HEADER);
        assert_eq!(child.len(), 1);
        let updated: String = child[0].1.iter().collect();
        assert!(updated.contains("shade = (s16) (((s32) ((s16) shade * scale)) / 4096);"));
        assert!(updated.contains("if ((s16) shade >= 0x100) {"));
        assert!(!updated.contains("while (0)"));
    }

    #[test]
    fn preserves_observed_temporary_and_respects_width() {
        for body in [
            BODY.replace("return shade;", "return shade + wide;"),
            BODY.replace("scale = 8192;", "scale = 8192;\nleak(&wide);"),
            BODY.replace("if ((s16) wide", "if (wide"),
            BODY.replace("s16 shade;", "volatile s16 shade;"),
            BODY.replace("scale = 8192;", "scale = 8192;\nHOOK(wide);"),
        ] {
            assert!(run(&body, &format!("{HEADER}#define HOOK(x) leak(&(x))\n")).is_empty());
        }
        assert!(run(BODY, "typedef unsigned short s16;\ntypedef int s32;\n").is_empty());
    }

    #[test]
    fn permits_killed_earlier_uses_but_not_jumps_to_them() {
        let earlier = BODY.replace("scale = 8192;", "scale = 8192;\nwide = 1;\nshade += wide;");
        assert_eq!(run(&earlier, HEADER).len(), 1);
        let recurrence = earlier.replace("wide = 1;", "wide = wide + 1;");
        assert!(run(&recurrence, HEADER).is_empty());
        let jumped = earlier
            .replace("shade += wide;", "read: shade += wide;")
            .replace("return shade;", "if (shade < 0) goto read;\nreturn shade;");
        assert!(run(&jumped, HEADER).is_empty());
    }

    #[test]
    fn folds_a_reused_quotient_into_a_distinct_unsigned_halfword() {
        let header = format!("{HEADER}typedef unsigned short u16;\n");
        let body = BODY
            .replace("s16 shade;", "u16 shade;\nu16 input;")
            .replace("shade = 90;", "input = 90;")
            .replace("scale = 8192;", "scale = 8192;\nwide = 1;\ninput += wide;")
            .replace("(s16) shade * scale", "(s16) input * scale");
        let old = concat!(
            "do {\nwide = (s32) ((s16) input * scale) / 4096;\n} while (0);\n",
            "shade = (s16) wide;\nif ((s16) wide >= 0x100) {\nshade = 0xFF;\n}",
        );
        let new = concat!(
            "shade = (u16) (((s32) ((s16) input * scale)) / 4096);\n",
            "if ((s16) shade >= 0x100) {\nshade = 0xFF;\n}",
        );
        assert_eq!(run(&body, &header), vec![(cs(FAMILY), cs(&body.replace(old, new)))]);
        for changed in [
            body.replace("return shade;", "return shade + wide;"),
            body.replace("u16 shade;", "volatile u16 shade;"),
            body.replace("input += wide;", "observe(&wide);\ninput += wide;"),
            body.replace("do {", "if (scale)\ndo {"),
            body.replace("if ((s16) wide", "if (wide"),
        ] {
            assert!(run(&changed, &header).is_empty(), "{changed}");
        }
        assert!(run(&body, &header.replace("typedef unsigned", "typedef volatile unsigned")).is_empty());
    }
}
