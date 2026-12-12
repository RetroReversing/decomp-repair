//! Make the last packed texture access the native face loop's address base.
use super::c_scan::enclosing_block;
use super::csource::sub;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "stage_native_texture_anchor";
const MACRO: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 128,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->texture[1];") || !contains(source, "->indices[1];") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let start = function.opening;
    let stop = function.end;
    let text = |value: &[char]| value.iter().collect::<String>();
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..start]);
    if contains(&context, "##")
        || contains(&context, "__LINE__")
        || contains(&context, "__COUNTER__")
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bu16\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }
    let directives = re_m(&format!(
        r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b[^\r\n]*"
    ));
    let macros = finditer(&directives, &context, 0, context.len());
    let definitions: Vec<_> = macros
        .iter()
        .filter(|m| group(&context, m, 1) == cs("M2C_FIELD"))
        .collect();
    if definitions.is_empty()
        || definitions
            .iter()
            .any(|m| text(group(&context, m, 0)).trim() != MACRO)
    {
        return vec![];
    }
    let symbols: BTreeSet<_> = macros
        .iter()
        .map(|m| text(group(&context, m, 1)))
        .filter(|name| name != "M2C_FIELD")
        .collect();

    let read = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(\(({IDENT}) \*\)({IDENT})\)->texture\[1\];\r?\n"
    ));
    let word = re(&format!(r"\b{IDENT}\b"));
    let call = re(&format!(r"\b({IDENT})[ \t]*\("));
    let cast = re(&format!(
        r"\([ \t]*(?:[su](?:8|16|32)|{IDENT}[ \t]+\*)[ \t]*\)"
    ));
    let indirect_call = re(r"[)\]][ \t]*\(");
    let statement = re_m(&format!(r"^[ \t]*({IDENT}) = ([^;{{}}\r\n]+);\r?\n"));
    let volatile = |value: &str| {
        re_m(&format!(
            r"^[^;{{}}\r\n]*\bvolatile\b[^;{{}}\r\n]*\b{value}\b"
        ))
        .search(clean, 0)
        .is_some()
    };
    let local = |value: &str, at: usize| {
        let declared = re_m(&format!(r"^[ \t]*[su](?:8|16|32) {value};\r?$"));
        let visible = finditer(&declared, clean, start, at)
            .iter()
            .filter(|declaration| {
                let (location, _) = span(declaration, 0);
                enclosing_block(clean, location as isize, start as isize)
                    .and_then(|block| usize::try_from(block).ok())
                    .and_then(|block| close(clean, block, '{', '}'))
                    .is_some_and(|end| end > at)
            })
            .count();
        visible == 1 && !volatile(value) && !address_taken(function.body(), &cs(value))
    };
    let mut groups: BTreeMap<(String, String), Vec<Edit>> = BTreeMap::new();
    for site in finditer(&read, clean, start, stop) {
        let (from, after_read) = span(&site, 0);
        let [raw, kind, face] = [1, 2, 3].map(|n| text(group(clean, &site, n)));
        let Some(block) = enclosing_block(clean, from as isize, start as isize)
            .and_then(|at| usize::try_from(at).ok())
        else {
            continue;
        };
        let Some(end) = close(clean, block, '{', '}') else {
            continue;
        };
        let face_declaration = re_m(&format!(r"^[ \t]*u8 \*{face};\r?$"));
        let layout = re(&format!(
            r"\btypedef\s+struct\s*\{{\s*u16\s+indices\[4\]\s*,\s*texture\[4\]\s*;\s*\}}\s*{kind}\s*;"
        ));
        let unsigned = re_m(&format!(r"^[ \t]*u16 {raw};\r?$"));
        if layout.search(&context, 0).is_none()
            || finditer(&face_declaration, clean, start, from).len() != 1
            || finditer(&unsigned, clean, start, from).len() != 1
            || volatile(&face)
            || !local(&raw, from)
            || !matches!(
                clean[block..from].iter().rev().find(|c| !c.is_whitespace()),
                Some(';' | '{')
            )
        {
            continue;
        }

        let anchor = re_m(&format!(
            r"^[ \t]*{IDENT} = \(\({kind} \*\){face}\)->indices\[1\];\r?\n"
        ));
        let t_coord = re_m(&format!(
            r"^[ \t]*({IDENT}) = \({raw} & 0xFF\) \* 0x10;\r?\n"
        ));
        let s_coord = re_m(&format!(r"^[ \t]*({IDENT}) = \({raw} >> 8\) \* 0x10;\r?\n"));
        let tails = (
            finditer(&anchor, clean, after_read, end),
            finditer(&t_coord, clean, after_read, end),
            finditer(&s_coord, clean, after_read, end),
        );
        let ([last_index], [t], [s]) = (tails.0.as_slice(), tails.1.as_slice(), tails.2.as_slice())
        else {
            continue;
        };
        let destination = span(last_index, 0).1;
        let t_name = text(group(clean, t, 1));
        let s_name = text(group(clean, s, 1));
        let movement = [span(&site, 0), span(t, 0), span(s, 0)];
        let protected = [&raw, &face, &t_name, &s_name];
        if t_name == s_name
            || !local(&t_name, movement[1].0)
            || !local(&s_name, movement[2].0)
            || movement[1].0 >= movement[2].0
            || movement
                .iter()
                .any(|&(lo, hi)| lo < destination && destination < hi)
        {
            continue;
        }

        let touched = movement[2].1.max(destination);
        let mut covered = from;
        let mut color_reads = 0;
        for candidate in finditer(&statement, clean, from, touched) {
            let (lo, hi) = span(&candidate, 0);
            if lo != covered {
                break;
            }
            covered = hi;
            let lhs = text(group(clean, &candidate, 1));
            let rhs = group(clean, &candidate, 2);
            if finditer(&word, &clean[lo..hi], 0, hi - lo)
                .iter()
                .any(|token| symbols.contains(&text(group(&clean[lo..hi], token, 0))))
            {
                covered = 0;
                break;
            }
            if movement.contains(&(lo, hi)) {
                continue;
            }
            if !local(&lhs, lo)
                || protected.contains(&&lhs)
                || re(r"\+\+|--|=").search(rhs, 0).is_some()
                || indirect_call.search(&sub(&cast, rhs, &[]), 0).is_some()
                || finditer(&word, rhs, 0, rhs.len()).iter().any(|token| {
                    let value = text(group(rhs, token, 0));
                    [&raw, &t_name, &s_name].contains(&&value)
                })
                || finditer(&call, rhs, 0, rhs.len())
                    .iter()
                    .any(|identifier| group(rhs, identifier, 1) != cs("M2C_FIELD"))
            {
                covered = 0;
                break;
            }
            color_reads += usize::from(contains(rhs, "M2C_FIELD("));
        }
        if covered != touched || color_reads < 3 {
            continue;
        }

        // The loop pass combines addresses in reverse discovery order. Moving
        // this real read changes its chosen base without adding an induction variable.
        let insertion = movement
            .iter()
            .flat_map(|&(lo, hi)| source[lo..hi].iter().copied())
            .collect();
        let edits = groups.entry((kind, face)).or_default();
        edits.extend(movement.iter().map(|&(lo, hi)| (lo, hi, vec![])));
        edits.push((destination, destination, insertion));
    }
    groups
        .into_values()
        .map(|edits| (cs(FAMILY), edit(source, &edits)))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "stage_native_texture_anchor.variants" {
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

    const FACE: &str = "typedef struct { u16 indices[4], texture[4]; } Face;";
    const ARM: &str = concat!(
        "{\nword = ((Face *)face)->texture[1];\n",
        "r = M2C_FIELD(colors, u16 *, 6);\n",
        "g = M2C_FIELD(colors + 8, u16 *, 6);\n",
        "b = M2C_FIELD(colors + 16, u16 *, 6);\n",
        "t = (word & 0xFF) * 0x10;\n",
        "packed = ((Face *)face)->indices[1];\n",
        "other = (r & 0xF800) >> 8;\n",
        "s = (word >> 8) * 0x10;\nuse(s, t);\n}\n",
    );

    fn propose(arm: &str) -> Vec<(Text, Text)> {
        let source = format!(
            "void f(void) {{\nu8 *face;\nu16 word;\nu16 r;\nu16 g;\nu16 b;\nu16 packed;\nu16 other;\ns16 s;\ns16 t;\n{arm}}}"
        );
        variants(&cs(&source), &cs("f"), &cs(&format!("{MACRO}\n{FACE}")))
    }

    #[test]
    fn moves_the_read_and_both_scales_after_the_final_index() {
        let children = propose(ARM);
        assert_eq!(children.len(), 1);
        let child: String = children[0].1.iter().collect();
        assert!(child.contains(concat!(
            "packed = ((Face *)face)->indices[1];\n",
            "word = ((Face *)face)->texture[1];\nt = (word & 0xFF) * 0x10;\n",
            "s = (word >> 8) * 0x10;\nother ="
        )));
    }

    #[test]
    fn accepts_the_same_scoped_color_name_in_sibling_arms() {
        let arm = ARM
            .replace("{\nword =", "{\ns16 shade;\nword =")
            .replace("other =", "shade =");
        let children = propose(&format!("{arm}{arm}"));
        assert_eq!(children.len(), 1);
        let source: String = children[0].1.iter().collect();
        assert_eq!(
            source
                .matches("packed = ((Face *)face)->indices[1];\nword =")
                .count(),
            2
        );
    }

    #[test]
    fn declines_crossing_an_effect_or_a_coordinate_read() {
        assert!(propose(&ARM.replace("other = (r", "other = (s")).is_empty());
        assert!(propose(&ARM.replace("g = M2C_FIELD", "touch();\ng = M2C_FIELD")).is_empty());
        assert!(propose(&ARM.replace("g = M2C_FIELD", "face = 0;\ng = M2C_FIELD")).is_empty());
        assert!(propose(&ARM.replace("g = M2C_FIELD", "touch(&word);\ng = M2C_FIELD")).is_empty());
    }
}
