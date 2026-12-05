//! observed_arithmetic_repairs.py: arithmetic lifetime and conversion patterns selected by measured machine code.
//! Complete; `None` (`ni`) only where `integer()` of a literal does not fit an `i128` (keep the Python).
use super::call_lifetime_repairs::block_path;
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, integer, locals_for, plain_repair_view, refs, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, span};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const SQUARES: &str = "staged_squared_terms";
const DOUBLE: &str = "double_unsigned_conversion";
const DIVISIONS: &str = "separated_unsigned_divisions";
const MINMAX: &str = "in_place_minmax";
const UNSIGNED: &str = r"(?:u32|unsigned(?:\s+int)?)";
const SIGNED: &str = r"(?:s32|int|signed(?:\s+int)?)";
const DECIMAL: &str = r"(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]{1,3})?";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn bad_prefix(clean: &[char], from: usize, to: usize) -> bool {
    match rstrip(slice(clean, from, to)).last() {
        Some(c) => !";{}".contains(*c),
        None => false,
    }
}

/// `Decimal(text) == 2147483648` for a `_DECIMAL` literal.
fn is_two_pow_31(text: &[char]) -> bool {
    let s = st(text);
    let (mant, exp) = match s.find(['e', 'E']) {
        Some(p) => (&s[..p], s[p + 1..].parse::<i64>().unwrap()),
        None => (&s[..], 0),
    };
    let (int_part, frac) = match mant.find('.') {
        Some(p) => (&mant[..p], &mant[p + 1..]),
        None => (mant, ""),
    };
    let mut exp = exp - frac.len() as i64;
    let digits = format!("{int_part}{frac}");
    let mut digits = digits.trim_start_matches('0').to_string();
    if digits.is_empty() {
        return false;
    }
    while digits.ends_with('0') {
        digits.pop();
        exp += 1;
    }
    digits == "2147483648" && exp == 0
}

fn compact(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

/// `squared_terms(source, name, header)`.
pub fn squared_terms(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = plain_repair_view(source, name, header) else { return vec![] };
    let clean = &part.clean;
    let decl = re(&format!(r"\b(float|double|f32|f64)\s+({IDENT})\s*(?=[;=])"));
    let mut types: BTreeMap<Text, Text> = BTreeMap::new();
    for m in finditer(&decl, clean, part.opening + 1, part.end.saturating_sub(1)) {
        if block_path(&part, m[0].unwrap()) == vec![part.opening] {
            types.insert(group(clean, &m, 2).to_vec(), group(clean, &m, 1).to_vec());
        }
    }
    let product = re(&format!(r"({IDENT})\s*\*\s*\1"));
    let stmt = re(&format!(
        r"(?:return\s+|{IDENT}\s*\(\s*)({IDENT}\s*\*\s*{IDENT}(?:\s*\+\s*{IDENT}\s*\*\s*{IDENT}){{1,3}})\s*\)?\s*;"
    ));
    for hit in finditer(&stmt, clean, part.opening + 1, part.end.saturating_sub(1)) {
        if bad_prefix(clean, part.opening + 1, hit[0].unwrap()) {
            continue;
        }
        let (start, stop) = span(&hit, 1);
        let region = slice(clean, start, stop);
        let terms = product.find_all(region);
        let pluses = region.iter().filter(|&&c| c == '+').count();
        if terms.len() != 1 + pluses {
            continue;
        }
        let names: Vec<Text> = terms.iter().map(|t| group(region, t, 1).to_vec()).collect();
        let distinct: BTreeSet<&Text> = names.iter().collect();
        if distinct.len() != names.len() || names.iter().any(|n| !types.contains_key(n)) {
            continue;
        }
        let kinds: BTreeSet<&Text> = names.iter().map(|n| &types[n]).collect();
        if kinds.len() != 1 {
            continue;
        }
        let mut result = vec![];
        for count in 1..terms.len() {
            let selected = &terms[..count];
            let taken: BTreeSet<&Text> = names[..count].iter().collect();
            let after = slice(clean, hit[1].unwrap(), part.end);
            if taken.iter().any(|n| {
                re(&format!(r"\b{}\b", esc(n))).search(after, 0).is_some() || re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{}\b", esc(n))).search(part.body(), 0).is_some()
            }) {
                break;
            }
            if block_path(&part, hit[0].unwrap()) != vec![part.opening] {
                continue;
            }
            let prefix: Vec<String> = names[..count].iter().map(|n| format!("{0} = {0} * {0};", st(n))).collect();
            let mut changes: Vec<(usize, usize, Text)> = vec![(hit[0].unwrap(), hit[0].unwrap(), cs(&format!("{} ", prefix.join(" "))))];
            for (t, n) in selected.iter().zip(&names) {
                changes.push((start + t[0].unwrap(), start + t[1].unwrap(), n.clone()));
            }
            result.push((SQUARES.to_string(), edit(source, &changes)));
        }
        if !result.is_empty() {
            return result;
        }
    }
    vec![]
}

/// `double_unsigned(source, name, header)`.
pub fn double_unsigned(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = plain_repair_view(source, name, header) else { return vec![] };
    let clean = &part.clean;
    let lvalue = format!(r"{IDENT}(?:\s*->\s*{IDENT})?");
    let condition = format!(r"if\s*\(\s*({IDENT})\s*(>=|<)\s*({DECIMAL})\s*\)\s*");
    let arm = format!(r"\{{\s*({lvalue})\s*=(?!=)\s*([^;{{}}]+);\s*\}}");
    let pair = re(&format!(r"{condition}{arm}\s*else\s*{arm}"));
    let mut result = vec![];
    for hit in finditer(&pair, clean, part.opening + 1, part.end.saturating_sub(1)) {
        let bound = group(clean, &hit, 3);
        let value = group(clean, &hit, 1);
        if bound.len() > 32 || !is_two_pow_31(bound) {
            continue;
        }
        if re(&format!(r"\b(?:f64|double)\s+{}\b", esc(value))).search(slice(clean, 0, hit[0].unwrap()), 0).is_none() {
            continue;
        }
        if compact(group(clean, &hit, 4)) != compact(group(clean, &hit, 6)) {
            continue;
        }
        let (high, low) = if group(clean, &hit, 2) == cs(">=").as_slice() { (group(clean, &hit, 5), group(clean, &hit, 7)) } else { (group(clean, &hit, 7), group(clean, &hit, 5)) };
        if fullmatch(&[&cs(&format!(r"\s*\(\s*{SIGNED}\s*\)\s*{}\s*", esc(value)))], 0, low).is_none() {
            continue;
        }
        let high_pattern = format!(r"\s*\(*\s*\(\s*{SIGNED}\s*\)\s*\(\s*{}\s*-\s*({DECIMAL})\s*\)\s*\)?\s*\|\s*0[xX]80000000[uU]?\s*\)*\s*", esc(value));
        let Some(hv) = fullmatch(&[&cs(&high_pattern)], 0, high) else { continue };
        let hvt = group(high, &hv, 1);
        if hvt.len() > 32 || !is_two_pow_31(hvt) {
            continue;
        }
        let repl = cs(&format!("{} = (u32){};", st(group(clean, &hit, 4)), st(value)));
        result.push((DOUBLE.to_string(), edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), repl)])));
        if result.len() == 2 {
            break;
        }
    }
    result
}

