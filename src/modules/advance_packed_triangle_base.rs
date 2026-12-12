//! Keep the byte base as the induction variable when a packed triangle cursor is just a view.
use super::c_scan::enclosing_block;
use super::integer_repair_support::{address_taken, edit, locals_for, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "advance_packed_triangle_base";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 129,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->encoded + 3;") || !contains(source, " += 6;") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..function.opening]);
    if contains(&context, "##")
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b[us](?:8|16|32)\s*;")
            .search(&context, 0)
            .is_some()
        || re(r"(?m)^\s*#").search(function.body(), 0).is_some()
    {
        return vec![];
    }
    let loop_start = re_m(&format!(
        r"^[ \t]*do \{{\r?\n[ \t]*const u16 \*({IDENT}) = \(\(const ({IDENT}) \*\)({IDENT})\)->encoded \+ 3;\r?\n"
    ));
    let unsafe_flow = re_m(&format!(
        r"^[ \t]*{IDENT}:(?!=)|\b(?:asm|__asm__|__asm|goto)\b"
    ));
    let tail = re_m(&format!(
        r"(?m)^([ \t]*)(?P<cursor>{IDENT}) \+= 6;\r?\n[ \t]*(?P<base>{IDENT}) = \(u8 \*\)\((?P=cursor) - 3\);\r?\n(?P<decrement>[ \t]*(?P<next>{IDENT}) = (?P<count>{IDENT}) - 1;\r?\n)[ \t]*(?P=count) = (?P=next);\r?\n[ \t]*\}} while \((?P=next) > 0\);"
    ));
    let local_declarations = locals_for(&function);
    let string = |chars: &[char]| chars.iter().collect::<String>();
    let mut out = Vec::new();
    for start in finditer(&loop_start, clean, function.opening, function.end) {
        let (start_at, after_declaration) = span(&start, 0);
        let cursor = string(group(clean, &start, 1));
        let kind = string(group(clean, &start, 2));
        let base = string(group(clean, &start, 3));
        let Some(open) = clean[start_at..after_declaration]
            .iter()
            .position(|&ch| ch == '{')
            .map(|offset| start_at + offset)
        else {
            continue;
        };
        let Some(close_at) = close(clean, open, '{', '}') else {
            continue;
        };
        let ending = finditer(&tail, clean, after_declaration, function.end);
        let Some(ending) = ending.iter().find(|ending| {
            let (lo, hi) = span(ending, 0);
            lo < close_at && hi > close_at
        }) else {
            continue;
        };
        let capture = |key| group(clean, ending, tail.names[key]);
        if capture("cursor") != cs(&cursor) || capture("base") != cs(&base) {
            continue;
        }
        let count = string(capture("count"));
        let next = string(capture("next"));
        let layout = re(&format!(
            r"\btypedef\s+union\s*\{{\s*struct\s*\{{\s*u16\s+indices\[3\]\s*,\s*texture\[3\]\s*;\s*\}}\s*{IDENT}\s*;\s*u16\s+encoded\[6\]\s*;\s*\}}\s*{kind}\s*;"
        ));
        let (tail_at, _) = span(ending, 0);
        let body = &clean[after_declaration..tail_at];
        let visible = |declaration: usize| {
            enclosing_block(clean, declaration as isize, function.opening as isize)
                .and_then(|block| usize::try_from(block).ok())
                .and_then(|block| close(clean, block, '{', '}'))
                .is_some_and(|end| end > close_at)
        };
        let changed_cursor = re(&format!(
            r"(?:\+\+|--)\s*\b(?:{base}|{cursor})\b|\b(?:{base}|{cursor})\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^-])?=(?!=))"
        ));
        if layout.search(&context, 0).is_none()
            || unsafe_flow.search(body, 0).is_some()
            || changed_cursor.search(body, 0).is_some()
            || address_taken(function.body(), &cs(&cursor))
            || address_taken(function.body(), &cs(&base))
            || finditer(
                &re_m(&format!(r"^[ \t]*u8\s+\*\s*{base};\r?$")),
                clean,
                function.opening,
                start_at,
            )
            .iter()
            .filter(|declaration| visible(span(declaration, 0).0))
            .count() != 1
            || finditer(
                &re(&format!(r"\b{IDENT}\s+(?:const\s+|volatile\s+)?\*+\s*{base}\b\s*[=;,\[]")),
                clean,
                function.opening,
                function.end,
            )
            .len() != 1
            || [&count, &next].iter().any(|local| {
                !local_declarations.iter().any(|decl| {
                    decl.end <= start_at
                        && visible(decl.start)
                        && decl.name(&function) == cs(local)
                        && matches!(string(decl.type_(&function)).as_str(), "u32" | "s32")
                })
            })
            || re_m(&format!(
                r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:(?:{kind}|u8|u16|s32|u32)|[^\r\n]*\b(?:{base}|{cursor}|{count}|{next}))\b"
            ))
            .search(&context, 0)
            .is_some()
        {
            continue;
        }

        // Six halfwords advance the record by twelve bytes. The +3 view bias
        // and the -3 in the assignment cancel. Keep the real base loop-carried.
        let (decrement_start, decrement_end) = span(ending, tail.names["decrement"]);
        let mut replacement = source[decrement_start..decrement_end].to_vec();
        replacement.extend(group(clean, ending, 1).iter().copied());
        replacement.extend(cs(&format!("{base} += 0xC;\n")));
        out.push((
            cs(FAMILY),
            edit(source, &[(tail_at, decrement_end, replacement)]),
        ));
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "advance_packed_triangle_base.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHAPE: &str = concat!(
        "void f(void) {\nu8 *base;\ns32 count;\ns32 next;\n",
        "do {\nconst u16 *words = ((const Shape *)base)->encoded + 3;\n",
        "use(words[0]);\n",
        "words += 6;\nbase = (u8 *)(words - 3);\n",
        "next = count - 1;\ncount = next;\n} while (next > 0);\n}\n"
    );
    const LAYOUT: &str =
        "typedef union { struct { u16 indices[3], texture[3]; } fields; u16 encoded[6]; } Shape;";

    fn children(source: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(header))
    }

    #[test]
    fn keeps_the_byte_base_and_places_its_advance_before_count_publication() {
        let variants = children(SHAPE, LAYOUT);
        assert_eq!(variants.len(), 1);
        let source: String = variants[0].1.iter().collect();
        assert!(source.contains("next = count - 1;\nbase += 0xC;\ncount = next;"));
        assert!(!source.contains("words += 6;"));
    }

    #[test]
    fn declines_base_changes_escaping_and_different_record_sizes() {
        for prefix in [
            "base++;\n",
            "words++;\n",
            "use(&base);\n",
            "use(&words);\n",
            "label:\n",
        ] {
            assert!(children(
                &SHAPE.replace("use(words[0]);", &format!("{prefix}use(words[0]);")),
                LAYOUT
            )
            .is_empty());
        }
        assert!(children(SHAPE, &LAYOUT.replace("encoded[6]", "encoded[7]")).is_empty());
        assert!(children(&SHAPE.replace("s32 count;", "volatile s32 count;"), LAYOUT).is_empty());
    }

    #[test]
    fn ignores_declarations_in_a_finished_sibling_block() {
        let counter = SHAPE
            .replace("s32 count;", "{\ns32 count;\n}")
            .replace("void f(void)", "volatile s32 count;\nvoid f(void)");
        let pointer = SHAPE
            .replace("u8 *base;", "{\nu8 *base;\n}")
            .replace("void f(void)", "u8 *volatile base;\nvoid f(void)");
        assert!(children(&counter, LAYOUT).is_empty());
        assert!(children(&pointer, LAYOUT).is_empty());
    }
}
