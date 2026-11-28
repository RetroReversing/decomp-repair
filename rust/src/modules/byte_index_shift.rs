//! byte_index_shift.py: offer a safe shift for an unsigned-byte index multiplied by a power of two.
//! `variants` answers `None` (keep the Python) only when Python's `int(text, 0)` would raise (a decimal literal with a
//! leading zero) or the literal does not fit an `i128`.
use super::csource::find;
use super::integer_repair_support::{edit, py_int, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "byte_index_shift";

/// `int(text, 0)` for the literals `_PRODUCT` admits (`None`: Python raises or the value is huge).
fn int0(t: &[char]) -> Option<i128> {
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(t, 10)
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let (part, sp) = (view(source, name), find(source, name));
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let macro_re = re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)[ \t]*$");
    let (Some(part), Some(_)) = (part, sp) else { return Some(vec![]) };
    if macro_re.search(&macros, 0).is_none()
        || re(r"\btypedef\s+unsigned\s+char\s+u8\s*;").find_all(&macros).len() != 1
        || re_m(r"^\s*#\s*(?:define|undef)\s+u8\b").search(&macros, 0).is_some()
    {
        return Some(vec![]);
    }
    let field = format!(r"M2C_FIELD\(\s*{IDENT}\s*,\s*u8\s*\*\s*,\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\)");
    let product = re(&format!(r"\(\s*({field})\s*\*\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)"));
    let mut changes: Vec<Edit> = vec![];
    for hit in finditer(&product, &part.clean, part.opening + 1, part.end) {
        let (s, e) = span(&hit, 0);
        let number = int0(group(&part.clean, &hit, 2))?;
        if number < 2 || number > 128 || number & (number - 1) != 0 {
            continue;
        }
        let shift = 127 - number.leading_zeros() as usize;
        let rx = re(&format!(r"\bsll\s+\$\w+\s*,\s*\$\w+\s*,\s*(?:{shift}|0x{shift:x})\b"));
        if rx.search(asm, 0).is_none() {
            continue;
        }
        let (fs, fe) = span(&hit, 1);
        let f = &source[fs..fe];
        let mut r = cs("(");
        r.extend_from_slice(f);
        r.extend(cs(&format!(" << {shift})")));
        changes.push((s, e, r));
        if changes.len() == 8 {
            break;
        }
    }
    let mut out: Vec<(Text, Text)> = changes.iter().map(|c| (cs(FAMILY), edit(source, std::slice::from_ref(c)))).collect();
    if changes.len() > 1 {
        out.push((cs(FAMILY), edit(source, &changes)));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_index_shift.variants" => {
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            let header = a.get(3).map_or(vec![], |h| text(h));
            Some(match variants(&text(a[0]), &text(a[1]), &asm, &header) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => Some("ni".into()),
    }
}