/// `separated_divisions(source, name, header, divisors)`. `None`: a divisor literal does not fit an `i128`.
pub fn separated_divisions(source: &[char], name: &[char], header: &[char], divisors: &[(i128, i128)]) -> Option<Vec<(String, Text)>> {
    let Some(part) = plain_repair_view(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    let quotients = re(&format!(r"({IDENT})\s*=(?!=)\s*(({IDENT})(?:\s*\*\s*(?:{IDENT}|{NUMBER}))?)\s*/\s*({NUMBER})\s*;"));
    let unsigned = format!("^{UNSIGNED}$");
    let mut typed: BTreeSet<Text> = BTreeSet::new();
    for d in locals_for(&part) {
        if fullmatch(&[&cs(UNSIGNED)], 0, d.type_(&part)).is_some() {
            typed.insert(d.name(&part).to_vec());
        }
    }
    let _ = unsigned;
    let sig_from = clean[..part.opening].iter().rposition(|c| ";{}".contains(*c)).map_or(0, |p| p + 1);
    let signature = &clean[sig_from..part.opening];
    // the Python pattern begins with a literal backspace character (a `\b` typed inside a non-raw prefix), so in practice it
    // never matches; kept as written
    for m in re(&format!("\u{8}{UNSIGNED}\\s+({IDENT})\\s*(?=[,)])")).find_all(signature) {
        typed.insert(group(signature, &m, 1).to_vec());
    }
    let mut result = vec![];
    for hit in finditer(&quotients, clean, part.opening + 1, part.end.saturating_sub(1)) {
        if bad_prefix(clean, part.opening + 1, hit[0].unwrap()) {
            continue;
        }
        if !typed.contains(group(clean, &hit, 3)) {
            continue;
        }
        let divisor = integer(group(clean, &hit, 4))?;
        for &(first, second) in divisors {
            if first * second != divisor {
                continue;
            }
            let temp = fresh(source, header, "repair_quotient");
            let replacement = cs(&format!(
                "{{ unsigned {temp} = {} / {first}U; {} = {temp} / {second}U; }}",
                st(group(clean, &hit, 2)),
                st(group(clean, &hit, 1))
            ));
            result.push((DIVISIONS.to_string(), edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), replacement)])));
            if result.len() == 4 {
                return Some(result);
            }
        }
    }
    Some(result)
}

