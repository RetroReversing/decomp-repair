//! halfword_before_float_store.py: stage a signed record field before a witnessed global float store.
//! Complete for every argument; where Python's `integer` raises (a literal beyond 128 bits) the answer is `ni`.
use super::integer_repair_support::{edit, integer, IDENT, NUMBER};
use super::operand_lifetime_repairs::visible;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "halfword_before_float_store";
const FRESH: &str = "repair_signed_field";
const REG: &str = r"\$\w+";
const WORD: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn st(t: &[char]) -> String { t.iter().collect() }

/// `re.fullmatch`.
fn fm(p: &str) -> Regex { re(&format!(r"(?:{p})\Z")) }

fn txt(t: &[char], c: &Caps, k: usize) -> Text { group(t, c, k).to_vec() }

/// `_load(expression, type_)`: (base, offset) of `(*((type*)(((char*)base)+offset)))`.
fn load(expression: &[char], type_: &str) -> Option<(Text, Text)> {
    let p = format!(r"\(\*\(\({}\*\)\(\(\(char\*\)(.+)\)\+({NUMBER})\)\)\)", st(&escape(&cs(type_))));
    let c = fm(&p).match_at(expression, 0)?;
    Some((txt(expression, &c, 1), txt(expression, &c, 2)))
}

type Key = (Text, i128, i128, i128, i128);

/// `_targets(rows)`; `None` where `integer` raises.
fn targets(rows: &[(Text, Text, Text)]) -> Option<BTreeSet<Key>> {
    let target: Vec<(bool, &Text)> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| (r.0.as_slice() != [' '], &r.1)).collect();
    let candidate: Vec<(bool, &Text)> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| (r.0.as_slice() != [' '], &r.2)).collect();
    let (ptr_re, field_re) = (fm(&format!(r"lw ({REG}), ({WORD})\(({REG})\)")), fm(&format!(r"lh ({REG}), ({WORD})\(({REG})\)")));
    let store_re = fm(&format!(r"swc1 ({REG}), %lo\(({IDENT})\)\(\$at\)"));
    let compare_re = fm(&format!(r"slti ({REG}), ({REG}), ({WORD})"));
    let upper_re = fm(&format!(r"lui \$at, ({WORD})"));
    let lower_re = fm(&format!(r"ori \$at, \$at, ({WORD})"));
    let mut later: BTreeSet<(Text, Text, Text)> = BTreeSet::new();
    for w in candidate.windows(3) {
        let ((_, store), (p_changed, ptr), (f_changed, field)) = (w[0], w[1], w[2]);
        if !(p_changed || f_changed) { continue }
        let (Some(m), Some(pointer), Some(read)) = (store_re.match_at(store, 0), ptr_re.match_at(ptr, 0), field_re.match_at(field, 0)) else { continue };
        if txt(field, &read, 3) == txt(ptr, &pointer, 1) {
            later.insert((txt(store, &m, 2), txt(ptr, &pointer, 2), txt(field, &read, 2)));
        }
    }
    let mut hits = BTreeSet::new();
    if target.len() < 2 { return Some(hits) }
    for i in 6..target.len() - 1 {
        let (changed, store) = target[i];
        let Some(written) = store_re.match_at(store, 0) else { continue };
        let (ptr, upper, lower, mov, half, address) = (target[i - 6].1, target[i - 5].1, target[i - 4].1, target[i - 3].1, target[i - 2].1, target[i - 1].1);
        let (Some(pointer), Some(hi), Some(lo), Some(field)) = (ptr_re.match_at(ptr, 0), upper_re.match_at(upper, 0), lower_re.match_at(lower, 0), field_re.match_at(half, 0)) else { continue };
        let Some(compare) = compare_re.match_at(target[i + 1].1, 0) else { continue };
        let (register, symbol) = (txt(store, &written, 1), txt(store, &written, 2));
        let key = (symbol.clone(), txt(ptr, &pointer, 2), txt(half, &field, 2));
        if !later.contains(&key) || txt(half, &field, 3) != txt(ptr, &pointer, 1) || txt(target[i + 1].1, &compare, 2) != txt(half, &field, 1)
            || *address != cs(&format!("lui $at, %hi({})", st(&symbol))) || *mov != cs(&format!("mtc1 $at, {}", st(&register))) { continue }
        if !changed && !target[i - 6..i].iter().any(|(f, _)| *f) { continue }
        let (h, l) = (integer(&txt(upper, &hi, 1))?, integer(&txt(lower, &lo, 1))?);
        // a value of more than 32 bits never equals a single-precision pattern, so clamp it
        let bits = if h >= 1 << 40 || l >= 1 << 40 { i128::MAX } else { (h << 16) | l };
        hits.insert((symbol, integer(&key.1)?, integer(&key.2)?, integer(&txt(target[i + 1].1, &compare, 3))?, bits));
    }
    Some(hits)
}

