//! Share the first red halfword across disjoint native triangle and quad paths.
use super::c_scan::enclosing_block;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "share_native_first_shade_red";
const RECORD_FAMILY: &str = "record_native_quad_first_shade_red";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, RECORD_FAMILY],
    needs: &["source", "name", "header"],
    order: 132,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct UsePair {
    variable: String,
    scope: (usize, usize),
    uses: [(usize, usize); 2],
    triangle: bool,
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->indices[3]") || !contains(source, "[-1] & 0xFFF") {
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
        || re(r"(?m)^\s*#").search(function.body(), 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bu16\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }
    let colors = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\(([^;\r\n]+), u16 \*, 6\);\r?\n[ \t]*({IDENT}) = \(u16\) \(\(u32\) \(\1 & 0xF800\) >> 8\);\r?\n"
    ));
    let triangle = re(&format!(r"\b{IDENT}\[-1\] & 0xFFF\b"));
    let quad = re(&format!(
        r"\(\(({IDENT}) \*\){IDENT}\)->indices\[3\] & 0xFFF\b"
    ));
    let labels = re_m(&format!(r"^[ \t]*({IDENT}):[ \t]*\r?$"));
    let text = |x: &[char]| x.iter().collect::<String>();
    let mut pairs = Vec::new();
    for hit in finditer(&colors, clean, function.opening, function.end) {
        let (at, after) = span(&hit, 0);
        let expression = group(clean, &hit, 2);
        let tri = triangle.search(expression, 0).is_some();
        if !tri {
            let Some(m) = quad.search(expression, 0) else {
                continue;
            };
            let kind = text(group(expression, &m, 1));
            let layout = re(&format!(
                r"\btypedef\s+struct\s*\{{\s*u16\s+indices\[4\]\s*,\s*texture\[4\]\s*;\s*\}}\s*{kind}\s*;"
            ));
            if layout.search(&context, 0).is_none() {
                continue;
            }
        }
        let variable = text(group(clean, &hit, 3));
        let Some(block) = enclosing_block(clean, at as isize, function.opening as isize)
            .and_then(|x| usize::try_from(x).ok())
        else {
            continue;
        };
        let Some(end) = close(clean, block, '{', '}') else {
            continue;
        };
        let declaration = re_m(&format!(r"^[ \t]*u16 {variable};\r?$"));
        let volatile = re_m(&format!(
            r"^[^;{{}}\r\n]*\bvolatile\b[^;{{}}\r\n]*\b{variable}\b"
        ));
        let macro_role = re_m(&format!(
            r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+[^\r\n]*\b{variable}\b"
        ));
        let declared = finditer(&declaration, clean, function.opening, at);
        if declared.len() != 1
            || enclosing_block(
                clean,
                span(&declared[0], 0).0 as isize,
                function.opening as isize,
            )
            .and_then(|p| usize::try_from(p).ok())
            .and_then(|p| close(clean, p, '{', '}'))
            .is_none_or(|close| close <= end)
            || volatile.search(clean, 0).is_some()
            || macro_role.search(&context, 0).is_some()
            || address_taken(function.body(), &cs(&variable))
        {
            continue;
        }
        let use_pattern = re(&format!(r"\b{variable}\b"));
        let uses = finditer(&use_pattern, clean, block, end);
        let [written, read] = uses.as_slice() else {
            continue;
        };
        let written = span(written, 0);
        let read = span(read, 0);
        let pack = re_m(&format!(
            r"^[ \t]*s32 {IDENT} = \(\(s32\) \(({variable}) << 0x10\) >> 8\);\r?$"
        ));
        let packs = finditer(&pack, clean, after, end);
        let [packed] = packs.as_slice() else { continue };
        if written != span(&hit, 3) || read != span(packed, 1) {
            continue;
        }
        if finditer(&labels, clean, after, read.0).iter().any(|label| {
            let id = text(group(clean, label, 1));
            finditer(
                &re(&format!(r"\bgoto\s+{id}\b")),
                clean,
                function.opening,
                function.end,
            )
            .iter()
            .any(|jump| {
                let (start, _) = span(jump, 0);
                start < at || start > read.1
            })
        }) {
            continue;
        }
        pairs.push(UsePair {
            variable,
            scope: (block, end),
            uses: [written, read],
            triangle: tri,
        });
    }

    let mut groups: BTreeMap<&str, Vec<&UsePair>> = BTreeMap::new();
    for pair in &pairs {
        groups.entry(&pair.variable).or_default().push(pair);
    }
    let mut out = Vec::new();
    let record_name = re(r"\bnativeRedRecord\b");
    if record_name.search(source, 0).is_none() && record_name.search(header, 0).is_none() {
        for (&role, uses) in &groups {
            if uses.len() != 4 || uses.iter().filter(|site| site.triangle).count() != 2 {
                continue;
            }
            let declaration = re_m(&format!(r"^([ \t]*)u16 {role};(\r?\n)"));
            let declarations = finditer(&declaration, clean, function.opening, function.end);
            let [declared] = declarations.as_slice() else {
                continue;
            };
            let (first, after) = span(declared, 0);
            if source[first..after] != clean[first..after]
                || finditer(
                    &re(&format!(r"\b{role}\b")),
                    clean,
                    function.opening,
                    function.end,
                )
                .len()
                    != 9
                || uses.iter().enumerate().any(|(i, a)| {
                    uses[i + 1..]
                        .iter()
                        .any(|b| a.scope.0 < b.scope.1 && b.scope.0 < a.scope.1)
                })
            {
                continue;
            }
            let indent = text(group(clean, declared, 1));
            let endline = text(group(clean, declared, 2));
            let mut edits = vec![(
                after,
                after,
                cs(&format!(
                    "{indent}struct {{ u16 value; }} nativeRedRecord;{endline}"
                )),
            )];
            edits.extend(
                uses.iter()
                    .filter(|site| !site.triangle)
                    .flat_map(|site| site.uses)
                    .map(|(start, end)| (start, end, cs("nativeRedRecord.value"))),
            );
            out.push((cs(RECORD_FAMILY), edit(source, &edits)));
        }
    }
    for (&destination, triangle_arms) in &groups {
        let references = re(&format!(r"\b{destination}\b"));
        if triangle_arms.len() != 2
            || triangle_arms.iter().any(|pair| !pair.triangle)
            || finditer(&references, clean, function.opening, function.end).len() != 5
        {
            continue;
        }
        for (&source_name, group) in &groups {
            if source_name == destination {
                continue;
            }
            let visible_quads: Vec<_> = group
                .iter()
                .filter(|pair| {
                    !pair.triangle
                        && !triangle_arms.iter().any(|other| {
                            pair.scope.0 < other.scope.1 && other.scope.0 < pair.scope.1
                        })
                })
                .collect();
            if visible_quads.len() != 2 {
                continue;
            }
            let replacement = cs(destination);
            let edits: Vec<Edit> = visible_quads
                .iter()
                .flat_map(|pair| pair.uses)
                .map(|(a, b)| (a, b, replacement.clone()))
                .collect();
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "share_native_first_shade_red.variants" {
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

    const HEADER: &str = "typedef struct { u16 indices[4], texture[4]; } Face;";
    const TRI: &str = concat!(
        "{\nraw = M2C_FIELD(((cursor[-1] & 0xFFF) * 8) + colors, u16 *, 6);\n",
        "triangleRed = (u16) ((u32) (raw & 0xF800) >> 8);\n",
        "{\ns32 packedHigh = ((s32) (triangleRed << 0x10) >> 8);\nemit(packedHigh);\n}\n}\n",
    );
    const QUAD: &str = concat!(
        "{\nraw = M2C_FIELD(((((Face *)base)->indices[3] & 0xFFF) * 8) + colors, u16 *, 6);\n",
        "quadRed = (u16) ((u32) (raw & 0xF800) >> 8);\n",
        "{\ns32 packedHigh = ((s32) (quadRed << 0x10) >> 8);\nemit(packedHigh);\n}\n}\n",
    );

    fn propose(first_quad: &str, extra: &str) -> Vec<(Text, Text)> {
        let source = format!(
            "void f(void) {{\nu16 raw;\nu16 triangleRed;\nu16 quadRed;\n{extra}{TRI}{TRI}{first_quad}{QUAD}}}\n"
        );
        variants(&cs(&source), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn shares_only_the_first_red_in_the_two_compatible_quad_paths() {
        let children = propose(QUAD, "");
        assert_eq!(children.len(), 1);
        let out: String = children[0].1.iter().collect();
        assert_eq!(out.matches("triangleRed = (u16)").count(), 4);
        assert_eq!(out.matches("quadRed = (u16)").count(), 0);
    }

    #[test]
    fn gives_the_quad_pair_a_one_field_record_after_their_shared_declaration() {
        let source = format!(
            "void f(void) {{\nu16 raw;\nu16 triangleRed;\n{TRI}{TRI}{}{}}}\n",
            QUAD.replace("quadRed", "triangleRed"),
            QUAD.replace("quadRed", "triangleRed")
        );
        let out = variants(&cs(&source), &cs("f"), &cs(HEADER));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, cs(RECORD_FAMILY));
        let child: String = out[0].1.iter().collect();
        assert_eq!(child.matches("nativeRedRecord.value = (u16)").count(), 2);
        assert_eq!(child.matches("triangleRed = (u16)").count(), 2);
    }

    #[test]
    fn requires_disjoint_paths_and_keeps_escaped_or_live_values_separate() {
        assert!(propose(QUAD, "emit(&triangleRed);\n").is_empty());
        assert!(propose(QUAD, "emit(triangleRed);\n").is_empty());
        let entered = QUAD.replace("{\ns32 packedHigh", "block_1:\n{\ns32 packedHigh");
        assert!(propose(&entered, "goto block_1;\n").is_empty());
        let more = QUAD.replace("{\ns32 packedHigh", "emit(quadRed);\n{\ns32 packedHigh");
        assert!(propose(&more, "").is_empty());
    }
}
