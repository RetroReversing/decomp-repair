//! flag_table_byte_read.py: a flag table read as words where the target loads bytes (`*(s32 *)(table + i) != 0`),
//! written as a `u8` (or `s8`) dereference.
use super::csource::splitlines;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close_paren, finditer, group, re, span};
use super::cs;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "flag_table_byte_read";

/// `variants(source, name, asm='')`: `(family, new_source)` pairs, at most 6.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let byte = re(r"\b(lbu|lb)\s+\$\w+,\s*(?:0x)?0?\(\$\w+\)");
    let reloc = re(r"%lo");
    let mut ops: Vec<Text> = vec![];
    for row in splitlines(asm) {
        if reloc.search(row, 0).is_some() {
            continue;
        }
        for m in byte.find_all(row) {
            let op = group(row, &m, 1).to_vec();
            if !ops.contains(&op) {
                ops.push(op);
            }
        }
    }
    let part = view(source, name);
    let Some(part) = part.filter(|_| !ops.is_empty()) else { return vec![] };
    let kind = if ops.contains(&cs("lbu")) { "u8" } else { "s8" };
    let site_re = re(r"\*\s*\(\s*(s32|u32|s16|u16|int)\s*\*\s*\)\s*\(");
    let zero_re = re(r"\s*(?:!=|==)\s*0\b");
    let before_re = re(r"\b(?:if|while)\s*\(\s*!?\s*$");
    let close_re = re(r"\s*\)");
    let mut spans: Vec<(usize, usize, Text)> = vec![];
    for site in finditer(&site_re, &part.clean, part.opening, part.end) {
        let Some(stop) = close_paren(&part.clean, site[1].unwrap() - 1) else { continue };
        let after = &part.clean[stop.min(part.clean.len())..(stop + 12).min(part.clean.len())];
        let lo = part.opening.max((site[0].unwrap() as isize - 12).max(0) as usize);
        let before = &part.clean[lo.min(site[0].unwrap())..site[0].unwrap()];
        // `*(s32 *)(p + 0x78)` names its offset: the listing must load a byte there
        let inside: String = part.clean[site[1].unwrap()..stop.saturating_sub(1).max(site[1].unwrap())].iter().collect();
        let constant = inside.rsplit_once('+').and_then(|(_, k)| {
            let k = k.trim();
            k.strip_prefix("0x").map_or_else(|| k.parse::<u64>().ok(), |h| u64::from_str_radix(h, 16).ok())
        });
        if constant.is_some_and(|k| k != 0 && !re(&format!(r"\bl(?:bu|b)\s+\$\w+,\s*(?:0x0*{k:X}|0x0*{k:x}|{k})\(")).search(asm, 0).is_some()) {
            continue;
        }
        let zero = zero_re.match_at(after, 0).is_some();
        let whole = before_re.search(before, 0).is_some() && close_re.match_at(after, 0).is_some();
        if zero || whole {
            let (a, b) = span(&site, 1);
            spans.push((a, b, cs(kind)));
        }
    }
    let mut out: Vec<(String, Text)> = spans.iter().map(|s| (FAMILY.to_string(), edit(source, &[s.clone()]))).collect();
    if spans.len() > 1 {
        out.push((FAMILY.to_string(), edit(source, &spans)));
    }
    out.truncate(6);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flag_table_byte_read.variants" => {
            let asm = a.get(2).map_or(vec![], |x| text(x));
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_word_read_whose_offset_the_listing_loads_no_byte_from() {
        let src = cs("void f(s32 t) {\n    if (*(s32 *) (t + 0x78) != 0) {\n        g();\n    }\n}\n");
        assert!(variants(&src, &cs("f"), &cs("lbu $v0, 0($v1)\nlw $v0, 0x78($t1)\n")).is_empty());
        assert!(!variants(&src, &cs("f"), &cs("lbu $v0, 0($v1)\nlbu $v0, 0x78($t1)\n")).is_empty());
    }
}
