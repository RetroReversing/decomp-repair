//! counter_derived_loop_offset.py: `variants` (a bounded byte offset recomputed from its loop counter) and
//! `masked_byte_stride_variants` (a masked byte-table index spelled as two shifts and an addition).
//! `None` (keep the Python): a number in the C text does not fit 128 bits, or `asm` is `None` where the Python reads it.
use super::q_util::*;
use super::{cs, rx};
use crate::pyre::{Regex, IGNORECASE};
use crate::scan::py_isspace;

const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][\da-fA-F]+|[1-9]\d*|0)";
const FAMILY: &str = "counter_derived_loop_offset";
const MASKED: &str = "masked_byte_stride";

fn pat(t: &str) -> Text {
    cs(&t.replace("@ID", ID).replace("@NUM", NUM))
}

fn int0(s: &[char]) -> Option<i128> {
    let st: String = s.iter().collect();
    if let Some(h) = st.strip_prefix("0x").or_else(|| st.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).ok()
    } else {
        st.parse::<i128>().ok()
    }
}

fn bit_length(v: i128) -> u32 {
    128 - v.leading_zeros()
}

fn rstrip_ends_with(t: &[char], set: &[char]) -> bool {
    match t.iter().rposition(|&c| !py_isspace(c)) {
        Some(p) => set.contains(&t[p]),
        None => false,
    }
}

fn decomment(asm: &[char]) -> Text {
    delete_all(&rx(&[&cs(r"/\*[^\n]*?\*/")], 0), asm)
}

fn re_s(p: &str, flags: u32) -> Regex {
    rx(&[&cs(p)], flags)
}

/// `variants(source, name, arch, asm)`.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, asm: Option<&[char]>) -> Option<Vec<(Text, Text)>> {
    if arch != Some(&cs("mips")[..]) {
        return Some(vec![]);
    }
    let Some(span) = super::csource::find(source, name) else { return Some(vec![]) };
    let clean = super::csource::blank(source);
    let target = decomment(asm?);
    let lp = rx(&[&pat(
        r"\bdo\s*\{(?P<body>[^{}]*?)\b(?P<count>@ID)\s*\+=\s*1\s*;\s*(?P<step>(?P<offset>@ID)\s*\+=\s*(?P<stride>@NUM)\s*;)\s*\}\s*while\s*\(\s*(?P=count)\s*<\s*(?P<bound>@NUM)\s*\)\s*;",
    )], 0);
    let (bi, ci, si, oi, ri, ni) = (gi(&lp, "body"), gi(&lp, "count"), gi(&lp, "step"), gi(&lp, "offset"), gi(&lp, "stride"), gi(&lp, "bound"));
    for hit in finditer(&lp, &clean, span.0, span.1) {
        let count: String = grp(&clean, &hit, ci).unwrap().iter().collect();
        let offset: String = grp(&clean, &hit, oi).unwrap().iter().collect();
        let body = grp(&clean, &hit, bi).unwrap();
        let stride = int0(grp(&clean, &hit, ri).unwrap())?;
        let bound = int0(grp(&clean, &hit, ni).unwrap())?;
        let shifts: Vec<u32> = (0..bit_length(stride)).rev().filter(|n| stride & (1i128 << n) != 0).collect();
        let ok_prod = matches!(stride.checked_mul(bound), Some(p) if 0 < p && p <= 0x7fffffff);
        if count == offset || shifts.len() != 2 || !ok_prod {
            continue;
        }
        let prefix = &clean[span.0..hit[0].unwrap()];
        let setup = re_s(&format!(r"\b{count}\s*=\s*0\s*;\s*(?:{ID}\s*=\s*{NUM}\s*;\s*)*{offset}\s*=\s*0\s*;\s*$"), 0);
        let Some(init) = setup.search(prefix, 0) else { continue };
        let (is, ie) = (init[0].unwrap(), init[1].unwrap());
        if !rstrip_ends_with(&prefix[..is], &[';', '{', '}']) {
            continue;
        }
        if re_s(&format!(r"\b{count}\b"), 0).find_all(&prefix[is..ie]).len() != 1 {
            continue;
        }
        let missing = [&count, &offset].iter().any(|v| re_s(&format!(r"[;{{}}]\s*(?:s32|u32)\s+{v}\s*;"), 0).search(&prefix[..is], 0).is_none());
        if missing {
            continue;
        }
        let dirty = re_s(&format!(r"(?:&|\+\+|--)\s*\b(?:{count}|{offset})\b|\b(?:{count}|{offset})\s*(?:\+\+|--|(?:[+*/%&|^-]|<<|>>)?=(?!=))"), 0);
        if dirty.search(body, 0).is_some() || re_s(r"\b(?:goto|continue)\b", 0).search(body, 0).is_some() {
            continue;
        }
        if re_s(&format!(r"(?&)\s*\b(?:{count}|{offset})\b"), 0).search(prefix, 0).is_some() {
            continue;
        }
        let last = re_s(&format!(r"\b({ID})\s*\+\s*{offset}\s*\)\s*=\s*[^;]+;\s*$"), 0);
        let Some(ls) = last.search(body, 0) else { continue };
        let lsv: String = grp(body, &ls, 1).unwrap().iter().collect();
        let evidence = re_s(
            &format!(
                r"\b(?:sw|sh|sb)\s+\$\w+,\s*%lo\({lsv}\)\(\$\w+\)\s*\n\s*addiu\s+(\$\w+),\s*\1,\s*(?:1|0[xX]1)\s*\n\s*sltiu?\s+(\$\w+),\s*\1,\s*(?:{bound}|0[xX]{bound:x})\s*\n\s*bnez\s+\2,\s*[^\n]+\n\s*addiu\s+(\$\w+),\s*\3,\s*(?:{stride}|0[xX]{stride:x})\b"
            ),
            IGNORECASE,
        );
        if evidence.search(&target, 0).is_none() {
            continue;
        }
        let (a, b) = (hit[2 * si].unwrap(), hit[2 * si + 1].unwrap());
        let value: Vec<String> = shifts.iter().map(|&sh| if sh != 0 { format!("({count} << {sh})") } else { count.clone() }).collect();
        let new = cs(&format!("{offset} = {};", value.join(" + ")));
        return Some(vec![(cs(FAMILY), cat(&[&source[..a], &new, &source[b..]]))]);
    }
    Some(vec![])
}

