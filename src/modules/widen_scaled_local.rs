//! widen_scaled_local.py: keep a selected allocation size wide after the target's untruncated shift.
use super::csource::{blank, find, sub};
use super::{cs, escape, rx};
use crate::pyre::{Regex, IGNORECASE};
use std::collections::HashSet;

type Text = Vec<char>;

const FAMILY: &str = "widen_scaled_local";
const ID: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[1-9][0-9]*)";

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `re.finditer(pattern, text, pos, endpos)`: matches inside `t[..endpos]` from `pos`.
fn finditer(re: &Regex, t: &[char], pos: usize, endpos: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..endpos.min(t.len())];
    let (mut out, mut at, mut adv) = (vec![], pos, false);
    while at <= t.len() {
        let Some(c) = re.search_from(t, at, adv) else { break };
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        at = e;
        out.push(c);
    }
    out
}

/// `int(text, 0)` for the NUMBER shapes; `None` when it does not fit 128 bits (the caller treats it as out of range, as the Python's
/// checks do for any such value).
fn int0(t: &[char]) -> Option<u128> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u128::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

/// `variants(source, name, arch, asm, header='')`: `[(family, child)]`; `arch` is `None` for Python's `None`.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if arch != Some(&cs("mips")[..]) {
        return vec![];
    }
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let select = rx(
        &[&cs(&format!(
            r"\b(?P<name>{ID})\s*=\s*(?P<low>{NUMBER})\s*;\s*if\s*\(\s*{ID}\s*!=\s*0\s*\)\s*{{\s*(?P=name)\s*=\s*(?P<high>{NUMBER})\s*;\s*}}\s*(?P<scale>(?P=name))\s*\*=\s*(?P<factor>{NUMBER})\s*;"
        ))],
        0,
    );
    let id_re = rx(&[&cs(ID)], 0);
    for hit in finditer(&select, &clean, span.0, span.1) {
        let g = |n: usize| &clean[hit[2 * n].unwrap()..hit[2 * n + 1].unwrap()];
        let (Some(factor), Some(low), Some(high)) = (int0(g(5)), int0(g(2)), int0(g(3))) else { continue };
        let top = low.max(high);
        if factor < 2 || factor & (factor - 1) != 0 || top > 32767 {
            continue;
        }
        let product = top * factor;
        if !(32768..=0x7fffffff).contains(&product) {
            continue;
        }
        let shift = 127 - factor.leading_zeros();
        let high_s = high.to_string();
        let hx = format!("{high:x}");
        let evidence = format!(
            r"\baddiu\s+(\$\w+),\s*\$zero,\s*(?:{high_s}|0[xX]0*{hx})\s*\n(?:\s*\.\w+:\s*\n)?\s*sll\s+\1,\s*\1,\s*(?:{shift}|0[xX]0*{shift:x})\b"
        );
        let ev = rx(&[&cs(&evidence)], IGNORECASE);
        let comment = rx(&[&cs(r"/\*[^\n]*?\*/")], 0);
        if ev.search(&sub(&comment, asm, &[]), 0).is_none() {
            continue;
        }
        let value = g(1).to_vec();
        let decl_re = rx(&[&cs(r"\b(?P<type>short|s16)\s+"), &value, &cs(r"\s*;")], 0);
        let before = &clean[span.0..hit[0].unwrap()];
        let Some(decl) = decl_re.search(before, 0) else { continue };
        let word = rx(&[&cs(r"\b"), &value, &cs(r"\b")], 0);
        if word.search(&clean[span.0 + decl[1].unwrap()..hit[0].unwrap()], 0).is_some() {
            continue;
        }
        let tail = &clean[hit[1].unwrap()..span.1];
        let reads = word.find_all(tail);
        let bad = rx(&[&cs(r"(?&)\s*"), &value, &cs(r"\b|\b"), &value, &cs(r"\s*(?:[+*/-]?=(?!=)|\+\+|--)")], 0);
        if reads.is_empty() || bad.search(tail, 0).is_some() {
            continue;
        }
        let used: HashSet<Text> = id_re
            .find_all(&join(&[&clean, &cs("\n"), header]))
            .iter()
            .map(|m| join(&[&join(&[&clean, &cs("\n"), header])[m[0].unwrap()..m[1].unwrap()]]))
            .collect();
        let mut scaled = cs("__repair_scaled_size");
        while used.contains(&scaled) {
            scaled.push('_');
        }
        let mut tail_source = source[hit[1].unwrap()..span.1].to_vec();
        for r in reads.iter().rev() {
            tail_source = join(&[&tail_source[..r[0].unwrap()], &scaled, &tail_source[r[1].unwrap()..]]);
        }
        let decl_end = span.0 + decl[1].unwrap();
        let decl_start = span.0 + decl[2].unwrap();
        let decl_type_end = span.0 + decl[3].unwrap();
        let line = source[..decl_start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let ws = rx(&[&cs(r"[^\S\n]*")], 0);
        let m = ws.match_at(&source[line..], 0).unwrap();
        let indent = source[line..line + m[1].unwrap()].to_vec();
        let scale_at = hit[2 * 4].unwrap();
        let mut child = join(&[&source[..decl_start], &cs("s32"), &source[decl_type_end..decl_end], &cs("\n"), &indent, &cs("s32 "), &scaled, &cs(";")]);
        child.extend_from_slice(&source[decl_end..scale_at]);
        child.extend(join(&[&scaled, &cs(" = "), &value, &cs(" * "), g(5), &cs(";"), &tail_source, &source[span.1..]]));
        return vec![(cs(FAMILY), child)];
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let _ = escape;
    match name {
        "widen_scaled_local.variants" => {
            let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
            Some(list(&variants(&text(a[0]), &text(a[1]), arch.as_deref(), &text(a[3]), &text(a[4])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
