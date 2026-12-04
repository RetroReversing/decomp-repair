//! clamp_return_local.py: reuse an ordinary float local for a clamp probe's return and following reload.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, target, candidate]` triples. Complete; a row that is not
//! three strings, a literal Python's `int` rejects (or that overflows an `i128`) is handed back (`None`).
use super::csource::sub;
use super::integer_repair_support::{edit, integer, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "clamp_return_local_reuse";
const LIMIT: usize = 4;
const REG: &str = r"\$\w+";
const LITERAL: &str = r"\d+\.\d+[fF]";

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

/// `_witnesses(rows)`: `(callee, offset, bits)`; `None` where Python raises.
fn witnesses(rows: &[[Text; 3]]) -> Option<BTreeSet<(Text, i128, i128)>> {
    let targets: Vec<(usize, &Text, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[0], &r[1])).collect();
    let mut out = BTreeSet::new();
    let (load_p, hi_p, lo_p) = (format!(r"lwc1 \$f0, ({NUMBER})\(({REG})\)"), format!(r"lui \$at, ({NUMBER})"), format!(r"ori \$at, \$at, ({NUMBER})"));
    let call_p = format!(r"jal ({IDENT})");
    let n = targets.len();
    for i in 2..n.saturating_sub(5) {
        let (index, mark, line) = targets[i];
        let Some(load) = full(&load_p, line) else { continue };
        let (l1, l2) = (group(line, &load, 1), group(line, &load, 2));
        let mut want = cs("sw $zero, ");
        want.extend_from_slice(l1);
        want.push('(');
        want.extend_from_slice(l2);
        want.push(')');
        if *mark == cs(" ") || *targets[i - 1].2 != want { continue; }
        if !targets[i - 2].2.starts_with(&cs("bc1tl ")) { continue; }
        let [hi, lo, mv, delay, compare] = [targets[i + 1].2, targets[i + 2].2, targets[i + 3].2, targets[i + 4].2, targets[i + 5].2];
        let (Some(upper), Some(lower)) = (full(&hi_p, hi), full(&lo_p, lo)) else { continue };
        if *mv != cs("mtc1 $at, $f2") || *delay != cs("nop") || *compare != cs("c.lt.s $f0, $f2") { continue; }
        let mut need1 = cs("lwc1 $f2, ");
        need1.extend_from_slice(l1);
        need1.push('(');
        need1.extend_from_slice(l2);
        need1.push(')');
        let stop = (targets[i + 5].0 + 1).min(rows.len());
        let prior: Vec<&Text> = if index < stop { rows[index..stop].iter().map(|r| &r[2]).collect() } else { vec![] };
        if ![need1, cs("mtc1 $at, $f0"), cs("c.lt.s $f2, $f0")].iter().all(|w| prior.iter().any(|p| *p == w)) { continue; }
        let before: Vec<&Text> = targets[i.saturating_sub(14).max(0)..i - 2].iter().map(|t| t.2).collect();
        let caller = before.iter().rev().find_map(|op| full(&call_p, op).map(|m| group(op, &m, 1).to_vec()));
        if caller.is_some() && before.iter().any(|op| **op == cs("c.lt.s $f0, $f2")) {
            let (u, l) = (integer(group(hi, &upper, 1))?, integer(group(lo, &lower, 1))?);
            if !(0..1i128 << 100).contains(&u) { return None; }
            out.insert((caller.unwrap(), integer(l1)?, (u << 16) | l));
        }
    }
    Some(out)
}

