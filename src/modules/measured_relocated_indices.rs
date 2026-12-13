//! measured_relocated_indices.py: recover byte addressing when a generated word pointer scales a relocation twice.
//! `variants(source, name, header, rows, changed)`; `None` is a hand-back to the Python: a `changed` index outside `rows`
//! (the Python raises IndexError or counts from the end for a negative one), or an `integer` the Python reads differently.
use super::csource::{blank, splitlines, strip};
use super::integer_repair_support::{edit, integer, split_args, view, View, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape};
use std::collections::BTreeMap;

type Text = Vec<char>;
type Row = (Text, Text);
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
type Ni = ();

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn int(t: &[char]) -> Result<i128, Ni> {
    integer(t).ok_or(())
}

/// `rows[i]` for a non-negative in-range `i` (the rest is a hand-back).
fn row(rows: &[Row], i: i64) -> Result<&Row, Ni> {
    if i < 0 || i as usize >= rows.len() {
        return Err(());
    }
    Ok(&rows[i as usize])
}

/// `rows[a:b]` for non-negative bounds, as Python clips them.
fn rows_slice(rows: &[Row], a: i64, b: i64) -> Result<&[Row], Ni> {
    if a < 0 || b < 0 {
        return Err(());
    }
    let (a, b) = ((a as usize).min(rows.len()), (b as usize).min(rows.len()));
    Ok(if a >= b { &rows[0..0] } else { &rows[a..b] })
}

fn join_rows(rs: &[Row], side: usize) -> Text {
    let mut out = vec![];
    for (k, r) in rs.iter().enumerate() {
        if k > 0 {
            out.push('\n');
        }
        out.extend_from_slice(if side == 1 { &r.0 } else { &r.1 });
    }
    out
}

fn scale_sites(rows: &[Row], changed: &[i64]) -> Result<BTreeMap<(Text, String), i64>, Ni> {
    let mut sites: BTreeMap<(Text, String), i64> = BTreeMap::new();
    let none = BTreeMap::new();
    let shift = format!(r"sll (\$\w+), \1, ({NUMBER})");
    for &i in changed {
        let r = row(rows, i)?;
        let (Some(wanted), Some(actual)) = (full(&shift, &r.0), full(&shift, &r.1)) else { return Ok(none) };
        let (wreg, areg) = (group(&r.0, &wanted, 1), group(&r.1, &actual, 1));
        if wreg != areg || int(group(&r.1, &actual, 2))? != int(group(&r.0, &wanted, 2))? + 2 {
            return Ok(none);
        }
        let tail = join_rows(rows_slice(rows, i + 1, i + 8)?, 1);
        let index = esc(wreg);
        let address = re_m(&format!(
            r"^lui (\$\w+), %hi\(({IDENT})\)\naddu \1, \1, {index}\n(?:j [^\n]+\n)?(lw|sw) \$\w+, %lo\(\2\)\(\1\)$"
        ))
        .search(&tail, 0);
        let Some(address) = address else { return Ok(none) };
        if group(&tail, &address, 1) == wreg {
            return Ok(none);
        }
        let prefix = splitlines(slice(&tail, 0, address[0].unwrap()));
        let ok_line = re(&format!(r"(?:lui \$\w+, %hi\({IDENT}\)|addiu \$\w+, \$\w+, %lo\({IDENT}\))\Z"));
        let same = re(&format!(r"\w+ {index},"));
        if prefix.len() > 2 || prefix.iter().any(|l| ok_line.match_at(l, 0).is_none() || same.match_at(l, 0).is_some()) {
            return Ok(none);
        }
        *sites.entry((group(&tail, &address, 2).to_vec(), st(group(&tail, &address, 3)))).or_insert(0) += 1;
    }
    Ok(sites)
}

fn word_array_offsets(part: &View, header: &[char], rows: &[Row], changed: &[i64]) -> Result<Option<Text>, Ni> {
    if !(2..=8).contains(&changed.len()) {
        return Ok(None);
    }
    let sites = scale_sites(rows, changed)?;
    if sites.is_empty() {
        return Ok(None);
    }
    let source = &part.source;
    let context = blank(header);
    let mut hits: BTreeMap<(Text, String), i64> = BTreeMap::new();
    let mut changes: Vec<Edit> = vec![];
    let pointer = re(&format!(r"\*\(&({IDENT})\s*\+\s*"));
    let clean = &part.clean;
    for hit in finditer(&pointer, clean, part.opening + 1, part.end) {
        let symbol = group(clean, &hit, 1).to_vec();
        if !sites.contains_key(&(symbol.clone(), "lw".into())) && !sites.contains_key(&(symbol.clone(), "sw".into())) {
            continue;
        }
        let Some(end) = close_paren(clean, hit[0].unwrap() + 1).filter(|&e| e != 0) else { return Ok(None) };
        if end > part.end {
            return Ok(None);
        }
        let index = slice(clean, hit[1].unwrap(), end - 1);
        let sym = esc(&symbol);
        if strip(index).is_empty()
            || full(r"[\w\s&+*(),]+", index).is_none()
            || split_args(index).len() != 1
            || has(&format!(r"\b{sym}\b"), &context)
            || !has(&format!(r"(?m)^[ \t]*extern M2C_UNK {sym};"), slice(clean, 0, part.opening))
        {
            return Ok(None);
        }
        let after = slice(clean, end, part.end);
        let assignment = re(&format!(r"\s*=(?!=)\s*((?&){IDENT})?")).match_at(after, 0);
        *hits.entry((symbol.clone(), if assignment.is_some() { "sw" } else { "lw" }.to_string())).or_insert(0) += 1;
        changes.push((hit[0].unwrap(), hit[1].unwrap(), cs(&format!("*(u32 *)((u8 *)&{} + ", st(&symbol)))));
        if let Some(a) = &assignment {
            if a[2].is_some() {
                let at = end + a[2].unwrap();
                changes.push((at, at, cs("(u32)")));
            }
        }
    }
    Ok(if hits == sites { Some(edit(source, &changes)) } else { None })
}

