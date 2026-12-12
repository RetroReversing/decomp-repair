//! Hoist an identical integer shift from two guarded arms to their common tail.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "hoist_shared_shift_after_guarded_arms";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 126,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(text: &[char]) -> String {
    text.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "goto ") || !contains(source, " << ") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    // The decompiler materializes the same shift on all edges, including the
    // jump from the first guard to the end of the second guard.
    let shape = re_m(&format!(
        concat!(
            r"(?s)^([ \t]*)if[ \t]*\([ \t]*({id})[ \t]*==[ \t]*0[ \t]*\)[ \t]*\{{[ \t]*\r?\n",
            r"[ \t]*(({id})[ \t]*=[ \t]*({id})[ \t]*<<[ \t]*(?:0x[0-9a-fA-F]+|\d+)[ \t]*;)[ \t]*\r?\n",
            r"[ \t]*if[ \t]*\(([^\n();]+)\)[ \t]*\{{[ \t]*\r?\n",
            r"(.*?)^[ \t]*goto[ \t]+({id})[ \t]*;[ \t]*\r?\n",
            r"[ \t]*\}}[ \t]*\r?\n[ \t]*\}}[ \t]*else[ \t]*\{{[ \t]*\r?\n",
            r"(.*?)^[ \t]*\3[ \t]*\r?\n",
            r"[ \t]*if[ \t]*\(\6\)[ \t]*\{{[ \t]*\r?\n",
            r"(.*?)^[ \t]*\8:[ \t]*\r?\n",
            r"[ \t]*\3[ \t]*\r?\n[ \t]*\}}[ \t]*\r?\n[ \t]*\}}"
        ),
        id = IDENT
    ));
    let guard = re(&format!(
        r"^[ \t]*{IDENT}[ \t]*!=[ \t]*(?:0x[0-9a-fA-F]+|\d+)[ \t]*$"
    ));
    let flow = re_m(&format!(
        r"\b(?:goto|return|break|continue|case|default)\b|^[ \t]*(?:{IDENT}[ \t]*:|#)"
    ));
    let simple = re_m(&format!(
        r"^[ \t]*{IDENT}(?:\.{IDENT})?[ \t]*=[ \t]*(?:0x[0-9a-fA-F]+|\d+)[ \t]*;[ \t]*\r?\n"
    ));
    let balanced = |code: &[char]| {
        let mut depth = 0;
        for &ch in code {
            match ch {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth < 0 {
                return false;
            }
        }
        depth == 0
    };
    let macros = super::csource::blank(header);
    let plain_local = |word: &str, typ: &str, before: usize| {
        let decl = re_m(&format!(r"^[ \t]*{typ}[ \t]+{word}[ \t]*;"));
        let escaped = re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{word}\b"));
        let macro_ = re_m(&format!(r"^[ \t]*#[ \t]*define\b[^\n]*\b{word}\b"));
        let declarations = finditer(&decl, &part.clean, part.opening + 1, before);
        let [declaration] = declarations.as_slice() else {
            return false;
        };
        crate::scan::brace_balance(
            &part.clean,
            part.opening as isize,
            span(declaration, 0).0 as isize,
        ) == Some(1)
            && escaped.search(part.body(), 0).is_none()
            && macro_.search(&part.clean, 0).is_none()
            && macro_.search(&macros, 0).is_none()
            && super::loaded_byte_repairs::declarators(part.body(), &cs(word)).len() == 1
            && !super::loaded_byte_repairs::complex_declarator(part.body(), &cs(word))
    };
    let mut edits: Vec<Edit> = Vec::new();
    for candidate in finditer(&shape, &part.clean, part.opening + 1, part.end) {
        let get = |i| group(&part.clean, &candidate, i);
        let indent = string(get(1));
        let condition = string(get(2));
        let shift = string(get(3));
        let dest = string(get(4));
        let input = string(get(5));
        let label = string(get(8));
        let (start, end) = span(&candidate, 0);
        if dest == input
            || dest == condition
            || guard.search(get(6), 0).is_none()
            || !plain_local(&dest, "s32", start)
            || !plain_local(&input, "(?:s16|u16|s32|u32)", start)
            || re(&format!(r"\b{label}\b")).find_all(part.body()).len() != 2
        {
            continue;
        }
        let vars = re(&format!(r"\b(?:{dest}|{input})\b"));
        if vars.search(get(6), 0).is_some()
            || [get(7), get(9), get(10)].iter().any(|body| {
                !balanced(body) || flow.search(body, 0).is_some() || vars.search(body, 0).is_some()
            })
            || simple.find_all(get(7)).len() < 2
        {
            continue;
        }
        let original = |i| string(group(source, &candidate, i));
        let extra = original(6);
        let fallback = original(7);
        let primary = original(9);
        let adjusted = original(10);
        edits.push((start,end,cs(&format!(
            "{indent}if ({condition} != 0) {{\n{primary}{indent}if ({extra}) {{\n{adjusted}{indent}}}\n{indent}}} else if ({extra}) {{\n{fallback}{indent}}}\n{indent}{shift}"
        ))));
    }
    if edits.is_empty() {
        vec![]
    } else {
        vec![(cs(FAMILY), edit(source, &edits))]
    }
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "hoist_shared_shift_after_guarded_arms.variants" {
        return None;
    }
    let [source, function, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(function), &text(header)),
        |(family, code)| tuple(&[s(family), s(code)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void shade(s32 deep, s32 mode) {
    s32 packed;
    s16 palette;
    palette = choose();
    if (deep == 0) {
        packed = palette << 16;
        if (mode != 96) {
            a = 176;
            b = 176;
            goto joined;
        }
    } else {
        a = read_a();
        b = read_b();
        packed = palette << 16;
        if (mode != 96) {
            a >>= 1;
            b >>= 1;
        joined:
            packed = palette << 16;
        }
    }
    emit(packed >> 3);
}";

    #[test]
    fn puts_the_adjustment_arm_first_and_calculates_the_shift_once() {
        let children = variants(&cs(SOURCE), &cs("shade"), &[]);
        assert_eq!(children.len(), 1);
        let changed = string(&children[0].1);
        assert!(changed.contains("if (deep != 0) {\n        a = read_a();"));
        assert!(changed.contains("} else if (mode != 96) {\n            a = 176;"));
        assert_eq!(changed.matches("packed = palette << 16;").count(), 1);
        assert!(!changed.contains("joined"));
    }

    #[test]
    fn preserves_a_required_edge_or_a_read_of_the_intermediate_value() {
        for changed in [
            SOURCE.replace(
                "    emit(packed >> 3);",
                "    if (again) goto joined;\n    emit(packed >> 3);",
            ),
            SOURCE.replace("a >>= 1;", "a = packed;"),
            SOURCE.replace("mode != 96", "packed != 96"),
            SOURCE.replace("    s32 packed;", "    {\n        s32 packed;\n    }"),
            SOURCE.replace(
                "    palette = choose();",
                "    palette = choose();\n    save(&palette);",
            ),
        ] {
            assert!(variants(&cs(&changed), &cs("shade"), &[]).is_empty());
        }
    }
}
