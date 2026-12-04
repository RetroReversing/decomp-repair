//! measured_be16_cursor.py: recover a measured big-endian halfword read with an advancing byte cursor.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, re_m, span};
use super::{cs, escape};

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "measured_be16_cursor";

fn contains(t: &[char], sub: &str) -> bool {
    super::pattern_repairs::contains(t, sub)
}

/// `variants(source, name, header, rows)`: `rows` are `(marker, target_line, prior_line)`. Outer `None`: a literal
/// `int()` rejects or Rust cannot read (keep the Python).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let part = view(source, name);
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let Some(part) = part else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some()
        || re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s16|u8|u32)\s*;").search(header, 0).is_some()
        || contains(&context, "__repair_be16_")
    {
        return none;
    }
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return none };
    let inner = &part.clean[(part.opening + 1).min(part.clean.len())..(end - 1).min(part.clean.len())];
    // groups: 1 obj, 2 slot, 3 src, 4 clear
    let body_re = re(&format!(
        r"(?:\s*M2C_FIELD\(\s*({IDENT})\s*,\s*s16\s*\*\s*,\s*({NUMBER})\s*\)\s*=\s*\(\s*s16\s*\)\s*\(\s*M2C_FIELD\(\s*({IDENT})\s*,\s*u8\s*\*\s*,\s*1\s*\)\s*\|\s*\(\s*M2C_FIELD\(\s*\3\s*,\s*u8\s*\*\s*,\s*0\s*\)\s*<<\s*8\s*\)\s*\)\s*;\s*M2C_FIELD\(\s*\1\s*,\s*s16\s*\*\s*,\s*({NUMBER})\s*\)\s*=\s*0\s*;\s*return\s+\3\s*\+\s*1\s*\+\s*1\s*;\s*)\Z"
    ));
    let Some(hit) = body_re.match_at(inner, 0) else { return none };
    let (obj, slot, src, clear) = (group(inner, &hit, 1), group(inner, &hit, 2), group(inner, &hit, 3), group(inner, &hit, 4));
    if obj == src {
        return none;
    }
    let slot_v = integer(slot)?;
    let clear_v = integer(clear)?;
    if (slot_v - clear_v).abs() < 2 {
        return none;
    }
    let Some(sp) = find(source, name) else { return none };
    let n: String = escape(name).iter().collect();
    let o: String = escape(obj).iter().collect();
    let sr: String = escape(src).iter().collect();
    let before = &part.clean[..part.opening];
    let Some(signature) = re(&format!(
        r"\bvoid\s*\*\s*{n}\s*\(\s*void\s*\*\s*{o}\s*,\s*(void)\s*\*\s*{sr}\s*\)\s*$"
    ))
    .search(before, 0) else {
        return none;
    };
    let mut others = blank(header);
    others.extend_from_slice(&part.clean[..sp.0.min(part.clean.len())]);
    others.extend_from_slice(&part.clean[sp.1.min(part.clean.len())..]);
    if re(&format!(r"\b{n}\s*\(")).search(&others, 0).is_some() {
        return none;
    }
    let macros = re_m(r"^\s*#\s*define[^\n]*").find_all(&context);
    for m in &macros {
        let line = group(&context, m, 0);
        for w in [&o, &sr] {
            if re(&format!(r"\b{w}\b")).search(line, 0).is_some() {
                return none;
            }
        }
    }
    let definitions = re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b[^\n]*").find_all(&context);
    if definitions.len() != 1 {
        return none;
    }
    let def = group(&context, &definitions[0], 0);
    let def_re = re(
        r"(?:\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)\s*)\Z",
    );
    let orig = &source[(part.opening + 1).min(source.len())..(end - 1).min(source.len())];
    if def_re.match_at(def, 0).is_none() || re(r"/[*/]|#").search(orig, 0).is_some() {
        return none;
    }
    let target = normalized_integer_lines(&rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect::<Vec<_>>())?;
    let prior = normalized_integer_lines(&rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect::<Vec<_>>())?;
    let expected: Vec<Text> = [
        "lbu $v1, ($a1)".to_string(),
        "addiu $a1, $a1, 1".to_string(),
        "lbu $v0, ($a1)".to_string(),
        format!("sh $zero, {clear_v}($a0)"),
        "sll $v1, $v1, 8".to_string(),
        "or $v0, $v0, $v1".to_string(),
        format!("sh $v0, {slot_v}($a0)"),
        "jr $ra".to_string(),
        "addiu $v0, $a1, 1".to_string(),
    ]
    .iter()
    .map(|x| cs(x))
    .collect();
    let head: Vec<Text> = prior.iter().take(2).cloned().collect();
    if target != expected || head != vec![cs("lbu $v1, 1($a1)"), cs("lbu $v0, ($a1)")] {
        return none;
    }
    let (so, sl, sc, ob) = (
        src.iter().collect::<String>(),
        slot.iter().collect::<String>(),
        clear.iter().collect::<String>(),
        obj.iter().collect::<String>(),
    );
    let body = format!(
        "\n    u32 __repair_be16_hi = *{so}++;\n    u32 __repair_be16_lo = *{so};\n    M2C_FIELD({ob}, s16 *, {sl}) = (s16) (__repair_be16_lo | (__repair_be16_hi << 8));\n    M2C_FIELD({ob}, s16 *, {sc}) = 0;\n    return {so} + 1;\n"
    );
    let (a, b) = span(&signature, 1);
    Some(vec![(FAMILY.to_string(), edit(source, &[(a, b, cs("u8")), (part.opening + 1, end - 1, cs(&body))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_be16_cursor.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
