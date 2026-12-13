//! word_low_byte_read.py: rewrite `M2C_FIELD(&words[i], u8 *, 3)` / `u16 *, 2` to `(u8) words[i]` on big-endian MIPS
//! when the word array is declared as `extern s32|u32|int` and `asm` contains the corresponding load.
//! `variants` is infallible; `dispatch` guards nullable/omitted `asm` (`"none"`) and `arch` (`"mips"` default).
use super::cs;
use super::csource::{blank, find, strip};
use super::integer_repair_support::edit;
use super::pattern_repairs::{close_paren, contains, group, re, re_m, slice, Edit};
use super::wave3_m_util::fullmatch;
use crate::pyre::{Regex, DOTALL};
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "word_low_byte_read";
const PARTS: [(&str, &str, &str); 4] = [
    ("u8", "3", "lbu"),
    ("s8", "3", "lb"),
    ("u16", "2", "lhu"),
    ("s16", "2", "lh"),
];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn words_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^[ \t]*extern\s+(?:s32|u32|int)\s+([A-Za-z_]\w*)\s*(?:\[\w*\]\s*)+;"))
}
fn m2c_field_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bM2C_FIELD\s*\("))
}
fn elem_pat() -> &'static Text {
    static P: OnceLock<Text> = OnceLock::new();
    P.get_or_init(|| cs(r"(?&)\s*(([A-Za-z_]\w*)\s*\[.+\])"))
}

pub fn variants(source: &[char], name: &[char], asm: &[char], arch: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    if asm.is_empty() || arch != cs("mips").as_slice() || !contains(source, "M2C_FIELD") {
        return vec![];
    }
    let clean = blank(source);
    let words: BTreeSet<Text> = words_re()
        .find_all(&clean)
        .into_iter()
        .map(|m| group(&clean, &m, 1).to_vec())
        .collect();
    let mut edits: Vec<Edit> = vec![];
    for hit in m2c_field_re().find_all(slice(&clean, span.0, span.1)) {
        let opening = span.0 + hit[1].unwrap() - 1;
        let Some(end) = close_paren(&clean, opening) else { continue };
        if end == 0 {
            continue;
        }
        let inner = slice(&clean, opening + 1, end - 1);
        for &(kind, offset, load) in &PARTS {
            let tail_re = re(&format!(r",\s*{kind}\s*\*\s*,\s*(?:{offset}|0x{offset})\s*$"));
            let Some(tail) = tail_re.search(inner, 0) else { continue };
            let load_re = re(&format!(r"\b{load}\s+\$\w+\s*,\s*(?:0x{offset}|{offset})\("));
            if load_re.search(asm, 0).is_none() {
                continue;
            }
            let mut address = strip(slice(source, opening + 1, opening + 1 + tail[0].unwrap())).to_vec();
            while address.first() == Some(&'(') && close_paren(&address, 0) == Some(address.len()) {
                address = strip(&address[1..address.len() - 1]).to_vec();
            }
            if let Some(element) = fullmatch(&[elem_pat()], DOTALL, &address) {
                if words.contains(group(&address, &element, 2)) {
                    edits.push((
                        span.0 + hit[0].unwrap(),
                        end,
                        cs(&format!("(({kind}) {})", st(group(&address, &element, 1)))),
                    ));
                }
            }
        }
    }
    if edits.is_empty() {
        vec![]
    } else {
        vec![(FAMILY.to_string(), edit(source, &edits))]
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_low_byte_read.variants" => {
            let asm = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            let arch = if a.len() <= 3 {
                cs("mips")
            } else if a[3] == "none" {
                vec![]
            } else {
                text(a[3])
            };
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm, &arch), |(f, t)| {
                tuple(&[s(&cs(f)), s(t)])
            }))
        }
        _ => None,
    }
}
