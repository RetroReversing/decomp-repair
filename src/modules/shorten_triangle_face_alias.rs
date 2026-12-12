//! Keep a typed face alias through culling and use the stable byte base for later reads.
use super::c_scan::enclosing_block;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "shorten_triangle_face_alias";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 131,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->fields.indices[2]")
        || !(contains(source, "->packed") || contains(source, "->parts.left < 0x141"))
    {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..function.opening]);
    if contains(&context, "##") || re(r"(?m)^\s*#").search(function.body(), 0).is_some() {
        return vec![];
    }
    let declare = re_m(&format!(
        r"^[ \t]*({IDENT}) \*({IDENT}) = \(\1 \*\)({IDENT});\r?\n"
    ));
    let cull = re_m(&format!(
        r"^[ \t]*if \(\({IDENT}\([^\r\n;]*\) > 0\) && [^\r\n;]+\{{\r?\n"
    ));
    let screen_bounds = re_m(r"^[ \t]*if \([^\r\n;]+\{\r?\n");
    let depth_bounds = re_m(&format!(
        r"^[ \t]*if \(\({IDENT} < {IDENT}\) && \({IDENT} < {IDENT}\)\) \{{\r?\n"
    ));
    let text = |chars: &[char]| chars.iter().collect::<String>();
    let scope_end = |position| {
        enclosing_block(clean, position as isize, function.opening as isize)
            .and_then(|start| usize::try_from(start).ok())
            .and_then(|start| close(clean, start, '{', '}'))
    };
    let mut out = Vec::new();
    for declaration in finditer(&declare, clean, function.opening, function.end) {
        let (started, initialized) = span(&declaration, 0);
        let [kind, alias, base] = [1, 2, 3].map(|n| text(group(clean, &declaration, n)));
        let packed = re(&format!(
            r"\btypedef\s+union\s*\{{\s*struct\s*\{{\s*u16\s+indices\[3\]\s*,\s*texture\[3\]\s*;\s*\}}\s*fields\s*;\s*u16\s+encoded\[6\]\s*;\s*\}}\s*{kind}\s*;"
        ));
        let Some(end) = scope_end(started) else {
            continue;
        };
        if packed.search(&context, 0).is_none()
            || address_taken(function.body(), &cs(&base))
            || address_taken(function.body(), &cs(&alias))
        {
            continue;
        }
        let base_declaration = re_m(&format!(r"^[ \t]*u8 \*{base};\r?$"));
        let base_is_local = finditer(&base_declaration, clean, function.opening, started)
            .iter()
            .any(|m| scope_end(span(m, 0).0).is_some_and(|close| close > end));
        let pointer_declarations = re(&format!(
            r"\b{IDENT}\s+(?:const\s+|volatile\s+)?\*+\s*(?:const\s+|volatile\s+)?{base}\b\s*[=;,\[]"
        ));
        if !base_is_local
            || finditer(&pointer_declarations,clean,function.opening,function.end).len()!=1
            || re_m(&format!(
                r"(?m)^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:[^\r\n]*\b)?(?:{base}|{alias}|{kind})\b"
            )).search(&context,0).is_some()
        {
            continue;
        }

        let gates = finditer(&cull, clean, initialized, end);
        let boundary = gates
            .iter()
            .find(|gate| text(group(clean, gate, 0)).matches("->packed").count() == 3)
            .map(|gate| span(gate, 0))
            .or_else(|| {
                let gates = finditer(&screen_bounds, clean, initialized, end);
                let screen = gates.iter().find(|gate| {
                    let test = text(group(clean, gate, 0));
                    test.matches("->parts.left < 0x141").count() == 3
                        && test.matches(".parts.top < 0xF1").count() == 3
                })?;
                let after_screen = span(screen, 0).1;
                let tests = finditer(&depth_bounds, clean, after_screen, end);
                let depth = tests.first()?;
                if scope_end(span(depth, 0).0) != scope_end(after_screen) {
                    return None;
                }
                Some((span(screen, 0).0, span(depth, 0).1))
            });
        let Some((guard, accepted)) = boundary else {
            continue;
        };
        let field = re(&format!(
            r"\b{alias}(?=->fields\.(?:indices|texture)\[[012]\])"
        ));
        if finditer(&field, clean, initialized, guard).len() < 3 {
            continue;
        }
        let uses = finditer(&re(&format!(r"\b{alias}\b")), clean, initialized, end);
        let fields = finditer(&field, clean, initialized, end);
        if uses.len() != fields.len() {
            continue;
        }

        let mut edits: Vec<Edit> = Vec::new();
        let replacement = cs(&format!("(({kind} *){base})"));
        let mut last = accepted;
        for field in &fields {
            let (lo, hi) = span(field, 0);
            if lo < accepted {
                continue;
            }
            last = hi;
            edits.push((lo, hi, replacement.clone()));
        }
        if edits.len() < 3 {
            continue;
        }
        let stability = re(&format!(
            r"(?:\+\+|--)\s*\b{base}\b|\b{base}\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^-])?=(?!=))|\b{IDENT}\s+(?:const\s+|volatile\s+)?\*+\s*{base}\b|\b(?:asm|__asm__|__asm)\b"
        ));
        if stability.search(&clean[initialized..last], 0).is_some() {
            continue;
        }
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "shorten_triangle_face_alias.variants" {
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

    const FACE: &str =
        "typedef union { struct { u16 indices[3], texture[3]; } fields; u16 encoded[6]; } Face;";
    const FUNCTION: &str = concat!(
        "void f(void) {\nu8 *base;\ndo {\nFace *alias = (Face *)base;\n",
        "a = alias->fields.indices[2];\nb = alias->fields.indices[1];\nc = alias->fields.indices[0];\n",
        "if ((visible(a->packed, b->packed, c->packed) > 0) && keep) {\n",
        "x = alias->fields.texture[2];\ny = alias->fields.indices[1];\nz = alias->fields.texture[0];\n}\n",
        "base += 12;\n} while (remaining);\n}\n"
    );

    fn propose(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(FACE))
    }

    #[test]
    fn keeps_the_alias_for_culling_and_inlines_only_its_later_reads() {
        let children = propose(FUNCTION);
        assert_eq!(children.len(), 1);
        let text: String = children[0].1.iter().collect();
        assert!(text.contains("a = alias->fields.indices[2];"));
        assert!(text.contains("x = ((Face *)base)->fields.texture[2];"));
        assert!(text.contains("base += 12;"));
    }

    #[test]
    fn declines_a_changed_or_escaped_base_and_a_different_gate() {
        for bad in [
            FUNCTION.replace("x = alias", "base++;\nx = alias"),
            FUNCTION.replace("x = alias", "touch(&base);\nx = alias"),
            FUNCTION.replace("Face *alias =", "u8 *volatile base;\nFace *alias ="),
            FUNCTION.replace("c->packed", "c->other"),
        ] {
            assert!(propose(&bad).is_empty());
        }
    }

    #[test]
    fn keeps_early_index_reads_when_the_cull_uses_screen_and_depth_bounds() {
        let source = FUNCTION.replace(
            "if ((visible(a->packed, b->packed, c->packed) > 0) && keep) {\n",
            concat!(
                "if ((p->parts.left < 0x141 || q->parts.left < 0x141 || r->parts.left < 0x141) && ",
                "(p->screen.parts.top < 0xF1 || q->screen.parts.top < 0xF1 || r->screen.parts.top < 0xF1)) {\n",
                "if ((near < maximum) && (minimum < far)) {\n",
            ),
        ).replace("base += 12;", "}\nbase += 12;");
        let result = propose(&source);
        assert_eq!(result.len(), 1);
        let text: String = result[0].1.iter().collect();
        assert!(text.contains("a = alias->fields.indices[2];"));
        assert!(text.contains("x = ((Face *)base)->fields.texture[2];"));
        assert!(propose(&source.replace("minimum < far", "minimum > far")).is_empty());
        assert!(propose(
            &source.replace("r->screen.parts.top < 0xF1", "r->screen.parts.top < 0xEF")
        )
        .is_empty());
    }
}