/// `_field(expression, prefix)`: outer `None` where Python raises; inner `None` for no field.
pub fn field(expression: &[char], prefix: &[char]) -> Option<Option<(Text, i128)>> {
    let ws = re(r"\s+");
    let compact = sub(&ws, expression, &[]);
    if let Some(f) = full(&format!(r"\*\(\(f32\*\)\(\(\(char\*\)({IDENT})\)\+({NUMBER})\)\)"), &compact) {
        return Some(Some((group(&compact, &f, 1).to_vec(), integer(group(&compact, &f, 2))?)));
    }
    let Some(call) = full(&format!(r"\*({IDENT})\(({IDENT})\)"), &compact) else { return Some(None) };
    let helper = re(&format!(
        r"\b(?:inline\s+static|static\s+inline)\s+f32\s*\*\s*{}\(\s*void\s*\*\s*({IDENT})\s*\)\s*\{{\s*return\s+\(f32\s*\*\)\s*\(\(\(char\s*\*\)\s*\1\)\s*\+\s*({NUMBER})\)\s*;\s*\}}",
        group(&compact, &call, 1).iter().collect::<String>()
    ));
    let defs = helper.find_all(prefix);
    if defs.len() != 1 { return Some(None); }
    Some(Some((group(&compact, &call, 2).to_vec(), integer(group(prefix, &defs[0], 2))?)))
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let witness = witnesses(rows)?;
    let vis = if witness.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\bvolatile\b[^;\n]*\bf32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let floats = typed_locals(&part, r"(?:f32|float)");
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let src = re_m(&format!(
        r"^([ \t]*)if\s*\(\s*\(\s*{IDENT}\s*&\s*{IDENT}\s*\)\s*&&\s*\(\s*(({IDENT})\(\s*{IDENT}\s*\))\s*<\s*{LITERAL}\s*\)\s*\)\s*\{{\s*(\*[^;={{}}\n]+?)\s*=\s*0\.0[fF]\s*;\s*\}}\s*({IDENT})\s*=\s*(\*[^;{{}}\n]+?)\s*;\s*{IDENT}\s*=\s*-({LITERAL})\s*;"
    ));
    let prefix = &part.clean[..part.opening];
    let mut sites: Vec<Edit> = vec![];
    for m in finditer(&src, &part.clean, part.opening + 1, part.end) {
        let g = |k: usize| group(&part.clean, &m, k);
        let (loc, callee) = (g(5), g(3));
        let start = m[0].unwrap();
        let Some(decl) = local(&floats, loc) else { continue };
        if !in_scope(&part, decl.1, start) || escaped(part.body(), loc) { continue }
        let ce: String = callee.iter().collect();
        if re(&format!(r"\bf32\s+{ce}\(\s*f32\s*\)")).search(&context, 0).is_none() { continue; }
        let Some(read) = field(g(6), prefix)? else { continue };
        if read.0 == loc { continue; }
        if Some(&read) != field(g(4), prefix)?.as_ref() { continue; }
        let bound = g(7);
        let value: f64 = bound[..bound.len() - 1].iter().collect::<String>().parse().ok()?;
        let f = value as f32;
        if f.is_infinite() { continue; }
        let bits = (-f).to_bits() as i128;
        if !witness.contains(&(callee.to_vec(), read.1, bits)) { continue; }
        let before = rstrip(slice(&part.clean, part.opening + 1, start));
        if before.last().is_some_and(|c| !";{}:".contains(*c)) { continue; }
        let text = slice(source, start, m[1].unwrap());
        if re(r"/[*/]|#").search(text, 0).is_some() { continue; }
        if re(IDENT).find_all(text).iter().any(|k| macros.contains(&text[k[0].unwrap()..k[1].unwrap()])) { continue; }
        let (ls, fs): (String, String) = (loc.iter().collect(), read.0.iter().collect());
        if re(&format!(r"\b(?:volatile|_Atomic)\b[^;{{}}\n]*\b(?:{ls}|{fs})\b")).search(&context, 0).is_some() { continue; }
        let cs_ = span(&m, 2);
        let mut rep = cs("(");
        rep.extend_from_slice(loc);
        rep.extend(cs(" = "));
        rep.extend_from_slice(&source[cs_.0..cs_.1]);
        rep.push(')');
        sites.push((cs_.0, cs_.1, rep));
    }
    sites.truncate(LIMIT);
    let mut groups: Vec<Vec<Edit>> = vec![];
    if sites.len() > 1 {
        groups.push(sites.clone());
        groups.extend(sites.iter().map(|s| vec![s.clone()]));
    } else {
        groups.push(sites.clone());
    }
    Some(groups.iter().filter(|g| !g.is_empty()).map(|g| (FAMILY.to_string(), edit(source, g))).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "clamp_return_local.variants" => {
            if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") || !a[2].starts_with('[') { return Some("ni".into()); }
            let header = if a.len() == 4 { text(a[3]) } else { vec![] };
            let mut rows: Vec<[Text; 3]> = vec![];
            for item in items(a[2]) {
                if !item.starts_with('[') { return Some("ni".into()); }
                let parts = items(item);
                if parts.len() != 3 || parts.iter().any(|p| p.starts_with('[')) { return Some("ni".into()); }
                rows.push([text(parts[0]), text(parts[1]), text(parts[2])]);
            }
            Some(match variants(&text(a[0]), &text(a[1]), &rows, &header) {
                Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
