//! buffer_read_for_param_compare.py: a compare against a parameter where the target loads from the function's own local
//! buffer; the compare reads the buffer at that offset instead (`*(s16 *)(sp10 + 0x26) == 1`).
//! `ni` when a stack offset or buffer size is a decimal with a leading zero (Python's `int(x, 0)` raises) or too large.
use super::csource::blank;
use super::pattern_repairs::{finditer, re, slice};
use super::wave3_m_util::{fullmatch, grp, int0, span};
use super::{cs, escape, rx};
use crate::pyre::IGNORECASE;

type Text = Vec<char>;

const FAMILY: &str = "buffer_read_for_param_compare";
const LIMIT: usize = 12;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";

fn element(t: &str) -> usize {
    match t {
        "char" | "u8" | "s8" | "unsigned char" | "signed char" => 1,
        "s16" | "u16" => 2,
        "s32" | "u32" | "int" => 4,
        _ => 0,
    }
}

fn ops(op: &str) -> &'static str {
    match op { "lb" => "s8", "lbu" => "u8", "lh" => "s16", "lhu" => "u16", _ => "s32" }
}

/// `variants(source, name, asm)`; `None` (keep the Python) as described in the module comment.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let n: String = escape(name).iter().collect();
    let Some(head) = re(&format!(r"\b{n}\s*\(([^)]*)\)\s*{{")).search(&clean, 0) else { return Some(vec![]) };
    let (hs, he) = span(&head, 1);
    let args = super::wave3_m_util::strip(&clean[hs..he]).to_vec();
    let mut params: Vec<Text> = re(&format!(r"({IDENT})\s*(?:,|$)")).find_all(&args).iter().map(|m| grp(&args, m, 1).unwrap().to_vec()).collect();
    params.sort();
    params.dedup();
    let opening = head[1].unwrap() - 1;
    let (mut depth, mut end) = (0i64, None);
    for i in opening..clean.len() {
        depth += (clean[i] == '{') as i64 - (clean[i] == '}') as i64;
        if depth == 0 {
            end = Some(i);
            break;
        }
    }
    let Some(end) = end else { return Some(vec![]) };
    let body = slice(&clean, opening, end).to_vec();
    if re(r"\b(?:asm|__asm__|goto|volatile)\b").search(&body, 0).is_some() {
        return Some(vec![]);
    }
    let load = re(r"\b(lbu|lb|lhu|lh|lw)\s+\$\w+\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\s*\$sp\s*\)");
    let mut loads: Vec<(String, u128)> = vec![];
    for m in load.find_all(asm) {
        let off = match int0(grp(asm, &m, 2).unwrap()) { Ok(Some(v)) => v, _ => return None };
        let l = (grp(asm, &m, 1).unwrap().iter().collect::<String>(), off);
        if !loads.contains(&l) {
            loads.push(l);
        }
    }
    let buffer = re(&format!(r"\b(unsigned char|signed char|{IDENT})\s+({IDENT})\s*\[\s*(0[xX][0-9a-fA-F]+|\d+)\s*\]\s*;"));
    let site_alt: Vec<String> = params.iter().map(|p| escape(p).iter().collect()).collect();
    let site = re(&format!(
        r"(\(\s*(?:unsigned\s+|signed\s+)?(?:char|short|int|[su](?:8|16|32))\s*\)\s*)?((?<![\w.>])(?:{})\b)\s*\)*\s*(==|!=|<=|>=|<|>)\s*({NUMBER})\b",
        site_alt.join("|")
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    for buf in buffer.find_all(&body) {
        let ty: String = grp(&body, &buf, 1).unwrap().iter().collect();
        let size_n = match int0(grp(&body, &buf, 3).unwrap()) { Ok(Some(v)) => v, _ => return None };
        let Some(size) = size_n.checked_mul(element(&ty) as u128) else { return None };
        let bname = grp(&body, &buf, 2).unwrap().to_vec();
        let label = fullmatch(&[&cs("sp([0-9A-Fa-f]+)")], 0, &bname);
        let base = label.map(|l| u128::from_str_radix(&grp(&bname, &l, 1).unwrap().iter().collect::<String>(), 16).ok());
        let base = match base { Some(Some(b)) => Some(b), Some(None) => return None, None => None };
        let Some(base) = base else { continue };
        if size == 0 {
            continue;
        }
        let probe = rx(&[&cs(&format!(r"addiu\s+\$\w+\s*,\s*\$sp\s*,\s*(?:0x)?{base:x}\b"))], IGNORECASE);
        if probe.search(asm, 0).is_none() {
            continue;
        }
        for (op, at) in &loads {
            let width: u128 = match op.as_str() { "lbu" | "lb" => 1, "lhu" | "lh" => 2, _ => 4 };
            if !(base <= *at && *at < base + size) || at + width > base + size || at % width != 0 {
                continue;
            }
            let read: Text = format!("*({} *)({} + {:#x})", ops(op), bname.iter().collect::<String>(), at - base).chars().collect();
            let in_clean = !read.is_empty() && clean.windows(read.len()).any(|w| w == &read[..]);
            let mut bracket = bname.clone();
            bracket.push('[');
            let count = body.windows(bracket.len()).filter(|w| *w == &bracket[..]).count(); // overlap impossible: `[` ends it
            if in_clean || count > 1 {
                continue;
            }
            if params.is_empty() {
                continue;
            }
            for m in finditer(&site, &body, 0, body.len()) {
                let a = opening + m[0].unwrap();
                let b = opening + m[5].unwrap();
                let mut text = source[..a].to_vec();
                text.extend_from_slice(&read);
                text.extend_from_slice(&source[b..]);
                out.push((cs(FAMILY), text));
                if out.len() >= LIMIT {
                    return Some(out);
                }
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "buffer_read_for_param_compare.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
