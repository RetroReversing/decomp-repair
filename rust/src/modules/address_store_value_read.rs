//! address_store_value_read.py: a store whose value is the address of a word global, where the game stored the global's value
//! (`= (s32)&D_800B2FE0;` becomes `= D_800B2FE0;`). Complete for every argument.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{grp, rfind_ch, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "stored_address_value_read";
const LIMIT: usize = 6;
const WORD: &str = r"(?:s32|u32|int|unsigned\s+int|M2C_UNK|M2C_UNK32)";

fn is_word(source: &[char], header: &[char], symbol: &[char]) -> bool {
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let e: String = escape(symbol).iter().collect();
    re(&format!(r"\bextern\s+{WORD}\s+{e}\s*;")).search(&both, 0).is_some()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let store = re(&format!(r"(?<![=!<>+\-*/%&|^])=(?!=)\s*(?P<rhs>(?:\(\s*{WORD}\s*\)\s*)?&\s*(?P<s>{IDENT}))\s*;"));
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(&store, &part.clean, part.opening + 1, part.end) {
        let symbol = grp(&part.clean, &hit, 2).unwrap().to_vec();
        if !is_word(source, header, &symbol) {
            continue;
        }
        let hs = hit[0].unwrap();
        let line_start = [';', '{', '}'].iter().map(|&c| rfind_ch(&part.clean, c, 0, hs).map_or(-1, |p| p as isize)).max().unwrap() + 1;
        let sym: String = escape(&symbol).iter().collect();
        if re(&format!(r"\b{sym}\b")).search(slice(&part.clean, line_start as usize, hs), 0).is_some() {
            continue;
        }
        let (a, b) = span(&hit, 1);
        edits.push((a, b, symbol));
    }
    let mut children: Vec<(Text, Text)> = edits.iter().take(LIMIT).map(|e| (cs(FAMILY), edit(source, std::slice::from_ref(e)))).collect();
    if edits.len() > 1 {
        children.push((cs(FAMILY), edit(source, &edits)));
    }
    children
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "address_store_value_read.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