/// `in_place_minmax(source, name, header)`.
pub fn in_place_minmax(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = plain_repair_view(source, name, header) else { return vec![] };
    let clean = &part.clean;
    let locals: BTreeMap<Text, _> = locals_for(&part).into_iter().map(|d| (d.name(&part).to_vec(), d)).collect();
    let pattern = re(&format!(
        r"(?P<a>{IDENT})\s*=(?!=)\s*(?P<x>{IDENT})\s*-\s*(?P<u>{IDENT})\s*;\s*(?P<b>{IDENT})\s*=(?!=)\s*(?P<y>{IDENT})\s*-\s*(?P<v>{IDENT})\s*;\s*(?P<dest>{IDENT})\s*=(?!=)\s*\(?(?P=a)\s*(?P<op>[<>])\s*(?P=b)\s*\)?\s*\?\s*(?P<yes>{IDENT})\s*:\s*(?P<no>{IDENT})\s*;"
    ));
    for hit in finditer(&pattern, clean, part.opening + 1, part.end.saturating_sub(1)) {
        if bad_prefix(clean, part.opening + 1, hit[0].unwrap()) {
            continue;
        }
        let g = |k: &str| group(clean, &hit, pattern.names[k]).to_vec();
        let (a, b, x, y, u, v) = (g("a"), g("b"), g("x"), g("y"), g("u"), g("v"));
        let (dest, op, yes, no) = (g("dest"), g("op"), g("yes"), g("no"));
        let four: BTreeSet<&Text> = [&a, &b, &x, &y].into_iter().collect();
        let yn: BTreeSet<&Text> = [&yes, &no].into_iter().collect();
        let ab: BTreeSet<&Text> = [&a, &b].into_iter().collect();
        if four.len() != 4 || yn != ab || [&u, &v, &dest].iter().any(|n| four.contains(*n)) {
            continue;
        }
        let here = block_path(&part, hit[0].unwrap());
        if ![&a, &b, &x, &y].iter().all(|n| locals.get(*n).is_some_and(|d| d.end <= hit[0].unwrap() && block_path(&part, d.start) == here)) {
            continue;
        }
        let kinds: BTreeSet<Text> = [&a, &b, &x, &y].iter().map(|n| locals[*n].type_(&part).to_vec()).collect();
        if kinds.len() != 1 {
            continue;
        }
        if [&a, &b, &x, &y].iter().any(|n| refs(&part, &locals[*n]).iter().any(|&(s, _)| s >= hit[1].unwrap())) {
            continue;
        }
        let (yes_m, no_m) = (if yes == a { &x } else { &y }, if no == a { &x } else { &y });
        let update = format!("{} -= {}; {} -= {}; ", st(&x), st(&u), st(&y), st(&v));
        let forms = [
            format!("{0} = ({1} {2} {3}) ? {4} : {5};", st(&dest), st(&x), st(&op), st(&y), st(yes_m), st(no_m)),
            format!("if ({1} {2} {3}) {{ {0} = {4}; }} else {{ {0} = {5}; }}", st(&dest), st(&x), st(&op), st(&y), st(yes_m), st(no_m)),
        ];
        return forms.iter().map(|f| (MINMAX.to_string(), edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&format!("{update}{f}")))]))).collect();
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |r: Vec<(String, Text)>| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "observed_arithmetic_repairs.squared_terms" => Some(out(squared_terms(&text(a[0]), &text(a[1]), &text(a[2])))),
        "observed_arithmetic_repairs.double_unsigned" => Some(out(double_unsigned(&text(a[0]), &text(a[1]), &text(a[2])))),
        "observed_arithmetic_repairs.in_place_minmax" => Some(out(in_place_minmax(&text(a[0]), &text(a[1]), &text(a[2])))),
        "observed_arithmetic_repairs.separated_divisions" => {
            let d: Vec<(i128, i128)> = items(a[3])
                .iter()
                .map(|p| {
                    let q = items(p);
                    (q[0].parse().unwrap(), q[1].parse().unwrap())
                })
                .collect();
            Some(separated_divisions(&text(a[0]), &text(a[1]), &text(a[2]), &d).map_or("ni".to_string(), out))
        }
        _ => None,
    }
}
