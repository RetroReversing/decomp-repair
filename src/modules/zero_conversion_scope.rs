//! zero_conversion_scope.py: preserve a known zero through a narrow conversion for MIPS allocation.
use super::csource::{blank, find};
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;

const FAMILY: &str = "zero_conversion_scope";
const ID: &str = r"[A-Za-z_]\w*";

type S = Vec<char>;

fn cat(parts: &[&[char]]) -> S {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name, arch='mips')`; `arch` is `None` for Python's `None` (not `'mips'`, so nothing).
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>) -> Vec<(S, S)> {
    if arch != Some(&cs("mips")[..]) {
        return vec![];
    }
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi_c = hi.min(clean.len());
    let Some(opening) = (lo..hi_c).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(closing) = (0..hi_c).rev().find(|&i| clean[i] == '}') else { return vec![] };
    if closing < opening || rx(&[&cs(r"^\s*#")], MULTILINE).search(&clean, 0).is_some() {
        return vec![];
    }
    let body: S = clean[opening + 1..closing].to_vec();
    let pattern = rx(
        &[&cs(&format!(
            r"(?:^|[;{{}}])\s*(?P<value>{ID})\s*=\s*\*\s*(?P<pointer>{ID})\s*;\s*(?P<zero>{ID})\s*=\s*(?P<expr>0|(?:\(u16\)|\(unsigned\s+short\))\s*(?P=value)\s*\^\s*\(\s*(?:(?:\(u32\)|\(unsigned\s+int\))\s*)?(?P=value)\s*&\s*0[xX][fF]{{4}}\s*\))\s*;\s*do\s*\{{\s*{ID}\s*=\s*(?:\({ID}\)\s*)?\(\s*(?P=zero)\s*<\s*(?P=value)\s*\)\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;"
        ))],
        0,
    );
    let mut out: Vec<(S, S)> = vec![];
    for hit in pattern.find_all(&body) {
        let g = |n: usize| body[hit[2 * n].unwrap()..hit[2 * n + 1].unwrap()].to_vec();
        let (value, pointer, zero, expr) = (g(1), g(2), g(3), g(4));
        let hit_start = hit[0].unwrap();
        if value == zero {
            continue;
        }
        let mut broke = false;
        for var in [&value, &zero] {
            let ev = escape(var);
            let decls = rx(&[&cs(r"(?:^|[;{}])\s*(?:s32|u32|int|long|unsigned\s+int)\s+"), &ev, &cs(r"\s*;")], 0).find_all(&body);
            let shadows = rx(&[&cs(&format!(r"(?:^|[;{{}}])\s*(?:(?:const|volatile|unsigned|signed|struct)\s+)*{ID}\s+")), &ev, &cs(r"\s*(?:[;=\[])")], 0).find_all(&body);
            if shadows.len() != 1 || decls.len() != 1 || decls[0][1].unwrap() > hit_start {
                broke = true;
                break;
            }
            let prefix = &body[..decls[0][0].unwrap()];
            if prefix.iter().filter(|&&c| c == '{').count() != prefix.iter().filter(|&&c| c == '}').count() {
                broke = true;
                break;
            }
            if rx(&[&cs(r"(?&)\s*\(*\s*"), &ev, &cs(r"\b")], 0).search(&body, 0).is_some() {
                broke = true;
                break;
            }
        }
        if broke {
            continue;
        }
        let start = opening + 1 + hit[2 * 3].unwrap();
        let expr_end = opening + 1 + hit[2 * 4 + 1].unwrap();
        if expr == cs("0") {
            let r = cat(&[&zero, &cs(" = (unsigned short) "), &value, &cs(" ^ ((unsigned int) "), &value, &cs(" & 0xFFFF)")]);
            out.push((cs(FAMILY), cat(&[&source[..start], &r, &source[expr_end..]])));
        }
        let ep = escape(&pointer);
        let decl = rx(&[&cs(r"(?:^|[;{}])\s*(?:volatile\s+)?(?:s32|u32|int|long|unsigned\s+int)\s*\*\s*"), &pointer, &cs(r"\s*;")], 0).find_all(&body);
        let shadows = rx(&[&cs(&format!(r"(?:^|[;{{}}])\s*(?:(?:const|volatile|unsigned|signed|struct)\s+)*{ID}\s*\**\s*")), &pointer, &cs(r"\s*(?:[;=\[])")], 0).find_all(&body);
        let _ = &ep;
        if shadows.len() != 1 || decl.len() != 1 || decl[0][1].unwrap() > hit_start || rx(&[&cs(r"(?&)\s*\(*\s*"), &pointer, &cs(r"\b")], 0).search(&body, 0).is_some() {
            continue;
        }
        let prefix = &body[..decl[0][0].unwrap()];
        if prefix.iter().filter(|&&c| c == '{').count() != prefix.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let r = cat(&[&zero, &cs(" = (unsigned short) (unsigned int) "), &pointer, &cs(" ^ ((unsigned int) "), &pointer, &cs(" & 0xFFFF)")]);
        out.push((cs(FAMILY), cat(&[&source[..start], &r, &source[expr_end..]])));
    }
    out.truncate(8);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_conversion_scope.variants" => {
            let arch = a.get(2).map(|x| if *x == "none" { None } else { Some(text(x)) });
            let arch = match arch {
                None => Some(cs("mips")),
                Some(x) => x,
            };
            Some(list(&variants(&text(a[0]), &text(a[1]), arch.as_deref()), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
