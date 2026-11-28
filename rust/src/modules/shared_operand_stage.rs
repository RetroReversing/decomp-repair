//! shared_operand_stage.py: a leading load staged in one shared local at every statement that computes from it.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span, Edit};
use super::cs;
use std::collections::BTreeMap;

type Text = Vec<char>;

/// `frame_slot_alias_split._SIZES`: the byte size of each plain integer/float type spelling.
pub fn size_of(kind: &str) -> Option<u32> {
    Some(match kind {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 1,
        "s16" | "u16" | "short" | "unsigned short" => 2,
        "s32" | "u32" | "int" | "unsigned" | "unsigned int" | "f32" | "float" => 4,
        _ => return None,
    })
}

/// `variants(source, name)`: one `(family, new_source)` per load type with at least two statements.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let statement = re(&format!(
        r"(?<=[;{{}}])([ \t]*\n?[ \t]*)({IDENT})\s*=\s*(\(\*\(\(((?:unsigned\s+)?{IDENT})\s*\*\)\s*\(\(\(char\s*\*\)\s*({IDENT})\)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\)\)\))\s*(\*|<<|>>|\+|-|\||&)\s*([^;{{}}]+?)\s*;"
    ));
    let mut groups: BTreeMap<String, Vec<Vec<Option<usize>>>> = BTreeMap::new();
    for hit in finditer(&statement, clean, part.opening + 1, part.end) {
        let ty: String = group(clean, &hit, 4).iter().collect();
        let kind = ty.split_whitespace().collect::<Vec<_>>().join(" ");
        match size_of(&kind) {
            Some(n) if n <= 4 => {}
            _ => continue,
        }
        if group(clean, &hit, 2) == group(clean, &hit, 5) { continue; }
        groups.entry(kind).or_default().push(hit);
    }
    let mut result = vec![];
    for (kind, hits) in groups {
        if hits.len() < 2 { continue; }
        let stage = cs(&format!("__repair_stage_{}", kind.replace(' ', "_")));
        let word = re(&format!(r"\b{}\b", stage.iter().collect::<String>()));
        if word.search(source, 0).is_some() { continue; }
        let mut changes: Vec<Edit> = vec![(part.opening + 1, part.opening + 1, cs(&format!("\n  s32 {};", stage.iter().collect::<String>())))];
        let indent_re = re(r"[ \t]*$");
        for hit in &hits {
            let lead = group(clean, hit, 1);
            let m = indent_re.search(lead, 0).unwrap();
            let indent = slice(lead, m[0].unwrap(), m[1].unwrap());
            let st = stage.iter().collect::<String>();
            let s = |k: usize| group(clean, hit, k).iter().collect::<String>();
            let text = format!("{}{} = {};\n{}{} = {} {} {};", lead.iter().collect::<String>(), st, s(3), indent.iter().collect::<String>(), s(2), st, s(7), s(8));
            let (a, b) = span(hit, 0);
            changes.push((a, b, cs(&text)));
        }
        result.push((cs("shared_operand_stage"), edit(source, &changes)));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_operand_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
