//! masked_loop_copy.py: widen a masked byte (`u8` -> `u32`) and stage a separate loop-comparison copy of it, offered
//! only for `-mgp32` builds whose assembly masks, scales and later copies the byte.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, re_m, span, IDENT};
use super::{cs, escape, rx};
use crate::pyre::{DOTALL, IGNORECASE, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "masked_loop_copy";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `str.splitlines()` (line breaks dropped).
fn splitlines(t: &[char]) -> Vec<Text> {
    let is_break = |c: char| matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}');
    let (mut out, mut cur, mut i) = (vec![], vec![], 0);
    while i < t.len() {
        let c = t[i];
        if is_break(c) {
            if c == '\r' && t.get(i + 1) == Some(&'\n') {
                i += 1;
            }
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
        i += 1;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `re.sub(r'\s+', ' ', t.strip())`.
fn squeeze(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `_witness(asm)`: the assembly masks a register with 0xff, scales it by 16 within five lines and copies it later.
fn witness(asm: &[char]) -> bool {
    let comment = rx(&[&cs(r"/\*.*?\*/")], 0);
    let lines: Vec<Text> = splitlines(asm)
        .iter()
        .map(|row| {
            let mut out: Text = vec![];
            let mut at = 0;
            for m in comment.find_all(row) {
                out.extend_from_slice(&row[at..m[0].unwrap()]);
                at = m[1].unwrap();
            }
            out.extend_from_slice(&row[at..]);
            squeeze(&out)
        })
        .collect();
    let mask_re = rx(&[&cs(r"\bandi\s+(\$\w+),\s*\$\w+,\s*(?:0xff|255)\b")], IGNORECASE);
    for i in 0..lines.len() {
        let Some(mask) = mask_re.search(&lines[i], 0) else { continue };
        let reg: String = escape(group(&lines[i], &mask, 1)).iter().collect();
        let tail = &lines[i + 1..(i + 65).min(lines.len())];
        let scale_re = rx(&[&cs(&format!(r"\bsll\s+\$\w+,\s*{reg},\s*(?:4|0x4)\b"))], IGNORECASE);
        let copy_re = rx(&[&cs(&format!(r"\b(?:move|addu)\s+\$\w+,\s*{reg}\b"))], IGNORECASE);
        let scale = tail.iter().take(5).any(|x| scale_re.search(x, 0).is_some());
        let copy = tail.iter().any(|x| copy_re.search(x, 0).is_some());
        if scale && copy {
            return true;
        }
    }
    false
}

/// `variants(source, name, asm, flags=())`: one child per masked `u8` local that fits the shape.
pub fn variants(source: &[char], name: &[char], asm: &[char], flags: &[Text]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !flags.iter().any(|f| *f == chars("-mgp32")) || !witness(asm) {
        return vec![];
    }
    let body = &part.clean[part.opening..part.end.min(part.clean.len())];
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let decl = re_m(&format!(r"^[ \t]*u8\s+({IDENT})\s*;"));
    let mut result = vec![];
    for d in decl.find_all(body) {
        let (d0, d1) = span(&d, 0);
        let phase: String = group(body, &d, 1).iter().collect();
        let pattern = rx(
            &[&cs(&format!(
                r"\b{phase}\s*=\s*\(?\s*{IDENT}\s*&\s*(?:0[xX][fF][fF]|255)\s*\)?\s*;(.*?)(^[ \t]*)({IDENT})\s*=\s*M2C_FIELD\([^;]*\);\s*while\s*\(\s*\3\s*!=\s*NULL\s*\)\s*\{{\s*if\s*\(\s*M2C_FIELD\([^;]*?\)\s*==\s*({phase})\s*\)"
            ))],
            MULTILINE | DOTALL,
        );
        let Some(m) = pattern.search(body, d1) else { continue };
        if re(&format!(r"\b{phase}\b")).find_all(body).len() != 4 {
            continue;
        }
        let middle = group(body, &m, 1);
        if re(&format!(r"\b{phase}\s*\*\s*(?:0x10|16)\b")).search(middle, 0).is_none() {
            continue;
        }
        if re(&format!(r"\b{phase}\s*(?:[+*/%&|^-]?=|\+\+|--)")).search(middle, 0).is_some() {
            continue;
        }
        let mut holder = String::from("__repair_masked_loop_copy");
        while re(&format!(r"\b{holder}\b")).search(source, 0).is_some() {
            holder.push('_');
        }
        let base = part.opening;
        let dtext: String = body[d0..d1].iter().collect::<String>().replacen("u8", "u32", 1);
        let decl_text = format!("{dtext}\n    s32 {holder};");
        let indent: String = group(body, &m, 2).iter().collect();
        let (i0, _) = span(&m, 2);
        let (c0, c1) = span(&m, 4);
        result.push((
            FAMILY.to_string(),
            edit(source, &[(base + d0, base + d1, chars(&decl_text)), (base + i0, base + i0, chars(&format!("{indent}{holder} = {phase};\n"))), (base + c0, base + c1, chars(&holder))]),
        ));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_loop_copy.variants" => {
            let flags: Vec<Text> = items(a[3]).iter().map(|x| text(x)).collect();
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm, &flags), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
