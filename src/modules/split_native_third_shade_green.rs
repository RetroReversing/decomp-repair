//! Separate the third green halfword used by unscaled triangle paths.
use super::c_scan::enclosing_block;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "split_native_third_shade_green";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 133,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->fields.indices[0]") || !contains(source, "& 0x7E0") {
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
        || re_m(r"^[ \t]*#").search(function.body(), 0).is_some()
        || re(r"\bgoto\s*\*").search(function.body(), 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bu16\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }

    let extract = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = M2C_FIELD\([^;\r\n]*->fields\.indices\[0\][^;\r\n]*, u16 \*, 6\);\r?\n",
            r"[ \t]*{id} = [^;\r\n]+;\r?\n",
            r"[ \t]*({id}) = \(\(u32\) \(\1 & 0xF800\) >> 8\);\r?\n",
            r"[ \t]*({id}) = \(u16\) \(\(u32\) \(\1 & 0x7E0\) >> 3\);\r?\n",
            r"[ \t]*{id} = \(\(\1 & 0x1F\) \* 8\);"
        ),
        id = IDENT,
    ));
    let block_at = |at| {
        enclosing_block(clean, at as isize, function.opening as isize)
            .and_then(|at| usize::try_from(at).ok())
    };
    let labels = re_m(&format!(r"(?:^|[;{{}}])\s*({IDENT})\s*:(?!:)"));
    let text = |chars: &[char]| chars.iter().collect::<String>();
    let mut groups = BTreeMap::<String, Vec<[(usize, usize); 2]>>::new();
    for hit in finditer(&extract, clean, function.opening, function.end) {
        let (start, after) = span(&hit, 0);
        let red = text(group(clean, &hit, 2));
        let green = text(group(clean, &hit, 3));
        let Some(block) = block_at(start) else {
            continue;
        };
        let Some(stop) = close(clean, block, '{', '}') else {
            continue;
        };
        let refs = re(&format!(r"\b{green}\b"));
        let uses = finditer(&refs, clean, block, stop);
        let [write, read] = uses.as_slice() else {
            continue;
        };
        let packed = re_m(&format!(
            concat!(
                r"^[ \t]*s32 ({id}) = \(\(s32\) \({red} << 0x10\) >> 8\);\r?\n",
                r"[ \t]*{id}->rg = \(s16\) \(\1 \+ ({green})\);"
            ),
            id = IDENT,
            red = red,
            green = green,
        ));
        let packs = finditer(&packed, clean, after, stop);
        let [pack] = packs.as_slice() else { continue };
        let write = span(write, 0);
        let read = span(read, 0);
        if write != span(&hit, 3) || read != span(pack, 2) {
            continue;
        }
        // A jump into the live range could reach the pack without the renamed definition.
        if re(r"\b(?:case\b[^:;{{}}]*|default)\s*:")
            .search(&clean[start..read.0], 0)
            .is_some()
            || finditer(&labels, clean, start, read.0).iter().any(|label| {
                let label = text(group(clean, label, 1));
                finditer(
                    &re(&format!(r"\bgoto\s+{label}\b")),
                    clean,
                    function.opening,
                    function.end,
                )
                .iter()
                .any(|jump| {
                    let (from, _) = span(jump, 0);
                    from < start || from > read.1
                })
            })
        {
            continue;
        }
        groups.entry(green).or_default().push([write, read]);
    }

    let mut out = Vec::new();
    for (green, pairs) in groups {
        if pairs.len() != 2 || address_taken(function.body(), &cs(&green)) {
            continue;
        }
        let declaration = re_m(&format!(r"^([ \t]*)u16 {green};(\r?\n)"));
        let declarations = finditer(&declaration, clean, function.opening, function.end);
        let [decl] = declarations.as_slice() else {
            continue;
        };
        let (decl_start, decl_end) = span(decl, 0);
        let local = format!("{green}FaceShade");
        if decl_end >= pairs[0][0].0
            || block_at(decl_start) != Some(function.opening)
            || re(&format!(r"\b{local}\b")).search(clean, 0).is_some()
            || re(&format!(r"\b{local}\b")).search(&context, 0).is_some()
            || re_m(&format!(
                r"^[ \t]*#[ \t]*(?:define|undef)[^\r\n]*\b{green}\b"
            ))
            .search(&context, 0)
            .is_some()
            || finditer(
                &re(&format!(r"\b{green}\b")),
                clean,
                function.opening,
                function.end,
            )
            .len()
                <= 5
        {
            continue;
        }

        let replacement = cs(&local);
        let mut edits: Vec<Edit> = pairs
            .into_iter()
            .flatten()
            .map(|(a, b)| (a, b, replacement.clone()))
            .collect();
        let indent = text(group(clean, decl, 1));
        let newline = text(group(clean, decl, 2));
        edits.push((
            decl_end,
            decl_end,
            cs(&format!("{indent}u16 {local};{newline}")),
        ));
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "split_native_third_shade_green.variants" {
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

    const ARM: &str = concat!(
        "v = M2C_FIELD(lookup(face->fields.indices[0]), u16 *, 6);\n",
        "b = 0;\n",
        "r = ((u32) (v & 0xF800) >> 8);\n",
        "g = (u16) ((u32) (v & 0x7E0) >> 3);\n",
        "b = ((v & 0x1F) * 8);\n",
        "{\ns32 high = ((s32) (r << 0x10) >> 8);\n",
        "out->rg = (s16) (high + g);\n}\n",
    );

    fn candidate(first: &str, second: &str) -> Vec<(Text, Text)> {
        let source = format!(
            "void f(void) {{\nu16 g;\nif (a) {{\n{first}}}\nif (b) {{\n{second}}}\ng = next();\nout->rg = g;\n}}"
        );
        variants(&cs(&source), &cs("f"), &[])
    }

    #[test]
    fn shares_a_fresh_halfword_across_both_unscaled_paths() {
        let children = candidate(ARM, ARM);
        assert_eq!(children.len(), 1);
        let child: String = children[0].1.iter().collect();
        assert!(child.contains("u16 g;\nu16 gFaceShade;"));
        assert_eq!(child.matches("gFaceShade =").count(), 2);
        assert_eq!(child.matches("high + gFaceShade").count(), 2);
        assert!(child.contains("g = next();\nout->rg = g;"));
    }

    #[test]
    fn rejects_a_read_reached_without_the_new_definition() {
        let label = ARM.replace("{\ns32 high", "{\nready: ;\ns32 high");
        assert!(candidate(&format!("goto ready;\n{ARM}"), &label).is_empty());
    }

    #[test]
    fn rejects_an_intervening_write() {
        let changed = ARM.replace("{\ns32 high", "g = scale(g);\n{\ns32 high");
        assert!(candidate(ARM, &changed).is_empty());
    }
}
