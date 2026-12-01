//! An explicit low-byte mask on a shifted local can change the instruction
//! selected by legacy GCC. It is redundant when every use stores to a byte.
use super::csource::blank;
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "mask_shift_for_byte_stores";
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

fn spelling(text: &[char]) -> String {
    text.iter().collect()
}

pub(super) fn macro_mentions(context: &[char], name: &str) -> bool {
    let definition = re_m(&format!(
        r"^[ \t]*#[ \t]*define[ \t]+({IDENT})(\([^\n)]*\))?([^\n]*)"
    ));
    let word = re(&format!(r"\b{name}\b"));
    for hit in definition.find_all(context) {
        if group(context, &hit, 1) == cs(name) {
            return true;
        }
        let parameters = hit[4].is_some().then(|| group(context, &hit, 2));
        if parameters.is_some_and(|params| word.search(params, 0).is_some()) {
            continue;
        }
        if word.search(group(context, &hit, 3), 0).is_some() {
            return true;
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let mut context = spelling(header);
    context.push('\n');
    context.extend(source.iter());
    let context = blank(&cs(&context.replace("\\\n", "")));
    if re_m(r"##|\b(?:asm|__asm__)\b|^[ \t]*#[ \t]*include\b")
        .search(&context, 0)
        .is_some()
    {
        return vec![];
    }

    let mut children = Vec::new();
    for decl in locals_for(&part) {
        if !matches!(
            spelling(decl.type_(&part)).as_str(),
            "s16" | "u16" | "short"
        ) {
            continue;
        }
        let local = spelling(decl.name(&part));
        if macro_mentions(&context, &local) {
            continue;
        }
        let shift = re_m(&format!(
            r"^[ \t]*({local})[ \t]*=[ \t]*(({IDENT}|\([ \t]*{IDENT}[ \t]*\*[ \t]*{IDENT}[ \t]*\))[ \t]*>>[ \t]*8)[ \t]*;"
        ));
        let Some(write) = shift.search(&part.clean, decl.end) else {
            continue;
        };
        if span(&write, 0).1 >= part.end {
            continue;
        }
        let lhs = span(&write, 1);
        let rhs = span(&write, 2);
        let stores = re_m(&format!(
            r"^[ \t]*({IDENT})[ \t]*->[ \t]*({IDENT})[ \t]*\[[ \t]*[0-9]+[ \t]*\][ \t]*=[ \t]*({local})[ \t]*;"
        ));
        let Some(first) = stores.search(&part.clean, rhs.1) else {
            continue;
        };
        if span(&first, 0).1 >= part.end {
            continue;
        }
        let pointer = spelling(group(&part.clean, &first, 1));
        let member = spelling(group(&part.clean, &first, 2));
        let allowed_refs: Vec<_> = stores
            .find_all(&part.clean)
            .iter()
            .filter(|hit| {
                let (start, end) = span(hit, 0);
                start > rhs.1
                    && end < part.end
                    && group(&part.clean, hit, 1) == cs(&pointer)
                    && group(&part.clean, hit, 2) == cs(&member)
            })
            .map(|hit| span(hit, 3))
            .collect();
        let uses = re(&format!(r"\b{local}\b"));
        if finditer(&uses, &part.clean, part.opening + 1, part.end)
            .iter()
            .map(|hit| span(hit, 0))
            .any(|hit| hit != decl.name_span && hit != lhs && !allowed_refs.contains(&hit))
        {
            continue;
        }

        // Use the pointer's declared aggregate type, not a guessed field width
        // from a same-named field elsewhere in the translation unit.
        let ptr_decl = re(&format!(r"\b({IDENT})[ \t]*\*+[ \t]*{pointer}\b"));
        let declarations = ptr_decl.find_all(&part.clean[part.opening..part.end]);
        let [ptr] = declarations.as_slice() else {
            continue;
        };
        let body = &part.clean[part.opening..part.end];
        let declarator = re(&format!(
            r"\b(?:{IDENT}[ \t]+)+\**[ \t]*{pointer}[ \t]*(?:[;=,\[])"
        ));
        if declarator.find_all(body).len() != 1 {
            continue;
        }
        let record = spelling(group(body, ptr, 1));
        let alias = re(&format!(
            r"\btypedef\s+struct(?:\s+{IDENT})?\s*\{{([^{{}}]*)\}}\s*{record}\s*;"
        ));
        let aliases = alias.find_all(&context);
        let [alias] = aliases.as_slice() else {
            continue;
        };
        let fields = group(&context, alias, 1);
        let byte_field = re(&format!(
            r"(?:^|;)\s*(?:unsigned\s+char|u8)\s+{member}\s*\[\s*[0-9]+\s*\]\s*;"
        ));
        if byte_field.search(fields, 0).is_none()
            || [&pointer, &member, &record, &local]
                .iter()
                .any(|word| macro_mentions(&context, word))
            || ["u8", "u16", "s16"]
                .iter()
                .any(|ty| macro_mentions(&context, ty))
            || re(r"\btypedef\s+[^;{}]+\b(?:u8|u16|s16)\s*;")
                .find_all(&context)
                .iter()
                .any(|hit| {
                    let text = spelling(group(&context, hit, 0));
                    let plain = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    !matches!(
                        plain.as_str(),
                        "typedef unsigned char u8;"
                            | "typedef unsigned short u16;"
                            | "typedef short s16;"
                            | "typedef signed short s16;"
                    )
                })
        {
            continue;
        }

        let mut masked = cs("(");
        masked.extend_from_slice(&source[rhs.0..rhs.1]);
        masked.extend(cs(") & 255"));
        children.push((cs(FAMILY), edit(source, &[(rhs.0, rhs.1, masked)])));
        if children.len() == 4 {
            break;
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "mask_shift_for_byte_stores.variants" || args.len() != 3 {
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

    const SOURCE: &str = "typedef struct { int pad; u8 bytes[4]; } Vertex;\nvoid f(int a, int b) {\n    Vertex *v;\n    s16 color;\n    v = verts;\n    color = (a * b) >> 8;\n    v->bytes[3] = color;\n    v++;\n    v->bytes[3] = color;\n}\n";

    fn run(source: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(header))
    }

    #[test]
    fn masks_shift_whose_uses_are_all_byte_stores() {
        let expected = SOURCE.replace("(a * b) >> 8", "((a * b) >> 8) & 255");
        let children = vec![(cs(FAMILY), cs(&expected))];
        assert_eq!(run(SOURCE, ""), children);
        assert_eq!(run(SOURCE, "#define WRITE(color) sink(color)"), children);
    }

    #[test]
    fn leaves_wider_shadowed_and_observable_uses_alone() {
        for source in [
            SOURCE.replace("u8 bytes[4]", "u16 bytes[4]"),
            SOURCE.replace("    v++;", "    use(color);"),
            SOURCE.replace("    v++;", "    use(b ? color : a);"),
            SOURCE.replace("    v++;", "    { Other *v; }"),
            SOURCE.replace("    v++;", "    { OtherPtr v; }"),
            SOURCE.replace("    v++;", "    observe(&color);"),
        ] {
            assert!(run(&source, "").is_empty(), "{source}");
        }
        assert!(run(SOURCE, "#define OBSERVE() use(color)").is_empty());
    }
}
