//! Reuse a halfword offset in disjoint palette and projected-texture switch arms.
//! The palette mask bounds the scaled offset to 62, and an unsigned texel
//! expanded by 16 fits a signed halfword. The target has a word spill for the
//! palette offset near the declaration of the reused scratch slot.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::wave6m_util::decode_rows;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "reuse_bounded_palette_and_texture_offset";
type Text = Vec<char>;
type Row = (Text, Text, Text);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "rows", "header"],
    order: 126,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(chars: &[char]) -> String {
    chars.iter().collect()
}

fn unused_offset_slots(rows: &[Row]) -> Vec<String> {
    let store = re(r"^sw\s+\$\w+,\s*0x([0-9a-f]+)\(\$sp\)$");
    let scale = re(r"^sll\s+(\$\w+),\s*\$\w+,\s*1$");
    let mut slots = Vec::new();
    for pair in rows.windows(2) {
        let Some(shift) = scale.match_at(&pair[0].1, 0) else { continue };
        let Some(spill) = store.match_at(&pair[1].1, 0) else { continue };
        let result = spelling(group(&pair[0].1, &shift, 1));
        let target = spelling(&pair[1].1);
        if !target.starts_with(&format!("sw {result},")) || !pair[1].2.is_empty() {
            continue;
        }
        let slot = format!("sp{}", spelling(group(&pair[1].1, &spill, 1)).to_ascii_uppercase());
        if !slots.contains(&slot) {
            slots.push(slot);
        }
    }
    slots
}

fn bypasses_assignment(clean: &[char], start: usize, end: usize, assignment: usize, use_at: usize) -> bool {
    let labels = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*:"));
    for label in finditer(&labels, clean, assignment, use_at) {
        let name = spelling(group(clean, &label, 1));
        let jumps = re(&format!(r"\bgoto\s+{name}\s*;"));
        if finditer(&jumps, clean, start, end).iter().any(|hit| {
            let at = span(hit, 0).0;
            !(assignment..use_at).contains(&at)
        }) {
            return true;
        }
    }
    false
}

