//! record_first_field_width.py: a record whose first field the target reads narrower than the draft declares it.
//! Complete for every argument (`asm` `none` reads as empty).
use super::csource::blank;
use super::pattern_repairs::{find_text, finditer, group, re, re_m, span};
use std::collections::BTreeSet;

type Text = Vec<char>;
const IDENT: &str = r"[A-Za-z_]\w*";
const FAMILY: &str = "record_first_field_width";

fn op_kind(op: &str) -> &'static str {
    match op {
        "lb" => "s8",
        "lbu" | "sb" => "u8",
        "lh" => "s16",
        "lhu" | "sh" => "u16",
        "lw" | "sw" => "s32",
        "lwc1" | "swc1" => "f32",
        _ => "f64",
    }
}
fn width(t: &str) -> Option<usize> {
    Some(match t {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" | "float" => 4,
        "f64" | "double" => 8,
        _ => return None,
    })
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    if asm.is_empty() || find_text(source, name, 0).is_none() {
        return vec![];
    }
    let clean = blank(source);
    let symbol = re(&format!(r"\b(lbu|lb|lhu|lh|lwc1|lw|sb|sh|swc1|sw|ldc1|sdc1)\s+\$\w+\s*,\s*%lo\(\s*({IDENT})\s*\)"));
    // symbol -> (kinds of loads, kinds of stores)
    let mut kinds: Vec<(String, BTreeSet<&str>, BTreeSet<&str>)> = vec![];
    for m in finditer(&symbol, asm, 0, asm.len()) {
        let (op, sym) = (st(group(asm, &m, 1)), st(group(asm, &m, 2)));
        let at = match kinds.iter().position(|k| k.0 == sym) {
            Some(i) => i,
            None => {
                kinds.push((sym, BTreeSet::new(), BTreeSet::new()));
                kinds.len() - 1
            }
        };
        let store = matches!(op.as_str(), "sb" | "sh" | "sw" | "swc1" | "sdc1");
        if store { kinds[at].2.insert(op_kind(&op)); } else { kinds[at].1.insert(op_kind(&op)); }
    }
    let record = re(&format!(
        r"typedef\s+struct\s*\{{\s*({IDENT})\s+({IDENT})\s*;\s*(u8|s8|char|unsigned\s+char)\s+({IDENT})\s*\[\s*(0[xX][0-9a-fA-F]+|\d+)\s*\]\s*;\s*\}}\s*({IDENT})\s*;"
    ));
    let global = re_m(&format!(r"^[ \t]*extern\s+({IDENT})\s+({IDENT})\s*(?:\[[^\]]*\])?\s*;"));
    let globals = finditer(&global, &clean, 0, clean.len());
    let mut out = vec![];
    for r in finditer(&record, &clean, 0, clean.len()) {
        let was = st(group(&clean, &r, 1));
        let Some(was_w) = width(&was) else { continue };
        let rname = group(&clean, &r, 6);
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for g in &globals {
            if group(&clean, g, 1) != rname {
                continue;
            }
            let user = st(group(&clean, g, 2));
            if let Some(k) = kinds.iter().find(|k| k.0 == user) {
                let pick = if !k.1.is_empty() { &k.1 } else { &k.2 };
                seen.extend(pick.iter().copied());
            }
        }
        if seen.len() != 1 {
            continue;
        }
        let kind = *seen.iter().next().unwrap();
        let kw = width(kind).unwrap();
        if kw >= was_w {
            continue;
        }
        // the typed records write their padding in hexadecimal
        let size = st(group(&clean, &r, 5));
        let hex = size.strip_prefix("0x").or(size.strip_prefix("0X"));
        let count: usize = match hex.map_or_else(|| size.parse(), |h| usize::from_str_radix(h, 16)) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let pad = count + was_w - kw;
        let (s, e) = (span(&r, 0).0, span(&r, 0).1);
        let (ts, te) = span(&r, 1);
        let (cs_, ce) = span(&r, 5);
        let mut t: Text = clean[s..ts].to_vec();
        t.extend(kind.chars());
        t.extend_from_slice(&clean[te..cs_]);
        t.extend(if hex.is_some() { format!("0x{pad:X}") } else { pad.to_string() }.chars());
        t.extend_from_slice(&clean[ce..e]);
        let mut n: Text = source[..s].to_vec();
        n.extend(t);
        n.extend_from_slice(&source[e..]);
        out.push((FAMILY.to_string(), n));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_first_field_width.variants" => {
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hexadecimal_padding_counts_like_a_decimal_one() {
        let text = |t: &str| t.chars().collect::<Vec<char>>();
        let made = |size: &str, load: &str| {
            let src = format!("typedef struct {{\n    s32 unk0;\n    u8 pad4[{size}];\n}} Rec_pads;\nextern Rec_pads pads[];\nint f(int i) {{ return pads[i].unk0 & 0x800; }}\n");
            variants(&text(&src), &text("f"), &text(&format!("lui $v0, %hi(pads)\n{load} $v0, %lo(pads)($v0)\n")))
        };
        let shown = |size: &str| made(size, "lhu")[0].1.iter().collect::<String>();
        assert!(shown("0x2C").contains("u16 unk0;\n    u8 pad4[0x2E];"));
        assert!(shown("44").contains("u16 unk0;\n    u8 pad4[46];"));
        // a word stays a word
        assert!(made("0x2C", "lw").is_empty());
    }
}
