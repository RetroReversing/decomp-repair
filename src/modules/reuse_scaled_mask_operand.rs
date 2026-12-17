//! Keep the final mask of a narrow local in that local before its scaled store.
use super::integer_abi::scalar;
use super::integer_repair_support::{
    edit, integer, locals_for, macro_argument_mentions, view, IDENT, NUMBER,
};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

type Text = Vec<char>;
const SINGLE: &str = "reuse_scaled_mask_operand";
const GROUP: &str = "reuse_repeated_scaled_mask_operands";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: SINGLE,
    families: &[SINGLE, GROUP],
    needs: &["source", "name", "header"],
    order: 109,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn word(chars: &[char]) -> String {
    chars.iter().collect()
}

fn statement_boundary(clean: &[char], start: usize) -> bool {
    matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let context = [header, &['\n'], &clean[..part.opening]].concat();
    let unsafe_context =
        re_m(r"##|\\\r?\n|\b(?:__LINE__|__COUNTER__)\b|^[ \t]*#[ \t]*(?:include|undef)\b");
    let escaped_control =
        re(r"\b(?:asm|__asm__|setjmp|_setjmp|sigsetjmp|longjmp|__LINE__|__COUNTER__)\b");
    if unsafe_context.search(&context, 0).is_some()
        || escaped_control.search(part.body(), 0).is_some()
    {
        return vec![];
    }

    let pairs = re_m(&format!(
        concat!(
            r"^([ \t]*)({id}) = ({id}) & ({num});(\r?\n)",
            r"([ \t]*)({id}) = \2 \* ({num});"
        ),
        id = IDENT,
        num = NUMBER
    ));
    let matches = finditer(&pairs, clean, part.opening + 1, part.end);
    if matches.is_empty() {
        return vec![];
    }
    let locals = locals_for(&part);
    let local = |name: &[char]| {
        locals.iter().find(|decl| {
            decl.name(&part) == name
                && clean[part.opening + 1..decl.start]
                    .iter()
                    .fold(0, |depth, &ch| {
                        depth + i32::from(ch == '{') - i32::from(ch == '}')
                    })
                    == 0
        })
    };
    let typing = |name: &[char], bits| {
        local(name).is_some_and(|decl| {
            scalar(decl.type_(&part), &context, Some(&cs("mips")), &[]) == Some(bits)
        })
    };
    let macros = re_m(r"^[ \t]*#[ \t]*define[^\n]*(?:\r?\n|$)");
    let boundary = re(r"[{}:]|\b(?:if|else|for|while|do|switch|case|goto|return|break|continue)\b");
    let macro_name = re(r"define[ \t]+([A-Za-z_]\w*)");
    let mut unsafe_macros = Vec::new();
    let mut definitions: Vec<_> = macros
        .find_all(&context)
        .iter()
        .map(|def| group(&context, def, 0))
        .collect();
    loop {
        let previously_unsafe = unsafe_macros.len();
        definitions.retain(|def| {
            let Some(hit) = macro_name.search(def, 0) else {
                return false;
            };
            let expansion = &def[span(&hit, 1).1..];
            if boundary.search(expansion, 0).is_some()
                || unsafe_macros
                    .iter()
                    .any(|token: &crate::pyre::Regex| token.search(expansion, 0).is_some())
            {
                unsafe_macros.push(re(&format!(r"\b{}\b", word(group(def, &hit, 1)))));
                return false;
            }
            true
        });
        if unsafe_macros.len() == previously_unsafe {
            break;
        }
    }
    let witness = |ident: &[char]| re(&format!(r"\b{}\b", word(ident)));

    let mut singles = Vec::new();
    let mut groups: BTreeMap<(Text, Text, i128, i128), Vec<Edit>> = BTreeMap::new();
    for hit in &matches {
        let (start, end) = span(hit, 0);
        let tmp = group(clean, hit, 2);
        let raw = group(clean, hit, 3);
        let mask_text = group(clean, hit, 4);
        let dst = group(clean, hit, 7);
        let scale_text = group(clean, hit, 8);
        let (Some(mask), Some(scale)) = (integer(mask_text), integer(scale_text)) else {
            continue;
        };
        if tmp == raw
            || tmp == dst
            || raw == dst
            || !statement_boundary(clean, start)
            || source[start..end] != clean[start..end]
            || !(1..=0xffff).contains(&mask)
            || !(2..=0x4000).contains(&scale)
            || !typing(tmp, (32, true))
            || !typing(raw, (16, false))
            || local(dst).is_none()
        {
            continue;
        }

        let raw_decl = local(raw).unwrap();
        let raw_token = witness(raw);
        let temporary = witness(tmp);
        let protected = re(&format!(
            r"\b(?:{}|{}|{})\b",
            word(raw),
            word(tmp),
            word(dst)
        ));
        let escaped = re(&format!(r"(?&)\s*\(*\s*(?:{}|{})\b", word(raw), word(tmp)));
        if escaped.search(part.body(), 0).is_some()
            || macros
                .find_all(&context)
                .iter()
                .any(|def| protected.search(group(&context, def, 0), 0).is_some())
            || macro_argument_mentions(&context, part.body(), &protected)
            || raw_token.search(&clean[end..part.end], 0).is_some()
        {
            continue;
        }

        // The first use of the input after its declaration assigns it in the
        // same straight-line run. Returning to any earlier raw read therefore
        // passes through that assignment before observing the value again.
        if raw_decl.end >= start {
            continue;
        }
        let Some(first) = raw_token.search(&clean[raw_decl.end..start], 0) else {
            continue;
        };
        let define = raw_decl.end + first[0].unwrap();
        let define_rhs = raw_decl.end + first[1].unwrap();
        if !statement_boundary(clean, define)
            || re(r"[ \t]*=(?!=)")
                .match_at(&clean[define_rhs..start], 0)
                .is_none()
            || boundary.search(&clean[define..start], 0).is_some()
            || unsafe_macros
                .iter()
                .any(|token| token.search(&clean[define..start], 0).is_some())
        {
            continue;
        }

        // Every use of the shared scaling temporary belongs to a recognized
        // pair. This includes pairs with a different output, which stay intact.
        let tmp_decl = local(tmp).unwrap();
        let related = matches
            .iter()
            .filter(|other| group(clean, other, 2) == tmp)
            .count();
        if temporary.find_all(&clean[tmp_decl.end..part.end]).len() != 2 * related
            || [raw_decl, tmp_decl, local(dst).unwrap()]
                .iter()
                .any(|decl| decl.end > start)
        {
            continue;
        }

        let indent = group(clean, hit, 1);
        let newline = group(clean, hit, 5);
        let store_indent = group(clean, hit, 6);
        let replacement = [
            indent,
            raw,
            &cs(" &= "),
            mask_text,
            &cs(";"),
            newline,
            store_indent,
            dst,
            &cs(" = "),
            raw,
            &cs(" * "),
            scale_text,
            &cs(";"),
        ]
        .concat();
        let site = (start, end, replacement);
        groups
            .entry((tmp.to_vec(), dst.to_vec(), mask, scale))
            .or_default()
            .push(site.clone());
        singles.push(site);
        if singles.len() >= LIMIT {
            break;
        }
    }

    let mut out: Vec<_> = singles
        .into_iter()
        .map(|site| (cs(SINGLE), edit(source, &[site])))
        .collect();
    out.extend(
        groups
            .into_values()
            .filter(|sites| sites.len() > 1)
            .map(|sites| (cs(GROUP), edit(source, &sites))),
    );
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "reuse_scaled_mask_operand.variants" {
        return None;
    }
    let [source, function, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(function), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = concat!(
        "void f(int mode) {\n",
        "unsigned short first;\nunsigned short second;\nunsigned short other;\n",
        "unsigned short result;\nunsigned short edge;\nint masked;\n",
        "switch (mode) {\ncase 0: {\n",
        "first = input();\nresult = (first >> 5) & 0xFC;\n",
        "masked = first & 0x1F;\nresult = masked * 8;\nbreak;\n}\ncase 1: {\n",
        "second = input();\nresult = (second >> 5) & 0xFC;\n",
        "masked = second & 0x1F;\nresult = masked * 8;\nbreak;\n}\ncase 2: {\n",
        "other = input();\nedge = (other >> 5) & 0xFC;\n",
        "masked = other & 0x1F;\nedge = masked * 8;\nconsume(edge);\nreturn;\n}\n",
        "default: return;\n}\nconsume(result);\n}\n",
    );

    #[test]
    fn groups_repeated_masks_for_the_same_scaled_output() {
        let children = variants(&cs(SOURCE), &cs("f"), &[]);
        assert_eq!(children.len(), 4);
        let expected = SOURCE
            .replace(
                "masked = first & 0x1F;\nresult = masked * 8;",
                "first &= 0x1F;\nresult = first * 8;",
            )
            .replace(
                "masked = second & 0x1F;\nresult = masked * 8;",
                "second &= 0x1F;\nresult = second * 8;",
            );
        assert!(children.contains(&(cs(GROUP), cs(&expected))));
    }

    #[test]
    fn preserves_the_input_and_temporary_when_a_path_may_observe_them() {
        let children = |text: &str, header: &str| variants(&cs(text), &cs("f"), &cs(header));
        let changed_first = |text: &str, header: &str| {
            children(text, header)
                .iter()
                .any(|(_, child)| word(child).contains("first &= 0x1F"))
        };
        for altered in [
            SOURCE.replace(
                "result = masked * 8;\nbreak;",
                "result = masked * 8;\nconsume(first);\nbreak;",
            ),
            SOURCE.replace(
                "result = (first >> 5)",
                "touch(&(first));\nresult = (first >> 5)",
            ),
            SOURCE.replace("masked = first", "if (mode != 0)\nmasked = first"),
            SOURCE.replace("result = (first >> 5)", "again:\nresult = (first >> 5)"),
            SOURCE.replace("unsigned short first;", "volatile unsigned short first;"),
            SOURCE.replace("masked = first & 0x1F", "masked = first & 0x10000"),
        ] {
            assert!(!changed_first(&altered, ""));
        }
        assert!(children(
            &SOURCE.replace("consume(result);", "consume(masked, result);"),
            ""
        )
        .is_empty());
        let hidden_control =
            SOURCE.replace("result = (first >> 5)", "ALIAS();\nresult = (first >> 5)");
        assert!(!changed_first(
            &hidden_control,
            "#define ALIAS() LABEL()\n#define LABEL() again:"
        ));
        assert!(!changed_first(SOURCE, "#define OBSERVE() touch(&first)"));
    }
}