fn extend_existing_offset(source: &[char], clean: &[char], start: usize, end: usize) -> Vec<(Text, Text)> {
    let labels = finditer(&re(r"\b(?:case\s+[^:{}]+|default)\s*:"), clean, start, end);
    let arm = |at| labels.partition_point(|label| span(label, 0).0 < at);
    let scaled = re_m(&format!(r"^[ \t]*({IDENT}) = ({IDENT}) \* 2;$"));
    let mut out = Vec::new();
    for scale in finditer(&scaled, clean, start, end) {
        let offset = spelling(group(clean, &scale, 1));
        let palette = spelling(group(clean, &scale, 2));
        let bound = re_m(&format!(r"^[ \t]*{palette} = \(\s*{IDENT} >> 8\) & 0x1F;$"));
        let decl = re_m(&format!(r"^[ \t]*s16 {offset};$"));
        let lookup = re(&format!(r"\*\(u16 \*\)\(\(u8 \*\){IDENT} \+ {offset}\)"));
        let scale_at = span(&scale, 0).0;
        if !finditer(&bound, clean, start, scale_at).iter().any(|hit| arm(span(hit, 0).0) == arm(scale_at))
            || !finditer(&lookup, clean, scale_at, end).iter().any(|hit| arm(span(hit, 0).0) == arm(scale_at))
            || finditer(&decl, clean, start, scale_at).len() != 1
        {
            continue;
        }
        let texture = re_m(&format!(r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, [1-9]\d*\) \* 0x10;$"));
        let offset_refs = finditer(&re(&format!(r"\b{offset}\b")), clean, start, end);
        for capture in finditer(&texture, clean, scale_at, end) {
            let raw_name = spelling(group(clean, &capture, 1));
            let capture_at = span(&capture, 0).0;
            let which = arm(capture_at);
            if raw_name == offset || which == arm(scale_at)
                || offset_refs.iter().any(|hit| arm(span(hit, 0).0) == which)
            {
                continue;
            }
            let refs_at_arm = |pattern: &crate::pyre::Regex| {
                finditer(pattern, clean, start, end).into_iter()
                    .filter(|hit| arm(span(hit, 0).0) == which).collect::<Vec<_>>()
            };
            let refs = refs_at_arm(&re(&format!(r"\b{raw_name}\b")));
            let write = re_m(&format!(
                r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\){IDENT} \+ 10\) = ({raw_name});$"
            ));
            let writes = refs_at_arm(&write);
            if refs.len() != 2 || writes.len() != 1 || span(&writes[0], 0).0 <= capture_at
                || bypasses_assignment(clean, start, end, capture_at, span(&writes[0], 0).0)
            {
                continue;
            }
            let (a, b) = span(&capture, 1);
            let (c, e) = span(&writes[0], 1);
            let child = edit(source, &[(a, b, cs(&offset)), (c, e, cs(&offset))]);
            out.push((cs(FAMILY), child));
            if out.len() == 4 { return out; }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "0x1F") || !contains(source, "M2C_FIELD") {
        return vec![];
    }
    let slots = unused_offset_slots(rows);
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if finditer(&re(r"\bswitch\s*\("), clean, part.opening, part.end).len() != 1 {
        return vec![];
    }
    if contains(source, "textureOffset") {
        return extend_existing_offset(source, clean, part.opening, part.end);
    }
    let labels = finditer(&re(r"\b(?:case\s+[^:{}]+|default)\s*:"), clean, part.opening, part.end);
    if labels.len() < 4 || slots.is_empty() {
        return vec![];
    }
    let arm = |at| labels.partition_point(|label| span(label, 0).0 < at);
    let declarations = [&clean[..part.opening], &blank(header)].concat();
    let palette_start = re_m(&format!(concat!(
        r"^[ \t]*({id})\s*=\s*\(\s*{id}\s*>>\s*8\s*\)\s*&\s*0x1F\s*;[ \t]*\n",
        r"[ \t]*if\s*\(\s*{id}\s*>\s*0\s*\)\s*\{{[ \t]*\n"
    ), id=IDENT));
    let texture = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, [1-9]\d*\) \* 0x10;$"
    ));
    let site = finditer(&texture, clean, part.opening, part.end);
    let mut out = Vec::new();
    for palette in finditer(&palette_start, clean, part.opening, part.end) {
        let palette_index = spelling(group(clean, &palette, 1));
        let (palette_at, insert_at) = span(&palette, 0);
        let lookup = re(&format!(r"\b({IDENT})\s*\[\s*{palette_index}\s*\]"));
        let lookups = finditer(&lookup, clean, palette_at, part.end);
        if lookups.len() != 1 || arm(span(&lookups[0], 0).0) != arm(palette_at)
            || bypasses_assignment(clean, part.opening, part.end, insert_at, span(&lookups[0], 0).0)
        {
            continue;
        }
        let table = spelling(group(clean, &lookups[0], 1));
        if re(&format!(r"\bextern\s+u16\s*\*\s*{table}\s*;")).search(&declarations, 0).is_none() {
            continue;
        }
        let index_refs = finditer(&re(&format!(r"\b{palette_index}\b")), clean, part.opening, part.end);
        if index_refs.len() != 3 || re(&format!(r"\bu16\s+{palette_index}\s*;"))
            .search(&clean[part.opening..palette_at], 0).is_none()
        {
            continue;
        }
        let mut variables: Vec<String> = Vec::new();
        for hit in &site {
            let variable = spelling(group(clean, hit, 1));
            if !variables.contains(&variable) {
                variables.push(variable);
            }
        }
        for variable in variables {
            let declaration = re_m(&format!(r"^[ \t]*s16\s+{variable}\s*;[ \t]*\n"));
            let declared = finditer(&declaration, clean, part.opening, part.end);
            if declared.len() != 1 || arm(span(&declared[0], 0).0) != 0 {
                continue;
            }
            let captures: Vec<_> = site.iter().filter(|hit| group(clean, hit, 1) == cs(&variable)).collect();
            let stores = re_m(&format!(r"^[ \t]*{IDENT}->t = ({variable});$"));
            let writes = finditer(&stores, clean, part.opening, part.end);
            let refs = finditer(&re(&format!(r"\b{variable}\b")), clean, part.opening, part.end);
            if captures.len() < 3 || captures.len() != writes.len() || refs.len() != captures.len() * 2 + 1 {
                continue;
            }
            let arms: Vec<_> = captures.iter().map(|hit| arm(span(hit, 0).0)).collect();
            if arms.windows(2).any(|pair| pair[0] == pair[1])
                || captures.iter().zip(&writes).any(|(hit, write)| {
                    let capture = span(hit, 0).0;
                    let store = span(write, 0).0;
                    capture >= store || arm(capture) != arm(store) || arm(capture) == arm(palette_at)
                       || bypasses_assignment(clean, part.opening, part.end, capture, store)
                })
            {
                continue;
            }
            for slot in &slots {
                let anchor = re_m(&format!(r"^([ \t]*)s32\s+{slot}\s*;[ \t]*\n"));
                let anchors = finditer(&anchor, clean, part.opening, part.end);
                let uses = finditer(&re(&format!(r"\b{slot}\b")), clean, part.opening, part.end);
                if anchors.len() != 1 || uses.len() != 1 || arm(span(&anchors[0], 0).0) != 0 {
                    continue;
                }
                let (from, to) = span(&declared[0], 0);
                let (slot_from, slot_to) = span(&anchors[0], 0);
                let (lookup_from, lookup_to) = span(&lookups[0], 0);
                let indent = spelling(group(clean, &anchors[0], 1));
                let mut edits: Vec<Edit> = vec![
                    (from, to, vec![]),
                    (slot_from, slot_to, cs(&format!("{indent}s16 textureOffset;\n"))),
                    (insert_at, insert_at, cs(&format!("textureOffset = {palette_index} * 2;\n"))),
                    (lookup_from, lookup_to, cs(&format!("*(u16 *)((u8 *){table} + textureOffset)"))),
                ];
                edits.extend(captures.iter().map(|hit| span(hit, 1)).chain(writes.iter().map(|hit| span(hit, 1)))
                    .map(|(a, b)| (a, b, cs("textureOffset"))));
                out.push((cs(FAMILY), edit(source, &edits)));
                if out.len() == 4 { return out; }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "reuse_bounded_palette_and_texture_offset.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &decode_rows(args[2]), &text(args[3])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = concat!(
        "extern u16 *paletteData;\n",
        "void f(int kind) {\ns16 lane;\ns32 sp144;\nswitch (kind) {\n",
        "case 1: {\nu16 palette;\npalette = (tag >> 8) & 0x1F;\nif (count > 0) {\n",
        "use(paletteData[palette]);\n}\nbreak;\n}\n",
        "case 2:\nlane = M2C_FIELD(texels, u8 *, 5) * 0x10;\nout->t = lane;\nbreak;\n",
        "case 3:\nlane = M2C_FIELD(texels, u8 *, 5) * 0x10;\nout->t = lane;\nbreak;\n",
        "case 4:\nlane = M2C_FIELD(texels, u8 *, 5) * 0x10;\nout->t = lane;\nbreak;\n}\n}"
    );

    fn rows() -> Vec<Row> {
        vec![
            (cs("r"), cs("sll $v0, $v0, 1"), cs("sll $s0, $v0, 1")),
            (cs("<"), cs("sw $v0, 0x144($sp)"), vec![]),
        ]
    }

    #[test]
    fn reuses_the_halfword_between_independent_arms() {
        let found = variants(&cs(SOURCE), &cs("f"), &rows(), &[]);
        assert_eq!(found.len(), 1);
        let code = spelling(&found[0].1);
        assert!(code.contains("s16 textureOffset;"));
        assert!(code.contains("textureOffset = palette * 2;"));
        assert!(code.contains("*(u16 *)((u8 *)paletteData + textureOffset)"));
        assert_eq!(code.matches("out->t = textureOffset;").count(), 3);
    }

    #[test]
    fn carries_the_existing_halfword_into_an_independent_triangle() {
        let initial = variants(&cs(SOURCE), &cs("f"), &rows(), &[]).remove(0).1;
        let extended = spelling(&initial).replace("switch (kind)", "u32 second;\nswitch (kind)").replace(
            "}\n}",
            "case 5:\nsecond = M2C_FIELD(texels, u8 *, 5) * 0x10;\n*(s16 *)((u8 *)out + 10) = second;\nbreak;\n}\n}",
        );
        let children = variants(&cs(&extended), &cs("f"), &rows(), &[]);
        assert_eq!(children.len(), 1);
        let child = spelling(&children[0].1);
        assert!(child.contains("*(s16 *)((u8 *)out + 10) = textureOffset;"));
        assert!(!child.contains("second = M2C_FIELD"));
    }

    #[test]
    fn rejects_changed_width_dynamic_uses_or_an_occupied_anchor() {
        for source in [
            SOURCE.replace("u8 *, 5", "u16 *, 5"),
            SOURCE.replace("out->t = lane;", "use(lane); out->t = lane;"),
            SOURCE.replace("switch (kind)", "use(sp144); switch (kind)"),
        ] {
            assert!(variants(&cs(&source), &cs("f"), &rows(), &[]).is_empty());
        }
        assert!(variants(&cs(SOURCE), &cs("f"), &[], &[]).is_empty());
    }
}
