//! measured_guarded_index.py: a measured inverted entry test and indexed-pointer operand order.
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re};
use super::wave5_l_util::*;
use super::cs;

fn joined(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (k, l) in lines.iter().enumerate() {
        if k > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

/// `variants(source, name, header, rows)`. `None`: `normalized_integer_lines` met a non-ASCII hex digit (keep the Python).
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    if !(20..=80).contains(&rows.len()) {
        return Some(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = joined(&normalized_integer_lines(&lefts)?);
    let witness_re = re(
        r"slti \$(?P<condition>\w+), \$(?P<index>\w+), 2\nxori \$(?P=condition), \$(?P=condition), 1\nbeqz \$(?P=condition), [^\n]+\nmove \$\w+, \$zero\nsll \$(?P<scaled>\w+), \$(?P=index), 2\naddu \$\w+, \$(?P=scaled), \$(?P<base>\w+)",
    );
    let Some(witness) = witness_re.search(&target, 0) else { return Some(vec![]) };
    let (condition, index, scaled, base) = (
        esc(group(&target, &witness, 1)),
        esc(group(&target, &witness, 2)),
        esc(group(&target, &witness, 3)),
        esc(group(&target, &witness, 4)),
    );
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let candidate = joined(&normalized_integer_lines(&rights)?);
    if re(&format!(r"slti \${condition}, \${index}, 2\nbnez \${condition}, ")).search(&candidate, 0).is_none() {
        return Some(vec![]);
    }
    if re(&format!(r"addu \$\w+, \${base}, \${scaled}")).search(&candidate, 0).is_none() {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    if end == 0 || re(r"\b(?:volatile|asm|__asm__|__LINE__|__repair_guard)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    part.end = end;
    let source_re = re(&format!(
        r"if\s*\(\s*(?P<index>{IDENT})\s*>=\s*2\s*\)\s*\{{\s*(?P<dst>{IDENT})\s*=\s*\(\s*(?P=index)\s*\*\s*4\s*\)\s*\+\s*(?P<base>{IDENT})\s*;"
    ));
    let body = part.body().to_vec();
    let hits = source_re.find_all(&body);
    if hits.len() != 1 {
        return Some(vec![]);
    }
    let hit = &hits[0];
    let (hi, hd, hb) = (group(&body, hit, 1), group(&body, hit, 2), group(&body, hit, 3));
    if hi == hd || hi == hb || hd == hb {
        return Some(vec![]);
    }
    if !locals_for(&part).iter().any(|d| d.name(&part) == hi && d.type_(&part) == ['s', '3', '2']) {
        return Some(vec![]);
    }
    let sig = &part.clean[..part.opening];
    if re(&format!(r"\bvoid\s*\*\s*{}\s*\)", esc(hb))).search(sig, 0).is_none() {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
    let original = &source[start + hs..start + he];
    let has = |p: &str| original.windows(p.len()).any(|w| w.iter().collect::<String>() == p);
    if has("/*") || has("//") || original.contains(&'#') {
        return Some(vec![]);
    }
    let t = |x: &[char]| x.iter().collect::<String>();
    let replacement = format!(
        "__repair_guard = ({} < 2) ^ 1;\n    if (__repair_guard) {{\n        {} = (void *) ((u32) ({} * 4) + (u32) {});",
        t(hi),
        t(hd),
        t(hi),
        t(hb)
    );
    let fixed = edit(source, &[(start, start, cs("\n    s32 __repair_guard;")), (start + hs, start + he, cs(&replacement))]);
    Some(vec![("measured_guarded_index".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_guarded_index.variants" => Some(answer(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows(a[3])))),
        _ => None,
    }
}
