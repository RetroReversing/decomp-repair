//! buffer_address_repairs.py: an address cast replaced by an existing `extern` byte-buffer symbol whose address the
//! target's `lui`/`ori`/`addiu` words prove.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, span};
use super::sdk_io_repairs::instructions;
use super::{cs, rx};
use crate::pyre::IGNORECASE;
use std::collections::BTreeSet;

type Text = Vec<char>;

/// `addresses(asm)`: the KSEG0/1 addresses built by `lui` followed by `addiu`/`ori`.
pub fn addresses(asm: &[char]) -> BTreeSet<u32> {
    let words = instructions(asm);
    let mut result = BTreeSet::new();
    for (i, &word) in words.iter().enumerate() {
        if word >> 26 != 15 {
            continue;
        }
        let reg = (word >> 16) & 31;
        let base = (word & 65535) << 16;
        for &nxt in &words[i + 1..(i + 4).min(words.len())] {
            let (op, rs, rt) = (nxt >> 26, (nxt >> 21) & 31, (nxt >> 16) & 31);
            if rs == reg && (op == 9 || op == 13) {
                let imm = (nxt & 65535) as i64;
                let off = if op == 9 && imm >= 32768 { imm - 65536 } else { imm };
                let value = ((base as i64 + off) & 0xffffffff) as u32;
                if (0x80000000..0xa0000000).contains(&value) {
                    result.insert(value);
                }
            }
            if op <= 7 || rt == reg {
                break;
            }
        }
    }
    result
}

pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if arch != Some(&cs("mips")[..]) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let mut ctx = header.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(slice(source, 0, part.opening));
    let context = blank(&ctx);
    let proof = addresses(asm);
    let mut out: Vec<(Text, Text)> = vec![];
    let decl_rx = re(r"\bextern\s+(?:const\s+)?(?:u8|s8|char|unsigned\s+char|signed\s+char)\s+(D_([89][0-9a-fA-F]{7}))\s*\[\s*\d*\s*\]\s*;");
    let find_start = find(source, name).map(|f| f.0).unwrap_or(0);
    for decl in finditer(&decl_rx, &context, 0, context.len()) {
        let symbol = group(&context, &decl, 1).to_vec();
        let encoded: String = group(&context, &decl, 2).iter().collect();
        let address = u32::from_str_radix(&encoded, 16).unwrap();
        if !proof.contains(&address) {
            continue;
        }
        let pattern = format!(r"\(\s*(?:void|u8|s8|char|unsigned\s+char|signed\s+char)\s*\*\s*\)\s*0[xX]0*{address:x}(?!\w)");
        let hit_rx = rx(&[&cs(&pattern)], IGNORECASE);
        let region = slice(&part.clean, part.opening + 1, part.end.saturating_sub(1));
        let sym: String = symbol.iter().collect();
        for hit in finditer(&hit_rx, region, 0, region.len()).into_iter().take(2) {
            let (hs, he) = span(&hit, 0);
            let start = part.opening + 1 + hs;
            if rstrip(slice(&part.clean, 0, start)).last() == Some(&'*') {
                continue;
            }
            if re(&format!(r"\b(?:int|char|u8|s8|void)\s*\**\s*{sym}\b")).search(slice(&part.clean, find_start, part.end), 0).is_some() {
                continue;
            }
            out.push((cs("proven_buffer_address"), edit(source, &[(start, part.opening + 1 + he, symbol.clone())])));
        }
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let atext = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "buffer_address_repairs.addresses" => {
            let v: Vec<u32> = addresses(&atext(a[0])).into_iter().collect();
            Some(list(&v, |x| x.to_string()))
        }
        "buffer_address_repairs.variants" => {
            let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
            let r = variants(&text(a[0]), &text(a[1]), arch.as_deref(), &atext(a[3]), &text(a[4]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
