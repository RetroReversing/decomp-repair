//! shared_address_split.py: one use of a shared address written from a lower symbol. Complete for every argument.
use super::array_address_rebase::{apply, values};
use super::csource::blank;
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, rx};
use crate::pyre::IGNORECASE;

type Text = Vec<char>;

const FAMILY: &str = "shared_address_split";
const STEPS: [i64; 4] = [0x1000, 0x800, 0x400, 0x2000];
const LIMIT: usize = 12;

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body().to_vec();
    if re(r"\b(?:asm|__asm__)\b").search(&body, 0).is_some() {
        return vec![];
    }
    let clean = blank(source);
    let decl = re_m(r"^[ \t]*extern[ \t]+(?:u8|s8|char|unsigned[ \t]+char|signed[ \t]+char)[ \t]+(D_([0-9A-Fa-f]{8}))[ \t]*\[[ \t]*\][ \t]*;");
    let mut children: Vec<Text> = vec![];
    for hit in finditer(&decl, &clean, 0, clean.len()) {
        let symbol: String = group(&clean, &hit, 1).iter().collect();
        let hex: String = group(&clean, &hit, 2).iter().collect();
        let at = i64::from_str_radix(&hex, 16).unwrap();
        let uses = values(&clean, &body, part.opening, &symbol);
        if uses.len() < 2 {
            continue;
        }
        let mut chosen: Option<(String, i64)> = None;
        for step in STEPS {
            let base = format!("D_{:08X}", at - step);
            let named = at - step > 0 && rx(&[&cs(&format!(r"\b{base}\b"))], IGNORECASE).search(&clean, 0).is_some();
            if at - step > 0 && !named {
                chosen = Some((base, step));
                break;
            }
        }
        let Some((base, step)) = chosen else { continue };
        let start = span(&hit, 0).0;
        for &(s, e) in uses.iter().rev() {
            let child = apply(source, &vec![(s, e, cs(&format!("({base} + {step:#x})")))]);
            let mut out = child[..start].to_vec();
            out.extend(cs(&format!("extern u8 {base}[];\n")));
            out.extend_from_slice(&child[start..]);
            children.push(out);
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for c in children {
        if !uniq.contains(&c) {
            uniq.push(c);
        }
    }
    uniq.into_iter().take(LIMIT).map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_address_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
