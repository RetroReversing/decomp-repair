//! measured_command_word_schedule.py: recover a measured command-word packing and end-pointer schedule.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::wave5_l_util::*;
use super::cs;

const NUM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

/// `int(text, 0)` for a NUM match: `None` where Python raises (decimal with a leading zero) or the number is too big.
fn int0(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x") {
        return i128::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') {
        return if s.chars().all(|c| c == '0') { Some(0) } else { None };
    }
    s.parse().ok()
}

/// `' '.join(s.split())` over the non-empty items, joined by newlines.
fn norm(rows: &[(Text, Text, Text)], pick: impl Fn(&(Text, Text, Text)) -> &Text) -> Text {
    let mut lines: Vec<Text> = vec![];
    for r in rows {
        let t = pick(r);
        if t.is_empty() {
            continue;
        }
        let mut line: Text = vec![];
        for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
            if !line.is_empty() {
                line.push(' ');
            }
            line.extend_from_slice(w);
        }
        lines.push(line);
    }
    lines.join(&'\n')
}

fn cat(parts: &[&[char]]) -> Text {
    parts.concat()
}

fn has_def(t: &[char], names: &[&[char]]) -> bool {
    names.iter().any(|x| re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(x))).search(t, 0).is_some())
}

/// `variants(source, name, header, rows)`. `None` where an `int(x, 0)` of Python would raise (or overflow 128 bits).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let target = norm(rows, |r| &r.1);
    let candidate = norm(rows, |r| &r.2);
    let pack_t = re(r"sll \$a1, \$a1, 0x10\nsll \$a2, \$a2, 1\nandi \$a2, \$a2, 0xffff\nor \$a1, \$a1, \$a2");
    let pack_c = re(r"sll \$a2, \$a2, 1\nandi \$a2, \$a2, 0xffff\nsll \$a1, \$a1, 0x10\nor \$a1, \$a1, \$a2");
    let or_t = re(&format!(
        r"lbu \$v0, ({NUM})\(\$s1\)\nlhu \$v1, ({NUM})\(\$s1\)\nlui \$a0, ({NUM})\nsll \$v0, \$v0, 0x10\nor \$v1, \$v1, \$a0\nor \$v0, \$v0, \$v1"
    ));
    let or_c = re(&format!(
        r"lbu \$v0, ({NUM})\(\$s1\)\nlhu \$a0, ({NUM})\(\$s1\)\nlui \$v1, ({NUM})\nsll \$v0, \$v0, 0x10\nor \$v0, \$v0, \$v1\nor \$v0, \$v0, \$a0"
    ));
    let end_t = re(&format!(r"addiu \$s0, \$s0, ({NUM})\nmove \$v0, \$s0"));
    let end_c = re(&format!(r"addiu \$v0, \$s0, ({NUM})"));
    let (t, c, et, ec) = (or_t.search(&target, 0), or_c.search(&candidate, 0), end_t.search(&target, 0), end_c.search(&candidate, 0));
    let (Some(t), Some(c), Some(et), Some(ec)) = (t, c, et, ec) else { return none };
    if pack_t.search(&target, 0).is_none() || pack_c.search(&candidate, 0).is_none() {
        return none;
    }
    for k in 1..=3 {
        if int0(group(&target, &t, k))? != int0(group(&candidate, &c, k))? {
            return none;
        }
    }
    let (et_end, ec_end) = (group(&target, &et, 1), group(&candidate, &ec, 1));
    if et_end != ec_end {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let (clean, body) = (&part.clean, part.body());
    if re(r"\b(?:volatile|asm|__asm__)\b").search(clean, 0).is_some() {
        return none;
    }
    let init = re(&format!(r"({IDENT})\s*=\s*\(\s*({IDENT})\s*\*\s*2\s*\)\s*&\s*0[xX][fF]{{4}}\s*;"));
    let inits = finditer(&init, body, 0, body.len());
    if inits.len() != 1 {
        return none;
    }
    let m = &inits[0];
    let (temp, arg) = (group(body, m, 1), group(body, m, 2));
    let (tn, an) = (esc(temp), esc(arg));
    let m_end = span(m, 0).1;
    if re(&format!(r"\bs32\s+{tn}\s*;")).search(body, 0).is_none() {
        return none;
    }
    if re(&format!(r"\bs32\s+{an}\b")).search(&clean[..part.opening], 0).is_none() {
        return none;
    }
    let refs = finditer(&re(&format!(r"\b{tn}\b")), body, 0, body.len());
    if refs.len() != 4 || refs.iter().filter(|r| r[0].unwrap() > m_end).count() != 2 {
        return none;
    }
    if re(&format!(r"(?&)\s*{an}\b|\b{an}\s*(?:[+*/%&|^\-]?=(?!=)|\+\+|--)")).search(body, 0).is_some() {
        return none;
    }
    let after = &body[m_end..];
    let packed = re(&format!(r"\(\s*{IDENT}\s*<<\s*0[xX]10\s*\)\s*\|\s*{tn}\b")).search(after, 0);
    let call = re(&format!(r"\b{IDENT}\s*\([^;{{}}]*,\s*{IDENT}\s*,\s*{tn}\s*\)")).search(after, 0);
    if packed.is_none() || call.is_none() {
        return none;
    }
    let expr = re(&format!(
        r"M2C_FIELD\(\s*(?P<out>{IDENT})\s*,\s*s32\s*\*\s*,\s*{NUM}\s*\)\s*=\s*\(s32\)\s*\(\s*\(\s*(?P<byte>M2C_FIELD\(\s*(?P<owner>{IDENT})\s*,\s*u8\s*\*\s*,\s*(?P<byteoff>{NUM})\s*\))\s*<<\s*0[xX]10\s*\)\s*\|\s*\(\s*(?P<half>M2C_FIELD\(\s*(?P=owner)\s*,\s*u16\s*\*\s*,\s*(?P<halfoff>{NUM})\s*\))\s*\|\s*(?P<const>{NUM})\s*\)\s*\)\s*;"
    ));
    let exprs = finditer(&expr, body, 0, body.len());
    if exprs.len() != 1 {
        return none;
    }
    let e = &exprs[0];
    let (out, byte, owner, byteoff, half, halfoff, konst) =
        (group(body, e, 1), group(body, e, 2), group(body, e, 3), group(body, e, 4), group(body, e, 5), group(body, e, 6), group(body, e, 7));
    if int0(byteoff)? != int0(group(&target, &t, 1))? || int0(halfoff)? != int0(group(&target, &t, 2))? {
        return none;
    }
    let tc = int0(group(&target, &t, 3))?;
    if tc >= 1i128 << 100 {
        return None;
    }
    if int0(konst)? != tc << 16 {
        return none;
    }
    let on = esc(out);
    let returns = finditer(&re(&format!(r"\breturn\s+{on}\s*\+\s*({NUM})\s*;")), body, 0, body.len());
    if returns.len() != 1 {
        return none;
    }
    let r0 = &returns[0];
    let offset = group(body, r0, 1);
    if int0(offset)? != int0(et_end)? {
        return none;
    }
    if span(e, 0).0 <= m_end || span(r0, 0).0 <= span(e, 0).1 {
        return none;
    }
    if re(&format!(r"\bvoid\s*\*\s*{on}\b")).search(&clean[..part.opening], 0).is_none() {
        return none;
    }
    if re(&format!(r"(?&)\s*{on}\b|\b{on}\s*(?:[+*/%&|^\-]?=(?!=)|\+\+|--)")).search(body, 0).is_some() {
        return none;
    }
    let temp_name = "__repair_command_end";
    let both = cat(&[source, &['\n'], header]);
    if contains(&both, temp_name) && re(&format!(r"\b{temp_name}\b")).search(&both, 0).is_some() {
        return none;
    }
    if has_def(&both, &[temp, arg, out, owner]) {
        return none;
    }
    let start = part.opening + 1;
    let original = &source[start + span(m, 0).0..start + span(r0, 0).1];
    if contains(original, "/*") || contains(original, "//") || contains(original, "#") {
        return none;
    }
    let mut replacement = cs("(((");
    replacement.extend_from_slice(byte);
    replacement.extend(cs(" << 0x10) | "));
    replacement.extend_from_slice(konst);
    replacement.extend(cs(") | "));
    replacement.extend_from_slice(half);
    replacement.push(')');
    let mut store = cs(temp_name);
    store.extend(cs(" = (char *)"));
    store.extend_from_slice(out);
    store.extend(cs(" + "));
    store.extend_from_slice(offset);
    store.extend(cs(";\n    "));
    let mut decl = cs("\n    void *");
    decl.extend(cs(temp_name));
    decl.push(';');
    let mut ret = cs("return ");
    ret.extend(cs(temp_name));
    ret.push(';');
    let mut edits = vec![
        (start, start, decl),
        (start + span(m, 0).0, start + span(m, 0).1, vec![]),
        (start + span(e, 0).0, start + span(e, 0).0, store),
        (start + span(e, 2).0 - 1, start + span(e, 7).1 + 1, replacement),
        (start + span(r0, 0).0, start + span(r0, 0).1, ret),
    ];
    let mut word = cs("((");
    word.extend_from_slice(arg);
    word.extend(cs(" * 2) & 0xFFFF)"));
    for r in &refs {
        if r[0].unwrap() > m_end {
            edits.push((start + r[0].unwrap(), start + r[1].unwrap(), word.clone()));
        }
    }
    Some(vec![("measured_command_word_schedule".to_string(), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_command_word_schedule.variants" => {
            Some(answer(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows(a[3]))))
        }
        _ => None,
    }
}