/// `variants(source, name, rows, *, header='')`; `None` where the Python raises.
pub fn variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)], header: &[char]) -> Option<Vec<(String, Text)>> {
    let targets = targets(rows)?;
    if targets.is_empty() { return Some(vec![]) }
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    if re(&format!(r"\b{FRESH}\b")).search(&context, 0).is_some() { return Some(vec![]) }
    let source_re = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*(\d+\.\d+[fF])\s*;[ \t]*\n[ \t]*if\s*\(\s*([^;<>&=\n]+?)\s*<\s*({NUMBER})\s*\)"));
    let ident_full = fm(IDENT);
    let mut options: Vec<Text> = vec![];
    for m in finditer(&source_re, &part.clean, part.opening + 1, part.end) {
        let clean = &part.clean;
        let squeezed: Text = group(clean, &m, 4).iter().copied().filter(|c| !py_isspace(*c)).collect();
        let Some((fbase, foffset)) = load(&squeezed, "s16") else { continue };
        let Some((pbase, poffset)) = load(&fbase, "void*") else { continue };
        if ident_full.match_at(&pbase, 0).is_none() { continue }
        let text = group(clean, &m, 3);
        let value: f64 = st(&text[..text.len() - 1]).parse().unwrap_or(f64::INFINITY);
        let single = value as f32;
        if single.is_infinite() && !value.is_infinite() { continue }
        let symbol = txt(clean, &m, 2);
        let key = (symbol.clone(), integer(&poffset)?, integer(&foffset)?, integer(group(clean, &m, 5))?, single.to_bits() as i128);
        let sym = st(&symbol);
        if !targets.contains(&key) || re(&format!(r"\bextern\s+f32\s+{sym}\s*;")).search(&context, 0).is_none() { continue }
        if re(&format!(r"\b(?:f32|float)\s+{sym}\b")).search(part.body(), 0).is_some() { continue }
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let before = rstrip(slice(clean, part.opening + 1, ms));
        if matches!(before.last(), Some(c) if !";{}:".contains(*c)) || re(r"/[*/]|#").search(slice(source, ms, me), 0).is_some() { continue }
        let objects = format!("{}|{}", st(&pbase), sym);
        let names = format!("{objects}|s16|s32|f32");
        let bad = format!(r"^\s*#\s*(?:define|undef)\s+(?:{names})\b|\b(?:volatile|_Atomic)\b[^;{{}}\n]*\b(?:{objects})\b|\btypedef\b[^;\n]*\bvolatile\b[^;\n]*\b(?:s16|s32|f32)\s*;");
        if re_m(&bad).search(&context, 0).is_some() { continue }
        let (fs, fe) = span(&m, 4);
        let mut prefix = txt(clean, &m, 1);
        prefix.extend(cs(&format!("{FRESH} = ")));
        prefix.extend_from_slice(slice(source, fs, fe));
        prefix.extend(cs(";\n"));
        options.push(edit(source, &[
            (part.opening + 1, part.opening + 1, cs(&format!("\n    s32 {FRESH};"))),
            (ms, ms, prefix),
            (fs, fe, cs(FRESH)),
        ]));
    }
    Some(if options.len() == 1 { vec![(FAMILY.to_string(), options.remove(0))] } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "halfword_before_float_store.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[2]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(v) = variants(&text(a[0]), &text(a[1]), &rows, &text(a[3])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