/// `masked_byte_stride_variants(source, name, arch, asm)`.
pub fn masked_byte_stride_variants(source: &[char], name: &[char], arch: Option<&[char]>, asm: Option<&[char]>) -> Option<Vec<(Text, Text)>> {
    if arch != Some(&cs("mips")[..]) {
        return Some(vec![]);
    }
    let Some(span) = super::csource::find(source, name) else { return Some(vec![]) };
    let clean = super::csource::blank(source);
    let target = decomment(asm?);
    let shape = rx(&[&pat(
        r"\b(?P<index>@ID)\s*=\s*@ID\s*&\s*(?P<mask>@NUM)\s*;(?P<before>[^;{}]*?)\*\s*\(\s*\(\s*(?:u8|unsigned\s+char)\s*\*\s*\)\s*&\s*(?P<table>@ID)\s*\+\s*\(\s*(?P<scale>(?P=index)\s*\*\s*(?P<stride>@NUM))\s*\)\s*\)",
    )], 0);
    let (xi, mi, bfi, ti, sci, sti) = (gi(&shape, "index"), gi(&shape, "mask"), gi(&shape, "before"), gi(&shape, "table"), gi(&shape, "scale"), gi(&shape, "stride"));
    for hit in finditer(&shape, &clean, span.0, span.1) {
        let index: String = grp(&clean, &hit, xi).unwrap().iter().collect();
        let table: String = grp(&clean, &hit, ti).unwrap().iter().collect();
        let mask = int0(grp(&clean, &hit, mi).unwrap())?;
        let stride = int0(grp(&clean, &hit, sti).unwrap())?;
        let factor = stride.div_euclid(3);
        let prod_ok = matches!(mask.checked_mul(stride), Some(p) if p <= 0x7fffffff);
        if !(mask == 0xff || mask == 0xffff) || stride != 3 * factor || factor < 2 || factor & (factor - 1) != 0 || bit_length(factor) > 16 || !prod_ok {
            continue;
        }
        let prefix = &clean[span.0..hit[0].unwrap()];
        let before = grp(&clean, &hit, bfi).unwrap();
        let decl = re_s(&format!(r"[;{{}}]\s*(?:u32|s32|unsigned\s+int|int)\s+{index}\s*;"), 0);
        if decl.search(prefix, 0).is_none()
            || re_s(&format!(r"\b{index}\b"), 0).search(before, 0).is_some()
            || re_s(&format!(r"(?&)\s*{index}\b"), 0).search(&clean[span.0..span.1], 0).is_some()
        {
            continue;
        }
        let shift = bit_length(factor) - 1;
        let evidence = re_s(
            &format!(
                r"\bandi\s+(?P<index>\$\w+),\s*\$\w+,\s*(?:0x{mask:x}|{mask})\s*\n\s*sll\s+(?P<double>\$\w+),\s*(?P=index),\s*(?:0x)?1\s*\n\s*addu\s+(?P<sum>\$\w+),\s*(?P=double),\s*(?P=index)\s*\n\s*sll\s+(?P<stride>\$\w+),\s*(?P=sum),\s*(?:{shift}|0x{shift:x})\s*\n\s*lui\s+(?P<base>\$\w+),\s*%hi\({table}\)\s*\n\s*addu\s+(?P<address>\$\w+),\s*(?P=base),\s*(?P=stride)\s*\n\s*lbu\s+\$\w+,\s*%lo\({table}\)\((?P=address)\)"
            ),
            IGNORECASE,
        );
        if evidence.search(&target, 0).is_some() {
            let (a, b) = (hit[2 * sci].unwrap(), hit[2 * sci + 1].unwrap());
            let new = cs(&format!("({index} + ({index} << 1)) << {shift}"));
            return Some(vec![(cs(MASKED), cat(&[&source[..a], &new, &source[b..]]))]);
        }
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let run = |f: fn(&[char], &[char], Option<&[char]>, Option<&[char]>) -> Option<Vec<(Text, Text)>>| -> String {
        if a[0] == "none" || a[1] == "none" {
            return "ni".into();
        }
        let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
        let asm = if a[3] == "none" { None } else { Some(text(a[3])) };
        f(&text(a[0]), &text(a[1]), arch.as_deref(), asm.as_deref()).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))
    };
    match name {
        "counter_derived_loop_offset.variants" => Some(run(variants)),
        "counter_derived_loop_offset.masked_byte_stride_variants" => Some(run(masked_byte_stride_variants)),
        _ => None,
    }
}
