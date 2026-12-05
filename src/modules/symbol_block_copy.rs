//! symbol_block_copy.py: a block copied word by word from one symbol, written as the struct assignment it was.
//! `variants(source, name)`; `None`: Python raises on an offset such as `08` (`int(.., 0)`), keep the Python.
use super::csource::{blank, find};
use super::default_alias_label_reset::int0;
use super::pattern_repairs::{close, finditer, group, py_int, re_m, slice, slice_from};
use super::{cs, rx};
use crate::pyre::MULTILINE;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
const FAMILY: &str = "symbol_block_copy";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const WORD: &str = r"(?:s32|u32|int|M2C_UNK|M2C_UNK32)";

/// `_target(m)`: what the destination is an offset from, and the offset.
fn target(clean: &[char], m: &Caps) -> Option<(Text, i128)> {
    if m[8].is_some() {
        return Some((cs("globals"), py_int(&group(clean, m, 4)[2..], 16)?));
    }
    Some((group(clean, m, 2).to_vec(), int0(group(clean, m, 3))?))
}

fn runs(clean: &[char], opening: usize, end: usize) -> Option<Vec<Vec<Caps>>> {
    let store = rx(
        &[&cs(&format!(
            r"^([ \t]*)(?:M2C_FIELD\(\s*([^,;\n]+?)\s*,\s*{WORD}\s*\*\s*,\s*({NUM})\s*\)|(D_[0-9A-Fa-f]{{8}}))\s*=\s*(?:\(\s*{WORD}\s*\)\s*)?M2C_FIELD\(\s*&\s*({ID})\s*,\s*{WORD}\s*\*\s*,\s*({NUM})\s*\)\s*;[ \t]*\n"
        ))],
        MULTILINE,
    );
    let stores = finditer(&store, clean, opening, end);
    let (mut runs, mut k) = (vec![], 0);
    while k < stores.len() {
        let first = &stores[k];
        let (base, off) = target(clean, first)?;
        let mut run = vec![first.clone()];
        for later in &stores[k + 1..] {
            let n = run.len() as i128;
            if later[0] != run.last().unwrap()[1] || group(clean, later, 5) != group(clean, first, 5) {
                break;
            }
            let (lb, lo) = target(clean, later)?;
            if (lb, lo) != (base.clone(), off + 4 * n) {
                break;
            }
            if int0(group(clean, later, 6))? != int0(group(clean, first, 6))? + 4 * n {
                break;
            }
            run.push(later.clone());
        }
        k += run.len();
        if (2..=16).contains(&run.len()) {
            runs.push(run);
        }
    }
    Some(runs)
}

fn line(source: &[char], run: &[Caps], constant: bool) -> Option<Text> {
    let first = &run[0];
    let record = format!("__repair_block{}", run.len());
    let soff = int0(group(source, first, 6))?;
    let sname: String = group(source, first, 5).iter().collect();
    let src = if soff == 0 { format!("&{sname}") } else { format!("((char *) &{sname} + 0x{soff:X})") };
    let dst = if first[8].is_some() {
        let symbol: String = group(source, first, 4).iter().collect();
        if constant { format!("0x{}", &symbol[2..]) } else { format!("&{symbol}") }
    } else {
        let base: String = group(source, first, 2).iter().collect();
        let off = int0(group(source, first, 3))?;
        if off == 0 { base } else { format!("((char *) {base} + 0x{off:X})") }
    };
    let indent: String = group(source, first, 1).iter().collect();
    Some(cs(&format!("{indent}*({record} *) {dst} = *({record} *) {src};\n")))
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let runs = runs(&clean, opening, end)?;
    if runs.is_empty() {
        return Some(vec![]);
    }
    let named = runs.iter().any(|r| r[0][8].is_some());
    let mut result = vec![];
    for &constant in if named { &[true, false][..] } else { &[false][..] } {
        let mut text = source.to_vec();
        for run in runs.iter().rev() {
            let mut t = slice(&text, 0, run[0][0].unwrap()).to_vec();
            t.extend(line(source, run, constant)?);
            t.extend_from_slice(slice_from(&text, run.last().unwrap()[1].unwrap()));
            text = t;
        }
        let sizes: BTreeSet<usize> = runs.iter().map(|r| r.len()).collect();
        let mut typedefs = String::new();
        for n in sizes {
            let marker = cs(&format!("__repair_block{n};"));
            if !(0..source.len()).any(|i| source[i..].starts_with(&marker)) {
                typedefs.push_str(&format!("typedef struct {{ s32 w[{n}]; }} __repair_block{n};\n"));
            }
        }
        let at = source[..sp.0.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let mut out = text[..at].to_vec();
        out.extend(cs(&typedefs));
        out.extend_from_slice(&text[at..]);
        result.push((cs(FAMILY), out));
    }
    let _ = re_m;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "symbol_block_copy.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
