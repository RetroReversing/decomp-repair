//! measured_byte_fallback_return.py: byte-sized range normalisation with a direct fallback return, from the
//! target/candidate assembly rows. `variants` returns `None` where Python raises: an integer literal `int(x, 0)`
//! rejects (a decimal with a leading zero, such as `010`) or beyond an `i128`, reached in the same order as Python.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, slice};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
const NUM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `int(text, 0)` for a `NUM` literal (suffixes already dropped). `None`: Python raises or the value is huge.
fn int0(text: &[char]) -> Option<i128> {
    if text.len() >= 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X') {
        return py_int(&text[2..], 16);
    }
    if text.len() > 1 && text[0] == '0' && text.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(text, 10)
}

fn collapse(t: &[char]) -> Text {
    let mut out = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn joined(lines: impl Iterator<Item = Text>) -> Text {
    let mut out = vec![];
    for (i, l) in lines.enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend(l);
    }
    out
}

/// `variants(source, name, header, rows)`; each row is `(label, target_line, candidate_line)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(Text, Text)>> {
    let target = joined(rows.iter().filter(|r| !r.1.is_empty()).map(|r| collapse(&r.1)));
    let candidate = joined(rows.iter().filter(|r| !r.2.is_empty()).map(|r| collapse(&r.2)));
    let target_rx = re(&format!(
        r"addiu \$v0, \$a0, -(?P<base>{NUM})\nandi \$v0, \$v0, 0xff\nsltiu \$v0, \$v0, (?P<limit>{NUM})\nbeqz \$v0, [^\n]+\nmove \$v1, \$a0\naddiu \$v0, \$a0, (?P<delta>{NUM})\n[^\n]+\nandi \$v0, \$v0, 0xff\nandi \$a0, \$v1, 0xff\naddiu \$v1, \$zero, (?P<key>{NUM})\nbeq \$a0, \$v1, [^\n]+\naddiu \$v0, \$zero, (?P<replacement>{NUM})\nmove \$v0, \$a0"
    ));
    let cand_rx = re(&format!(
        r"addiu \$v0, \$a0, -(?P<base>{NUM})\nandi \$v0, \$v0, 0xff\nsltiu \$v0, \$v0, (?P<limit>{NUM})\nbeqz \$v0, [^\n]+\naddiu \$v0, \$a0, (?P<delta>{NUM})\n"
    ));
    let (Some(t), Some(c)) = (target_rx.search(&target, 0), cand_rx.search(&candidate, 0)) else { return Some(vec![]) };
    for k in ["base", "limit", "delta"] {
        let a = int0(group(&target, &t, target_rx.names[k]))?;
        let b = int0(group(&candidate, &c, cand_rx.names[k]))?;
        if a != b {
            return Some(vec![]);
        }
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return Some(vec![]) };
    part.end = end;
    let before = slice(&part.clean, 0, part.opening);
    let sig = re(&format!(r"\bs32\s+{}\s*\(\s*s32\s+(?P<arg>{IDENT})\s*\)\s*$", esc(name)));
    let Some(signature) = sig.search(before, 0) else { return Some(vec![]) };
    let arg = group(before, &signature, sig.names["arg"]).to_vec();
    let a = esc(&arg);
    const LITERAL: &str = r"(?:(?:0x[0-9a-fA-F]+|[0-9]+)[uUlL]*)";
    let body_rx = re(&format!(
        r"(?:\s*s32\s+(?P<tmp>{IDENT})\s*;\s*s32\s+(?P<result>{IDENT})\s*;\s*if\s*\(\s*\(u32\)\s*\(\s*\(\s*{a}\s*-\s*(?P<base>{LITERAL})\s*\)\s*&\s*0[xX]FF\s*\)\s*<\s*(?P<limit>{LITERAL})\s*\)\s*{{\s*return\s*\(\s*{a}\s*\+\s*(?P<delta>{LITERAL})\s*\)\s*&\s*0[xX]FF\s*;\s*}}\s*(?P=tmp)\s*=\s*{a}\s*&\s*0[xX]FF\s*;\s*(?P=result)\s*=\s*(?P<replacement>{LITERAL})\s*;\s*if\s*\(\s*(?P=tmp)\s*!=\s*(?P<key>{LITERAL})\s*\)\s*{{\s*(?P=result)\s*=\s*(?P=tmp)\s*;\s*}}\s*return\s+(?P=result)\s*;\s*)\Z"
    ));
    let body = part.body().to_vec();
    let Some(m) = body_rx.match_at(&body, 0) else { return Some(vec![]) };
    let g = |n: &str| group(&body, &m, body_rx.names[n]).to_vec();
    let (tmp, result) = (g("tmp"), g("result"));
    let distinct = arg != tmp && arg != result && tmp != result;
    if !distinct {
        return Some(vec![]);
    }
    for k in ["base", "limit", "delta", "key", "replacement"] {
        let mut lit = g(k);
        while matches!(lit.last(), Some('u' | 'U' | 'l' | 'L')) {
            lit.pop();
        }
        let x = int0(&lit)?;
        let y = int0(group(&target, &t, target_rx.names[k]))?;
        if x != y {
            return Some(vec![]);
        }
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    for x in [&arg, &tmp, &result] {
        if re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(x))).search(&both, 0).is_some() {
            return Some(vec![]);
        }
    }
    let original = slice(source, part.opening + 1, part.end - 1);
    let has = |p: &str| original.windows(p.len()).any(|w| w.iter().copied().eq(p.chars()));
    if has("/*") || has("//") || has("#") {
        return Some(vec![]);
    }
    let s = |t: &[char]| t.iter().collect::<String>();
    let (arg_s, tmp_s) = (s(&arg), s(&tmp));
    let replacement = format!(
        "\n    u8 {tmp_s};\n\n    if ((u8) ({arg_s} - {}) < {}) {{\n        return (u8) ({arg_s} + {});\n    }}\n    {tmp_s} = {arg_s};\n    if ({tmp_s} == {}) {{\n        return {};\n    }}\n    return {tmp_s};\n",
        s(&g("base")), s(&g("limit")), s(&g("delta")), s(&g("key")), s(&g("replacement"))
    );
    Some(vec![(cs("measured_byte_fallback_return"), edit(source, &[(part.opening + 1, part.end - 1, cs(&replacement))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_byte_fallback_return.variants" => {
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
