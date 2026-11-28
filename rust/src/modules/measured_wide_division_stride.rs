//! measured_wide_division_stride.py: a byte-stride indexed 64-bit division in measured KMC output.
//!
//! `None` (keep the Python): a matched number is one Python's `int(text, 0)` rejects or one that does not fit an `i128`.
use super::adjacent_halfword_fields::int_base0 as int0;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, group, re, span};
use super::wave6m_util::*;
use super::escape;

const NUM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

fn rn(p: &str) -> crate::pyre::Regex {
    re(&p.replace("@N", NUM).replace("@I", IDENT))
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &Rows) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let (target, candidate) = squeezed_columns(rows);
    let load = rn(r"lw \$v0, \(\$v1\)\nsll \$v0, \$v0, ([0-9]+)\naddu \$v1, \$v1, \$v0\nlw \$a0, (@N)\(\$v1\)\nlw \$a1, (@N)\(\$v1\)");
    let divre = rn(r"jal __udivdi3\naddiu \$a3, \$zero, (@N)");
    let (t, c, div) = (load.search(&target, 0), load.search(&candidate, 0), divre.search(&target, 0));
    let (Some(t), Some(c), Some(div)) = (t, c, div) else { return none };
    if group(&target, &t, 1) != ['3'] || group(&candidate, &c, 1) != ['5'] {
        return none;
    }
    let (th, tl) = (group(&target, &t, 2), group(&target, &t, 3));
    if (th, tl) != (group(&candidate, &c, 2), group(&candidate, &c, 3)) {
        return none;
    }
    let thv = int0(th)?;
    if thv % 8 != 0 {
        return none;
    }
    if int0(tl)? != thv + 4 {
        return none;
    }
    let mut hs = header.to_vec();
    hs.push('\n');
    hs.extend_from_slice(source);
    if re(r"\b__repair_u64_word_aligned\b").search(&hs, 0).is_some() {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let udiv = re(r"\b__udivdi3\b");
    if udiv.search(header, 0).is_some() || udiv.find_all(&part.clean).len() != 2 {
        return none;
    }
    let decl = rn(r"\bu64\s+__udivdi3\s*\(\s*s32\s*,\s*s32\s*,\s*M2C_UNK\s*,\s*M2C_UNK\s*\)\s*;");
    let Some(decl) = decl.search(&part.clean[..part.opening], 0) else { return none };
    let pattern = rn(
        r"(@I)\s*=\s*(M2C_FIELD\(\s*&\s*@I\s*,\s*s32\s*\*\*\s*,\s*@N\s*\))\s*\+\s*\(\s*\*\s*\2\s*\*\s*8\s*\)\s*;\s*return\s*\(u32\)\s*__udivdi3\(\s*M2C_FIELD\(\s*\1\s*,\s*s32\s*\*\s*,\s*(@N)\s*\)\s*,\s*M2C_FIELD\(\s*\1\s*,\s*s32\s*\*\s*,\s*(@N)\s*\)\s*,\s*0\s*,\s*(@N)\s*\)",
    );
    let body = part.body();
    let hits = pattern.find_all(body);
    if hits.len() != 1 {
        return none;
    }
    let m = &hits[0];
    let (ptr, base, high, low, divisor) = (group(body, m, 1), group(body, m, 2), group(body, m, 3), group(body, m, 4), group(body, m, 5));
    let _ = low;
    if int0(high)? != int0(th)? || int0(low)? != int0(tl)? || int0(divisor)? != int0(group(&target, &div, 1))? {
        return none;
    }
    let pn = esc(ptr);
    if re(&format!(r"\bvoid\s*\*\s*{pn}\s*;")).search(body, 0).is_none() {
        return none;
    }
    if re(&format!(r"\b{pn}\b")).find_all(body).len() != 4 {
        return none;
    }
    let (m0, m1) = span(m, 0);
    let start = part.opening + 1;
    let original = &source[start + m0..start + m1];
    if contains(original, "/*") || contains(original, "//") {
        return none;
    }
    let mut rep = vec![];
    for piece in [
        ptr, &chars(" = (char *) ")[..], base, &chars(" + (*")[..], base, &chars(" * 8);\n    return (u32) __udivdi3(M2C_FIELD(")[..], ptr,
        &chars(", __repair_u64_word_aligned *, ")[..], high, &chars("), ")[..], divisor, &chars(")")[..],
    ] {
        rep.extend_from_slice(piece);
    }
    let (d0, d1) = span(&decl, 0);
    let out = edit(
        source,
        &[
            (d0, d1, chars("typedef u64 __attribute__((aligned(4))) __repair_u64_word_aligned;\nu64 __udivdi3(u64, u64);")),
            (start + m0, start + m1, rep),
        ],
    );
    Some(vec![("measured_wide_division_stride".to_string(), out)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "measured_wide_division_stride.variants" => {
            Some(encode_variants(variants(&text(a[0]), &text(a[1]), &text(a[2]), &decode_rows(a[3]))))
        }
        _ => None,
    }
}
