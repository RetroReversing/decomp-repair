//! Delay an integer copy until after an independent pointer load and null
//! return. This shortens the destination's live range across the guard.
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "sink_copy_past_null_guard";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 166,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    if re(r"\b(?:goto|asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let locals = locals_for(&part);
    let shape = re_m(&format!(
        r"^([ \t]*({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*;[ \t]*\n)[ \t]*({IDENT})[ \t]*=[ \t]*{IDENT}[ \t]*->[ \t]*{IDENT}[ \t]*;[ \t]*\n[ \t]*if[ \t]*\([ \t]*({IDENT})[ \t]*==[ \t]*(?:NULL|0)[ \t]*\)[ \t]*\{{\s*return[ \t]*;\s*\}}[ \t]*\n"
    ));
    let mut result = Vec::new();
    for hit in shape.find_all(body) {
        let (start, end) = span(&hit, 0);
        let (_, copy_end) = span(&hit, 1);
        let destination = group(body, &hit, 2);
        let value = group(body, &hit, 3);
        let pointer = group(body, &hit, 4);
        if group(body, &hit, 5) != pointer
            || destination == pointer
            || value == pointer
            || value == destination
        {
            continue;
        }

        let prefix = &body[..start];
        if prefix.iter().filter(|&&c| c == '{').count()
            != prefix.iter().filter(|&&c| c == '}').count()
            || rstrip(prefix).last().is_some_and(|c| !";}".contains(*c))
            || re(r"\s*else\b").match_at(body, end).is_some()
        {
            continue;
        }
        let offset = part.opening + 1;
        if ![destination, value].iter().all(|local| {
            locals
                .iter()
                .any(|decl| decl.end <= start + offset && decl.name(&part) == *local)
        }) {
            continue;
        }

        // A macro can hide an observation of either local, or replace the copy
        // itself. Scan definitions in both sources, including continued lines.
        let mut context = String::from_iter(header);
        context.push('\n');
        context.extend(source.iter());
        let context = cs(&context.replace("\\\n", ""));
        let (dst, val): (String, String) = (destination.iter().collect(), value.iter().collect());
        if re(&format!(r"(?&)\s*(?:\(\s*)+\b(?:{dst}|{val})\b"))
            .search(body, 0)
            .is_some()
        {
            continue;
        }
        if re_m(&format!(r"^[ \t]*#[ \t]*define[^\n]*\b(?:{dst}|{val})\b"))
            .search(&context, 0)
            .is_some()
        {
            continue;
        }

        let code = edit(
            source,
            &[
                (offset + start, offset + copy_end, vec![]),
                (
                    offset + end,
                    offset + end,
                    source[offset + start..offset + copy_end].to_vec(),
                ),
            ],
        );
        result.push((cs(FAMILY), code));
        if result.len() == 4 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "sink_copy_past_null_guard.variants" || args.len() != 3 {
        return None;
    }
    let children = variants(&text(args[0]), &text(args[1]), &text(args[2]));
    Some(list(&children, |(family, code)| {
        tuple(&[s(family), s(code)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const COPY: &str = "    x = horizontal;\n";
    const GUARD: &str =
        "    parts = object->parts;\n    if (parts == NULL) {\n        return;\n    }\n";
    const SOURCE: &str = "void f(Object *object) {\n    int x;\n    int horizontal;\n    Part *parts;\n    horizontal = measure();\n    x = horizontal;\n    parts = object->parts;\n    if (parts == NULL) {\n        return;\n    }\n    draw(parts, x);\n}\n";

    fn run(source: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(header))
    }

    #[test]
    fn sinks_copy_while_preserving_the_pointer_load_and_guard() {
        let expected = SOURCE.replace(&format!("{COPY}{GUARD}"), &format!("{GUARD}{COPY}"));
        assert_eq!(run(SOURCE, ""), vec![(cs(FAMILY), cs(&expected))]);
    }

    #[test]
    fn leaves_observable_dependent_or_conditionally_executed_copies_alone() {
        for source in [
            SOURCE.replace("int x;", "volatile int x;"),
            SOURCE.replace(
                "horizontal = measure();",
                "save(&x);\n    horizontal = measure();",
            ),
            SOURCE.replace(
                "horizontal = measure();",
                "save(&(x));\n    horizontal = measure();",
            ),
            SOURCE.replace("if (parts == NULL)", "if (x == 0)"),
            SOURCE.replace(
                "    x = horizontal;",
                "    if (ready)\n        x = horizontal;",
            ),
            SOURCE.replace(
                "    draw(parts, x);",
                "    else { fallback(); }\n    draw(parts, x);",
            ),
        ] {
            assert!(run(&source, "").is_empty(), "{source}");
        }
        assert!(run(SOURCE, "#define NULL (x = 1)").is_empty());
    }
}
