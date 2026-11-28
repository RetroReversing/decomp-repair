//! measured_matrix_products.py: stage repeated fixed-point products when the measured MIPS registers call for it.
//!
//! `None` (keep the Python): `normalized_integer_lines` hands over (a hexadecimal digit that is not ASCII).
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, span};
use super::escape;

type Text = Vec<char>;
const FAMILY: &str = "measured_matrix_products";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header, rows)`; `rows` are `(marker, target, candidate)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some()
        || re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s16|s32|u32)\s*;").search(header, 0).is_some()
    {
        return none;
    }
    let mut context = source.to_vec();
    context.extend_from_slice(header);
    if re(r"__repair_product").search(&context, 0).is_some() {
        return none;
    }
    context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let definitions = finditer(&re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b[^\n]*"), &context, 0, context.len());
    if definitions.len() != 1 {
        return none;
    }
    let (d0, d1) = span(&definitions[0], 0);
    let full = re(
        r"\A\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)\s*\Z",
    );
    if full.search(&context[d0..d1], 0).is_none() {
        return none;
    }
    let mut lines: Vec<Vec<Text>> = vec![];
    for r in rows {
        lines.push(normalized_integer_lines(&[r.1.clone(), r.2.clone()])?);
    }
    let lh = re(r"\Alh (\$\w+), (.+)\Z");
    let lw = re(r"\Alw (\$\w+), (.+)\Z");
    let mut observed = 0;
    for i in 0..lines.len().saturating_sub(2) {
        let (a, b) = (&lines[i][0], &lines[i][1]);
        let (c, d) = (&lines[i + 1][0], &lines[i + 1][1]);
        let (e, f) = (&lines[i + 2][0], &lines[i + 2][1]);
        let (Some(first), Some(second), Some(of), Some(os)) = (lh.search(a, 0), lw.search(c, 0), lh.search(b, 0), lw.search(d, 0)) else {
            continue;
        };
        let (f1, f2, s1, s2) = (group(a, &first, 1), group(a, &first, 2), group(c, &second, 1), group(c, &second, 2));
        let (of1, of2, os1, os2) = (group(b, &of, 1), group(b, &of, 2), group(d, &os, 1), group(d, &os, 2));
        let mult = |x: &[char], y: &[char]| {
            let mut t = chars("mult ");
            t.extend_from_slice(x);
            t.extend(chars(", "));
            t.extend_from_slice(y);
            t
        };
        if f2 == of2 && s2 == os2 && f1 == os1 && s1 == of1 && *e == mult(f1, s1) && *f == mult(of1, os1) {
            observed += 1;
        }
    }
    let mut swapped_loads = 0;
    for l in &lines {
        if let (Some(left), Some(right)) = (lh.search(&l[0], 0), lh.search(&l[1], 0)) {
            if group(&l[0], &left, 2) == group(&l[1], &right, 2) && group(&l[0], &left, 1) != group(&l[1], &right, 1) {
                swapped_loads += 1;
            }
        }
    }
    if observed == 0 || swapped_loads < 2 {
        return none;
    }
    let field = format!(r"M2C_FIELD\(\s*({IDENT})\s*,\s*s16\s*\*\s*,\s*({NUMBER})\s*\)");
    let pattern = re(&format!(
        r"({field})\s*=\s*\(\s*s16\s*\)\s*\(\s*\(\s*u32\s*\)\s*\(\s*(M2C_FIELD\(\s*\2\s*,\s*s16\s*\*\s*,\s*\3\s*\))\s*\*\s*(M2C_FIELD\(\s*({IDENT})\s*,\s*s32\s*\*\s*,\s*{NUMBER}\s*\))\s*\)\s*>>\s*({NUMBER})\s*\)\s*;"
    ));
    let hits = finditer(&pattern, &part.clean, part.opening + 1, part.end);
    if !(2..=8).contains(&hits.len()) {
        return none;
    }
    let mut changes = vec![(part.opening + 1, part.opening + 1, chars("\n    s32 __repair_product;"))];
    let (comment, defined) = (re(r"/[*/]|#"), |n: &[char]| re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(n))).search(&context, 0).is_some());
    for hit in &hits {
        let clean = &part.clean;
        let prefix = rstrip(&clean[part.opening + 1..hit[0].unwrap()]);
        let (h0, h1) = span(hit, 0);
        let names = [group(clean, hit, 2), group(clean, hit, 6)];
        if (!prefix.is_empty() && !";{}".contains(*prefix.last().unwrap()))
            || comment.search(&source[h0..h1], 0).is_some()
            || names.iter().any(|n| finditer(&re(&format!(r"\b(?:void|s16|s32)\s*\*\s*{}\b", esc(n))), clean, 0, clean.len()).len() != 1)
            || names.iter().any(|n| defined(n))
        {
            return none;
        }
        let at = |k: usize| {
            let (a, b) = span(hit, k);
            &source[a..b]
        };
        let (dest, load, factor, shift) = (at(1), at(4), at(5), at(7));
        let mut rep: Text = chars("__repair_product = ");
        for piece in [load, &chars("; __repair_product = __repair_product * ")[..], factor, &chars("; ")[..], dest, &chars(" = (s16) ((u32) __repair_product >> ")[..], shift, &chars(");")[..]] {
            rep.extend_from_slice(piece);
        }
        changes.push((h0, h1, rep));
    }
    Some(vec![(FAMILY.to_string(), edit(source, &changes))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_matrix_products.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
