//! word_global_narrow_read.py: a `(u16) SYM` / `(u8) SYM` cast of a word global written as `(*((u16 *) (&SYM)))`
//! when the target loads that width at the symbol's own address.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::{cs, escape};

const FAMILY: &str = "word_global_narrow_read";
const LIMIT: usize = 8;
const HALF: &str = r"(?:u16|s16|unsigned\s+short|short|signed\s+short)";
const BYTE: &str = r"(?:u8|s8|unsigned\s+char|char|signed\s+char)";
const WORD: &str = r"(?:u32|s32|unsigned\s+int|unsigned\s+long|unsigned|int|long|signed\s+int)";
type Text = Vec<char>;

/// `_loads(asm)`: `(symbol, widths)` in first-seen order, `widths` a subset of `{16, 8}`.
fn loads(asm: &[char]) -> Vec<(Text, [bool; 2])> {
    let rx = re(&format!(r"\b(lhu|lh|lbu|lb)\s+\$\w+\s*,\s*%lo\(\s*({IDENT})\s*\)"));
    let mut found: Vec<(Text, [bool; 2])> = vec![];
    for hit in finditer(&rx, asm, 0, asm.len()) {
        let sym = group(asm, &hit, 2).to_vec();
        let half = group(asm, &hit, 1).starts_with(&['l', 'h']);
        let at = match found.iter().position(|f| f.0 == sym) {
            Some(i) => i,
            None => {
                found.push((sym, [false, false]));
                found.len() - 1
            }
        };
        found[at].1[if half { 0 } else { 1 }] = true;
    }
    found
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let found = loads(asm);
    let Some(region) = find(source, name) else { return vec![] };
    if found.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let text = slice(&clean, region.0, region.1);
    let ws = re(r"\s+");
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    for (symbol, widths) in &found {
        let word: String = escape(symbol).iter().collect();
        if re(&format!(r"\b(?:extern\s+)?(?:volatile\s+)?{WORD}\s+{word}\s*;")).search(&clean, 0).is_none() {
            continue;
        }
        let kinds: Vec<&str> = [(widths[0], HALF), (widths[1], BYTE)].iter().filter(|k| k.0).map(|k| k.1).collect();
        for kind in kinds {
            let pattern = re(&format!(r"\(\s*({kind})\s*\)\s*({word})\b(?!\s*(?:\[|\.|->|\())"));
            for hit in finditer(&pattern, text, 0, text.len()) {
                let (a, b) = span(&hit, 0);
                let k = group(text, &hit, 1);
                let mut kind_text: Text = vec![];
                let mut last = 0;
                for m in ws.find_all(k) {
                    kind_text.extend_from_slice(&k[last..m[0].unwrap()]);
                    kind_text.push(' ');
                    last = m[1].unwrap();
                }
                kind_text.extend_from_slice(&k[last..]);
                let mut rep = cs("(*((");
                rep.extend(kind_text);
                rep.extend(cs(" *) (&"));
                rep.extend_from_slice(symbol);
                rep.extend(cs(")))"));
                sites.push((region.0 + a, region.0 + b, rep));
            }
        }
    }
    if sites.is_empty() {
        return vec![];
    }
    sites.sort();
    let mut results = vec![(cs(FAMILY), edit(source, &sites))];
    if sites.len() > 1 {
        for site in sites.iter().take(LIMIT) {
            results.push((cs(FAMILY), edit(source, std::slice::from_ref(site))));
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_global_narrow_read.variants" => {
            let asm = a.get(2).map_or(vec![], |x| text(x));
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
