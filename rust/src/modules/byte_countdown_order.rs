//! byte_countdown_order.py: stage an unsigned byte countdown ahead of a neighboring signed byte read.
//! Complete for every argument; where Python's `integer` raises (a literal beyond 128 bits) the answer is `ni`.
use super::integer_repair_support::{edit, integer, IDENT, NUMBER};
use super::operand_lifetime_repairs::visible;
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "byte_countdown_load_order";
const FRESH: &str = "repair_countdown_byte";
const REG: &str = r"\$\w+";

fn st(t: &[char]) -> String { t.iter().collect() }
fn bounded(w: &str) -> String { format!(r"\b{w}\b") }

/// `_is_signed_reader(prefix, name)`.
fn is_signed_reader(prefix: &[char], name: &[char]) -> bool {
    let name = st(&escape(name));
    let p = format!(
        r"\b(?:inline\s+static|static\s+inline)\s+s8\s+{name}\s*\(\s*char\s*\*\s*({IDENT})\s*,\s*int\s+({IDENT})\s*\)\s*{{\s*return\s+\*\(\(s8\s*\*\)\s*\(\s*(?:\1)\s*\+\s*(?:\2)\s*\)\)\s*;\s*}}"
    );
    re(&p).search(prefix, 0).is_some()
}

/// `variants(source, name, rows, *, header='')`; `None` where the Python raises.
pub fn variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    if re(&bounded(FRESH)).search(&context, 0).is_some() { return Some(vec![]) }
    let target_re = re(&format!(
        r"lbu ({REG}), ({NUMBER})\(({REG})\)\nlb ({REG}), ({NUMBER})\((?:\3)\)\nlb ({REG}), ({NUMBER})\((?:\3)\)\naddiu (?:\1), (?:\1), (?:-1|0xffff)\nsb (?:\1), (?:\2)\((?:\3)\)"
    ));
    let mut joined: Text = vec![];
    for (_, left, _) in rows {
        if !left.is_empty() {
            if !joined.is_empty() || false { }
            joined.extend_from_slice(left);
            joined.push('\n');
        }
    }
    joined.pop();
    let mut target: BTreeSet<(i128, i128, i128)> = BTreeSet::new();
    for hit in finditer(&target_re, &joined, 0, joined.len()) {
        let g = |k: usize| group(&joined, &hit, k).to_vec();
        let mut set = vec![g(1), g(4), g(6), g(3)];
        set.sort();
        set.dedup();
        if set.len() != 4 { continue }
        target.insert((integer(&g(2))?, integer(&g(5))?, integer(&g(7))?));
    }
    if target.is_empty() { return Some(vec![]) }
    let mut changed: Text = vec![];
    for (mark, left, _) in rows {
        if mark.as_slice() != [' '] && !left.is_empty() {
            if !changed.is_empty() { changed.push('\n') }
            changed.extend_from_slice(left);
        }
    }
    // groups: 1 indent, 2 temp, 3 reader, 4 base, 5 signed_off, 6 field, 7 count_off, 8 load, 9 other_off
    let source_re = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*({IDENT})\(\s*\(char\s*\*\)\s*({IDENT})\s*,\s*({NUMBER})\s*\);\s*(\*\(\(u8\s*\*\)\s*\(\(\(char\s*\*\)\s*(?:\4)\)\s*\+\s*({NUMBER})\)\))\s*=\s*\(u8\)\s*\((\((?:\6)\))\s*-\s*1\)\s*;\s*if\s*\(\s*(?:\2)\s*<\s*(?:\3)\(\s*\(char\s*\*\)\s*(?:\4)\s*,\s*({NUMBER})\s*\)\s*\)"
    ));
    let mut candidates: Vec<Text> = vec![];
    for hit in finditer(&source_re, &part.clean, part.opening + 1, part.end) {
        let g = |k: usize| group(&part.clean, &hit, k).to_vec();
        let offsets = (integer(&g(7))?, integer(&g(5))?, integer(&g(9))?);
        if !target.contains(&offsets) { continue }
        let distinct: BTreeSet<i128> = [offsets.0, offsets.1, offsets.2].into_iter().collect();
        if distinct.len() != 3 || g(2) == g(4) { continue }
        let lbu = format!(r"\blbu \$\w+, (?:{}|{})\(", offsets.0, format!("{:#x}", offsets.0));
        if re(&lbu).search(&changed, 0).is_none() { continue }
        if !is_signed_reader(&part.clean[..part.opening], &g(3)) { continue }
        let names = [g(4), g(2), g(3), cs("u8"), cs("u32"), cs("s8")].iter().map(|n| st(n)).collect::<Vec<_>>().join("|");
        let defined = re_m(&format!(r"^\s*#\s*define\s+(?:{names})\b")).search(&context, 0).is_some();
        let vol = re(&format!(r"\b(?:volatile|_Atomic)\b[^;{{}}\n]*\b(?:{names})\b|\b(?:{names})\b[^;{{}}\n]*\b(?:volatile|_Atomic)\b")).search(&context, 0).is_some();
        if defined || vol { continue }
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let block = super::pattern_repairs::rstrip(slice(&part.clean, part.opening + 1, hs));
        let last = block.last().copied();
        if !matches!(last, Some(';' | '{' | '}' | ':')) || re(r"/[*/]|#").search(slice(source, hs, he), 0).is_some() { continue }
        let (ls, le) = span(&hit, 8);
        let expression = slice(source, ls, le).to_vec();
        let mut ins1 = cs(&format!("\n    u32 {FRESH};"));
        let _ = &mut ins1;
        let mut ins2 = g(1);
        ins2.extend(cs(&format!("{FRESH} = ")));
        ins2.extend(expression);
        ins2.extend(cs(";\n"));
        candidates.push(edit(source, &[
            (part.opening + 1, part.opening + 1, ins1),
            (hs, hs, ins2),
            (ls, le, cs(FRESH)),
        ]));
    }
    Some(if candidates.len() == 1 { vec![(FAMILY.to_string(), candidates.remove(0))] } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_countdown_order.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[2]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(v) = variants(&text(a[0]), &text(a[1]), &rows, &text(a[3])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