fn two_byte_sums(part: &View, header: &[char], rows: &[Row], changed: &[i64]) -> Result<Option<Text>, Ni> {
    if changed.len() != 6 || (0..6).any(|k| changed[k] != changed[0] + k as i64) {
        return Ok(None);
    }
    let first = changed[0];
    let byte_shift = format!(r"lui (\$\w+), %hi\(({IDENT})\)\nlbu \1, %lo\(\2\)\(\1\)\nsll \1, \1, ({NUMBER})");
    // per shifted pair: (reg, symbol, shift) for the wanted and the drafted side
    let mut shifts: Vec<[(Text, Text, Text); 2]> = vec![];
    for i in [first, first + 3] {
        let slice_rows = rows_slice(rows, i, i + 3)?;
        let mut pair: Vec<(Text, Text, Text)> = vec![];
        for side in [1, 2] {
            let t = join_rows(slice_rows, side);
            match full(&byte_shift, &t) {
                Some(m) => pair.push((group(&t, &m, 1).to_vec(), group(&t, &m, 2).to_vec(), group(&t, &m, 3).to_vec())),
                None => {
                    // `all(pair)` is evaluated after both sides are matched
                    return Ok(None);
                }
            }
        }
        if pair[0].0 != pair[1].0 {
            return Ok(None);
        }
        shifts.push([pair[0].clone(), pair[1].clone()]);
    }
    let [left, wrong_left] = &shifts[0];
    let [right, wrong_right] = &shifts[1];
    if left.1 != wrong_right.1 || right.1 != wrong_left.1 || left.1 == right.1 || left.0 == right.0 {
        return Ok(None);
    }
    if int(&wrong_left.2)? != int(&right.2)? + 2 || int(&wrong_right.2)? != int(&left.2)? + 2 {
        return Ok(None);
    }
    let (a, b) = (esc(&left.0), esc(&right.0));
    let joined = join_rows(rows_slice(rows, first + 6, first + 11)?, 1);
    let setup = full(
        &format!(r"lui (\$\w+), %hi\(({IDENT})\)\naddiu \1, \1, %lo\(\2\)\naddu {b}, {b}, \1\naddu {a}, {a}, {b}\nsw {a}, ({NUMBER})\(\$\w+\)"),
        &joined,
    );
    let Some(setup) = setup else { return Ok(None) };
    let base = group(&joined, &setup, 2).to_vec();
    let (outer, inner) = (&left.1, &right.1);
    let cleaned_header = blank(header);
    let prefix = slice(&part.clean, 0, part.opening);
    let declared = |ctype: &str, symbol: &[char]| has(&format!(r"(?m)^[ \t]*extern {ctype} {};", st(symbol)), prefix);
    if base == *outer
        || base == *inner
        || has(&format!(r"\b{}\b", st(&base)), &cleaned_header)
        || !(declared("M2C_UNK", &base) && declared("u8", outer) && declared("u8", inner))
    {
        return Ok(None);
    }
    let (outer_s, inner_s, base_s) = (st(outer), st(inner), st(&base));
    let pattern = re(&format!(
        r"M2C_FIELD\({IDENT}, void \*\*, ({NUMBER})\) = \(void \*\) \((\(({outer_s} << ({NUMBER}))\) \+ \(\(({inner_s} << ({NUMBER}))\) \+ &{base_s}\))\);"
    ));
    let matches = finditer(&pattern, &part.clean, part.opening + 1, part.end);
    if matches.len() != 1 {
        return Ok(None);
    }
    let m = &matches[0];
    let clean = &part.clean;
    if int(group(clean, m, 4))? != int(&left.2)? || int(group(clean, m, 6))? != int(&right.2)? || int(group(clean, m, 1))? != int(group(&joined, &setup, 3))? {
        return Ok(None);
    }
    let (s, e) = span(m, 2);
    let mut replacement = cs("(");
    replacement.extend_from_slice(group(clean, m, 5));
    replacement.extend(cs(") + (("));
    replacement.extend_from_slice(group(clean, m, 3));
    replacement.extend(cs(&format!(") + (u8 *)&{base_s})")));
    Ok(Some(edit(&part.source, &[(s, e, replacement)])))
}

/// `variants(source, name, header, rows, changed)`: `rows` are `(index, target line, draft line)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], changed: &[i64]) -> Option<Vec<(Text, Text)>> {
    if !(2..=8).contains(&changed.len()) || !has(r"extern M2C_UNK ", source) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let found = word_array_offsets(&part, header, rows, changed).ok()?;
    if let Some(c) = found.filter(|c| !c.is_empty()) {
        return Some(vec![(cs("relocated_word_array_offsets"), c)]);
    }
    let found = two_byte_sums(&part, header, rows, changed).ok()?;
    if let Some(c) = found.filter(|c| !c.is_empty()) {
        return Some(vec![(cs("relocated_two_byte_sum"), c)]);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{int, items, list, s, text, tuple};
    match name {
        "measured_relocated_indices.variants" => {
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[1]), text(p[2]))
                })
                .collect();
            let changed: Vec<i64> = items(a[4]).iter().map(|c| int(c) as i64).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &changed) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
