//! Narrow a bounded texture coordinate together with the byte packed into the same vertex.
use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "narrow_textured_vertex_components";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 114,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(chars: &[char]) -> String {
    chars.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->ba") || !contains(source, "->t") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    let arch = cs("mips");
    for (kind, width, signed) in [
        ("s8", 8, true),
        ("s16", 16, true),
        ("u16", 16, false),
        ("s32", 32, true),
    ] {
        if scalar(&cs(kind), &context, Some(&arch), &[]) != Some((width, signed)) {
            return vec![];
        }
    }
    if contains(&context, "##") {
        return vec![];
    }
    let directive = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let macros = finditer(&directive, &context, 0, context.len());
    let uses_macro = |token: &crate::pyre::Regex| {
        macros
            .iter()
            .any(|definition| token.search(group(&context, definition, 0), 0).is_some())
    };
    // The whole vertex identifies which texture coordinate and byte sit together.
    // Require the depth store before S/T, and the pointer advance right after BA.
    let vertex = re_m(&format!(
        concat!(
            r"^[ \t]*({id})->z = [^;{{}}\r\n]+;\r?\n",
            r"[ \t]*\1->s = [^;{{}}\r\n]+;\r?\n",
            r"[ \t]*\1->t = \(s16\)\s*({id});\r?\n",
            r"[ \t]*\{{\r?\n[ \t]*s32 {id} = [^;{{}}\r\n]+;\r?\n",
            r"[ \t]*\1->rg = [^;{{}}\r\n]+;\r?\n[ \t]*\}}\r?\n",
            r"[ \t]*\{{\r?\n[ \t]*s32 ({id}) = (\(\(s32\) \(({id}) << 0x10\) >> 8\));\r?\n",
            r"[ \t]*\1->ba = \(s16\) \(\3 \+ \({id} & 0xFF\)\);\r?\n",
            r"[ \t]*\}}\r?\n[ \t]*\1\+\+;"
        ),
        id = IDENT,
    ));
    let mut groups: BTreeMap<(String, String), Vec<Vec<Edit>>> = BTreeMap::new();
    for hit in finditer(&vertex, clean, part.opening + 1, part.end) {
        let vertex_start = span(&hit, 0).0;
        let output = string(group(clean, &hit, 1));
        let texture = string(group(clean, &hit, 2));
        let blue = string(group(clean, &hit, 5));
        let Some(open) = enclosing_block(clean, vertex_start as isize, part.opening as isize)
            .and_then(|at| usize::try_from(at).ok())
        else {
            continue;
        };
        let blue_token = re(&format!(r"\b{blue}\b"));
        if uses_macro(&blue_token) {
            continue;
        }
        let Some(end) = close(clean, open, '{', '}') else {
            continue;
        };
        let mentions = finditer(&blue_token, clean, open + 1, end - 1);
        if mentions.len() != 3 {
            continue;
        }
        let decl = re_m(&format!(r"^[ \t]*(u16)[ \t]+{blue}[ \t]*;"));
        let write = re_m(&format!(
            r"^[ \t]*{blue} = (\(\(({IDENT}) & 0x1F\) \* 8\));"
        ));
        let declarations = finditer(&decl, clean, open + 1, vertex_start);
        let writes = finditer(&write, clean, open + 1, vertex_start);
        let ([declaration], [assignment]) = (declarations.as_slice(), writes.as_slice()) else {
            continue;
        };
        let declaration_start = span(declaration, 0).0;
        let assignment_start = span(assignment, 0).0;
        if declaration_start >= assignment_start
            || enclosing_block(clean, declaration_start as isize, part.opening as isize)
                != Some(open as isize)
        {
            continue;
        }
        let (type_lo, type_hi) = span(declaration, 1);
        let (value_lo, value_hi) = span(assignment, 1);
        let packed = string(group(clean, assignment, 2));
        let (high_lo, high_hi) = span(&hit, 4);
        // The signed and unsigned byte interpretations differ by 256.
        // After multiplication by 256 and the final halfword store that difference disappears.
        groups.entry((output, texture)).or_default().push(vec![
            (type_lo, type_hi, cs("s8")),
            (
                value_lo,
                value_hi,
                cs(&format!("(s8)(({packed} & 0x1F) << 3)")),
            ),
            (high_lo, high_hi, cs(&format!("((s32){blue} * 256)"))),
        ]);
    }

    let mut result = Vec::new();
    for ((output, texture), vertices) in groups {
        if vertices.len() < 2 {
            continue;
        }
        let token = re(&format!(r"\b{texture}\b"));
        if uses_macro(&token) {
            continue;
        }
        let declaration = re_m(&format!(r"^[ \t]*(s32)[ \t]+{texture}[ \t]*;"));
        let declarations = finditer(&declaration, clean, part.opening + 1, part.end);
        let [decl] = declarations.as_slice() else {
            continue;
        };
        let declaration_start = span(decl, 0).0;
        if enclosing_block(clean, declaration_start as isize, part.opening as isize)
            != Some(part.opening as isize)
        {
            continue;
        }
        let write = re_m(&format!(
            r"^[ \t]*{texture} = \(\({IDENT} & 0xFF\) \* 0x10\);"
        ));
        let read = re_m(&format!(r"^[ \t]*{output}->t = \(s16\)\s*{texture};"));
        let writes = finditer(&write, clean, part.opening + 1, part.end);
        let reads = finditer(&read, clean, part.opening + 1, part.end);
        if writes.is_empty() || reads.len() < vertices.len() {
            continue;
        }
        let mut uses = vec![span(decl, 0)];
        uses.extend(writes.iter().map(|hit| span(hit, 0)));
        uses.extend(reads.iter().map(|hit| span(hit, 0)));
        if finditer(&token, clean, part.opening + 1, part.end)
            .iter()
            .any(|hit| {
                let (lo, hi) = span(hit, 0);
                !uses.iter().any(|&(start, end)| start <= lo && hi <= end)
            })
        {
            continue;
        }
        let (lo, hi) = span(decl, 1);
        let mut edits: Vec<Edit> = vec![(lo, hi, cs("s16"))];
        edits.extend(vertices.into_iter().flatten());
        result.push((cs(FAMILY), edit(source, &edits)));
        if result.len() == 6 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "narrow_textured_vertex_components.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, code)| tuple(&[s(family), s(code)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed char s8;\ntypedef signed short s16;\ntypedef unsigned short u16;\ntypedef signed int s32;";
    const VERTEX: &str = "{
u16 blue;
texture = ((textureWord & 0xFF) * 0x10);
blue = ((colorWord & 0x1F) * 8);
out->z = z;
out->s = s;
out->t = (s16) texture;
{
s32 high = red;
out->rg = (s16) (high + green);
}
{
s32 high = ((s32) (blue << 0x10) >> 8);
out->ba = (s16) (high + (opacity & 0xFF));
}
out++;
}";

    fn proposals(first: &str, second: &str) -> Vec<(Text, Text)> {
        let src =
            format!("void emit(int mode) {{\ns32 texture;\nif (mode) {first}\nelse {second}\n}}");
        variants(&cs(&src), &cs("emit"), &cs(HEADER))
    }

    #[test]
    fn stages_both_widths_for_repeated_vertex_writes() {
        let result = proposals(VERTEX, VERTEX);
        assert_eq!(result.len(), 1);
        let code = string(&result[0].1);
        assert!(code.contains("s16 texture;"));
        assert_eq!(code.matches("s8 blue;").count(), 2);
        assert_eq!(
            code.matches("blue = (s8)((colorWord & 0x1F) << 3);")
                .count(),
            2
        );
        assert_eq!(code.matches("s32 high = ((s32)blue * 256);").count(), 2);
    }

    #[test]
    fn declines_exposed_locals_or_a_differently_ordered_depth_write() {
        for changed in [
            VERTEX.replace("out++;", "inspect(&blue);\nout++;"),
            VERTEX.replace("out++;", "inspect(&texture);\nout++;"),
            VERTEX
                .replace("out->z = z;\n", "")
                .replace("out++;", "out->z = z;\nout++;"),
            VERTEX.replace("opacity & 0xFF", "opacity"),
        ] {
            assert!(proposals(&changed, VERTEX).is_empty());
        }
    }
}
