//! measured_ido_callback_offset.py: IDO's argument-first evaluation of a byte-offset callback.
//!
//! `None` (keep the Python): `normalized_integer_lines` hands over, or a matched number is one Python's `int(text, 0)` rejects
//! (a decimal with a leading zero) or one that does not fit an `i128`.
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, contains, group, py_int, re, span};
use super::escape;

type Text = Vec<char>;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn join_lines(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

/// `int(text, 0)` for `0x...` or decimal digits (`None`: Python raises or the value is huge).
fn int0(t: &[char]) -> Option<i128> {
    if !t.iter().all(|c| c.is_ascii()) {
        return None;
    }
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(t, 10)
}

/// `variants(source, name, header, rows)`; `rows` are `(marker, target, candidate)`.
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let target = join_lines(&normalized_integer_lines(&lefts)?);
    let candidate = join_lines(&normalized_integer_lines(&rights)?);
    let t_re = re(
        r"lw \$t9, (\d+)\(\$sp\)\nlw \$s0, (\d+)\(\$t9\)\nlh \$t0, (\d+)\(\$s0\)\naddu \$a0, \$t0, \$t9\nlw \$t9, (\d+)\(\$s0\)\njalr \$t9",
    );
    let c_re = re(
        r"lh \$t0, (\d+)\(\$s0\)\nsll \$t1, \$t0, 2\nlw \$t2, (\d+)\(\$sp\)\naddu \$a0, \$t1, \$t2\nlw \$t9, (\d+)\(\$s0\)\njalr \$t9",
    );
    let (Some(t), Some(c)) = (t_re.search(&target, 0), c_re.search(&candidate, 0)) else { return Some(vec![]) };
    // target: stack 1, ptr 2, delta 3, callback 4; candidate: delta 1, stack 2, callback 3
    let (t_stack, t_ptr, t_delta, t_cb) = (group(&target, &t, 1), group(&target, &t, 2), group(&target, &t, 3), group(&target, &t, 4));
    let (c_delta, c_stack, c_cb) = (group(&candidate, &c, 1), group(&candidate, &c, 2), group(&candidate, &c, 3));
    if t_stack != c_stack || t_delta != c_delta || t_cb != c_cb {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|e| *e != 0) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    part.end = end;
    let body = part.body().to_vec();
    if contains(&body, "/*") || contains(&body, "//") || contains(&body, "#") {
        return Some(vec![]);
    }
    let num = r"(0x[0-9a-fA-F]+|\d+)";
    let pattern = re(&format!(
        r"({IDENT})\s*=\s*M2C_FIELD\(\s*({IDENT})\s*,\s*void\s*\*\*\s*,\s*{num}\s*\)\s*;\s*M2C_FIELD\(\s*\1\s*,\s*M2C_UNK\s*\(\s*\*\*\s*\)\s*\(\s*void\s*\*\s*\)\s*,\s*{num}\s*\)\s*\(\s*M2C_FIELD\(\s*\1\s*,\s*s16\s*\*\s*,\s*{num}\s*\)\s*\+\s*\2\s*\)\s*;"
    ));
    let matches = pattern.find_all(&body);
    if matches.len() != 1 {
        return Some(vec![]);
    }
    let m = &matches[0];
    let (temp, base) = (group(&body, m, 1).to_vec(), group(&body, m, 2).to_vec());
    let (ptr, callback, delta) = (group(&body, m, 3).to_vec(), group(&body, m, 4).to_vec(), group(&body, m, 5).to_vec());
    for (mine, theirs) in [(&ptr, t_ptr), (&delta, t_delta), (&callback, t_cb)] {
        if int0(mine)? != py_int(theirs, 10)? {
            return Some(vec![]);
        }
    }
    let tn: String = escape(&temp).iter().collect();
    if re(&format!(r"\b{tn}\b")).find_all(&body).len() != 4 {
        return Some(vec![]);
    }
    if re(&format!(r"\bregister\s+void\s*\*\s*{tn}\s*;")).search(&body, 0).is_none() {
        return Some(vec![]);
    }
    let bn: String = escape(&base).iter().collect();
    if re(&format!(r"\bs32\s*\*\s*{bn}\b")).search(&part.clean[..part.opening], 0).is_none() {
        return Some(vec![]);
    }
    let mut rep = chars("M2C_FIELD(");
    for piece in [
        &temp[..], &chars(", M2C_UNK (**)(void *), ")[..], &callback, &chars(")(M2C_FIELD(")[..], &temp, &chars(" = M2C_FIELD(")[..], &base,
        &chars(", void **, ")[..], &ptr, &chars("), s16 *, ")[..], &delta, &chars(") + (s8 *) ")[..], &base, &chars(");")[..],
    ] {
        rep.extend_from_slice(piece);
    }
    let (m0, m1) = span(m, 0);
    let start = part.opening + 1;
    Some(vec![("measured_ido_callback_offset".to_string(), edit(source, &[(start + m0, start + m1, rep)]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_ido_callback_offset.variants" => {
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
