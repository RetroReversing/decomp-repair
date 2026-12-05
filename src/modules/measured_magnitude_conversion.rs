//! measured_magnitude_conversion.py: initialize a measured magnitude and stage its floating conversion.
//!
//! `None` (keep the Python): a matched hex or decimal offset is one Python's `int(text, 0)` rejects or does not fit an `i128`.
use super::adjacent_halfword_fields::int_base0;
use super::escape;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, group, py_int, re, re_m, span};
use super::wave6m_util::*;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &Rows) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let (target, candidate) = squeezed_columns(rows);
    let num = r"(0x[0-9a-fA-F]+|[0-9]+)";
    let t_re = re(&format!(
        r"c\.lt\.s \$f2, \$f0\nmov\.s \$f4, \$f2\nnop\nbc1f [^\n]+\nswc1 \$f2, {num}\(\$a0\)\nneg\.s \$f4, \$f2\nlui \$at, %hi\(({IDENT})\)\nldc1 \$f0, %lo\(\2\)\(\$at\)\ncvt\.d\.s \$f2, \$f4\nsub\.d \$f2, \$f2, \$f0\nlwc1 \$f0, {num}\(\$a0\)\ncvt\.s\.d \$f2, \$f2"
    ));
    let c_re = re(r"c\.lt\.s \$f2, \$f0\nnop\nnop\nbc1f [^\n]+\nswc1 \$f2, [^\n]+\nneg\.s \$f6, \$f2");
    let Some(t) = t_re.search(&target, 0) else { return none };
    if c_re.search(&candidate, 0).is_none() {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let hex = r"([0-9a-fA-F]+)";
    let pattern = re(&format!(
        r"({IDENT})\s*=\s*({IDENT})\s*;\s*\(\(\s*(__repair_record_{IDENT})\s*\*\s*\)\s*({IDENT})\s*\)\s*->\s*field_{hex}\s*=\s*\2\s*;\s*if\s*\(\s*\2\s*<\s*0\.0[fF]\s*\)\s*\{{\s*({IDENT})\s*=\s*-\s*\2\s*;\s*\}}\s*return\s+(\(\(\s*\3\s*\*\s*\)\s*\4\s*\)\s*->\s*field_{hex})\s*\*\s*\(f32\)\s*\(\s*\(f64\)\s*\6\s*-\s*({IDENT})\s*\)\s*;"
    ));
    let body = part.body();
    let hits = pattern.find_all(body);
    if hits.len() != 1 {
        return none;
    }
    let m = &hits[0];
    let g = |k: usize| group(body, m, k);
    let (old, phase, ty, obj, phaseoff, mag, depthexpr, depthoff, cnst) = (g(1), g(2), g(3), g(4), g(5), g(6), g(7), g(8), g(9));
    let (t_phase, t_const, t_depth) = (group(&target, &t, 1), group(&target, &t, 2), group(&target, &t, 3));
    if py_int(phaseoff, 16)? != int_base0(t_phase)? || py_int(depthoff, 16)? != int_base0(t_depth)? || cnst != t_const {
        return none;
    }
    if old == phase || old == mag || phase == mag {
        return none;
    }
    for key in [old, phase, mag] {
        if re(&format!(r"\bf32\s+{}\s*;", esc(key))).search(body, 0).is_none() {
            return none;
        }
    }
    if re(&format!(r"\b{}\b", esc(old))).find_all(body).len() != 2 {
        return none;
    }
    if re(&format!(r"\b{}\b", esc(mag))).find_all(body).len() != 3 {
        return none;
    }
    let mut ext = part.clean[..part.opening].to_vec();
    ext.push('\n');
    ext.extend_from_slice(header);
    if re(&format!(r"\bextern\s+f64\s+{}\s*;", esc(cnst))).search(&ext, 0).is_none() {
        return none;
    }
    let mut sh = source.to_vec();
    sh.push('\n');
    sh.extend_from_slice(header);
    for k in [old, phase, mag, obj, cnst] {
        if re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(k))).search(&sh, 0).is_some() {
            return none;
        }
    }
    let (m0, m1) = span(m, 0);
    let start = part.opening + 1;
    let original = &source[start + m0..start + m1];
    if contains(original, "/*") || contains(original, "//") || contains(original, "#") {
        return none;
    }
    let rep = cat(&[
        mag, &chars(" = "), phase, &chars(";\n    (("), ty, &chars("*)"), obj, &chars(")->field_"), phaseoff, &chars(" = "), phase,
        &chars(";\n    if ("), phase, &chars(" < 0.0f) {\n        "), mag, &chars(" = -"), phase, &chars(";\n    }\n    "), phase,
        &chars(" = (f32) ((f64) "), mag, &chars(" - "), cnst, &chars(");\n    return "), depthexpr, &chars(" * "), phase, &chars(";"),
    ]);
    Some(vec![("measured_magnitude_conversion".to_string(), edit(source, &[(start + m0, start + m1, rep)]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "measured_magnitude_conversion.variants" => Some(encode_variants(variants(&text(a[0]), &text(a[1]), &text(a[2]), &decode_rows(a[3])))),
        _ => None,
    }
}
