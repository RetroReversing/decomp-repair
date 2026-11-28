//! measured_record_byte_offset.py: scaled word pointers corrected when the target indexes records by bytes
//! (`*(&result + offset)` -> `*(s32 *) ((char *) &result + (index * 0x184))`), given the target/candidate assembly rows.
//! `variants` returns `None` when `mips::normalized_integer_lines` declines (a non-ASCII hexadecimal digit).
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, slice, span};
use super::{cs, escape};

const FAMILY: &str = "measured_record_byte_offset";
type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn joined(lines: Vec<Text>) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

/// `variants(source, name, header, rows)`; each row is `(label, target_line, candidate_line)`.
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(Text, Text)>> {
    if !(25..=50).contains(&rows.len()) {
        return Some(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = joined(normalized_integer_lines(&lefts)?);
    let target_rx = re(&format!(
        r"sll \$v1, \$s0, 1\naddu \$v1, \$v1, \$s0\nsll \$v1, \$v1, 5\naddu \$v1, \$v1, \$s0\nsll \$v1, \$v1, 2\nlui \$a0, %hi\((?P<base>{IDENT})\)\naddiu \$a0, \$a0, %lo\((?P=base)\)\naddu \$a0, \$v1, \$a0\nlui \$at, %hi\((?P<out>{IDENT})\)\naddu \$at, \$at, \$v1\nsw \$v0, %lo\((?P=out)\)\(\$at\)"
    ));
    let Some(witness) = target_rx.search(&target, 0) else { return Some(vec![]) };
    let (w_base, w_out) = (group(&target, &witness, target_rx.names["base"]).to_vec(), group(&target, &witness, target_rx.names["out"]).to_vec());
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let candidate = joined(normalized_integer_lines(&rights)?);
    if !candidate.windows(15).any(|w| w.iter().copied().eq("sll $s0, $s0, 4".chars())) {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    part.end = end;
    let source_rx = re(&format!(
        r"(?P<decl>\bs32\s+(?P<offset>{IDENT})\s*;)(?P<middle>[\s\S]*?)\b(?P=offset)\s*=\s*(?P<index>{IDENT})\s*\*\s*0x184\s*;\s*\*\(\s*&(?P<out>{IDENT})\s*\+\s*(?P=offset)\s*\)\s*=\s*(?P<allocator>{IDENT}\s*\([^;{{}}]*\))\s*;\s*(?P<call>{IDENT})\s*\(\s*(?P=offset)\s*\+\s*&(?P<base>{IDENT})\s*,\s*(?P<object>{IDENT})\s*\)\s*;"
    ));
    let body = part.body().to_vec();
    let hits = finditer(&source_rx, &body, 0, body.len());
    if hits.len() != 1 {
        return Some(vec![]);
    }
    let hit = &hits[0];
    let g = |n: &str| group(&body, hit, source_rx.names[n]);
    let (offset, index, out, base, object, middle, allocator, call) =
        (g("offset"), g("index"), g("out"), g("base"), g("object"), g("middle"), g("allocator"), g("call"));
    if base != &w_base[..] || out != &w_out[..] {
        return Some(vec![]);
    }
    if finditer(&re(&format!(r"\b{}\b", esc(offset))), &body, 0, body.len()).len() != 4 {
        return Some(vec![]);
    }
    let before = slice(&part.clean, 0, part.opening);
    let sig = re(&format!(
        r"\bvoid\s+{}\s*\(void\s*\*\s*{}\s*,\s*s32\s+{IDENT}\s*,\s*s32\s+{}\s*\)\s*$",
        esc(name),
        esc(object),
        esc(index)
    ));
    if sig.search(before, 0).is_none() {
        return Some(vec![]);
    }
    for symbol in [base, out] {
        if re(&format!(r"\bextern\s+M2C_UNK\s+{}\s*;", esc(symbol))).search(before, 0).is_none() {
            return Some(vec![]);
        }
    }
    if re(&format!(r"(?<![\w]){}\s*(?:=|\+\+|--|[+*/-]=)", esc(index))).search(middle, 0).is_some() {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let (hs, he) = span(hit, 0);
    let original = slice(source, start + hs, start + he);
    let has = |p: &str| original.windows(p.len()).any(|w| w.iter().copied().eq(p.chars()));
    if has("/*") || has("//") || has("#") {
        return Some(vec![]);
    }
    let offset_expr = format!("({} * 0x184)", index.iter().collect::<String>());
    let s = |t: &[char]| t.iter().collect::<String>();
    let replacement = format!(
        "{}*(s32 *) ((char *) &{} + {}) = {};\n    {}({} + (char *) &{}, {});",
        s(middle), s(out), offset_expr, s(allocator), s(call), offset_expr, s(base), s(object)
    );
    let fixed = edit(source, &[(start + hs, start + he, cs(&replacement))]);
    Some(vec![(cs(FAMILY), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_record_byte_offset.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
