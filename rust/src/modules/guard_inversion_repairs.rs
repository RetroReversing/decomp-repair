//! guard_inversion_repairs.py: an early-return guard as the `if` around the function's work that it was.
//! Public: `variants`, `byte_toggle_applies`, `rewrite_byte_toggle`, `measured_null_return_variants`. `None` (`ni`) only where the
//! Python raises (a number beyond `i128`, or `abi_register_names` handing back).
use super::csource::{blank, find, splitlines_keep, strip};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{close, close_paren, finditer, group, negate, re, re_m, slice, slice_from, span};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "guard_inversion";

fn txt(t: &[char]) -> String { t.iter().collect() }
fn has(t: &[char], n: &str) -> bool { t.windows(n.chars().count()).any(|w| w.iter().copied().eq(n.chars())) }
fn count(t: &[char], c: char) -> usize { t.iter().filter(|x| **x == c).count() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let lim = sp.1.min(clean.len());
    let opening = if sp.0 <= lim { clean[sp.0..lim].iter().position(|c| *c == '{').map(|p| p + sp.0) } else { None };
    let end = opening.and_then(|o| close(&clean, o, '{', '}')).filter(|e| *e != 0);
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let Some(fin) = re_m(r"^[ \t]*return\b[^;]*;[ \t]*\n[ \t]*\}\s*\Z").search(slice(&clean, opening, end), 0) else { return Some(vec![]) };
    let final_at = opening + fin[0].unwrap();
    let guard_re = re_m(r"^([ \t]+)if\s*\(");
    let arm_re = re(r"\s*(?:\{\s*)?return\b([^;]*);(?:\s*\})?[ \t]*\n");
    let label_re = re_m(r"^\s*[A-Za-z_]\w*:");
    let mut result: Vec<(String, Text)> = vec![];
    for guard in finditer(&guard_re, &clean, opening + 1, final_at) {
        let (gs, ge) = span(&guard, 0);
        let before = slice(&clean, opening + 1, gs);
        if count(before, '{') != count(before, '}') { continue; }
        let cond_open = ge - 1;
        let Some(cond_close) = close_paren(&clean, cond_open) else { continue };
        let window = slice(&clean, cond_close, final_at);
        let Some(arm) = arm_re.match_at(window, 0) else { continue };
        let arm_end = arm[1].unwrap();
        let armtext = slice(&clean, cond_close, cond_close + arm_end);
        if count(armtext, '{') != count(armtext, '}') { continue; }
        let rest_start = cond_close + arm_end;
        let rest = slice(source, rest_start, final_at);
        if rest.iter().all(|c| py_isspace(*c)) || label_re.search(slice(&clean, rest_start, final_at), 0).is_some() { continue; }
        let condition = strip(slice(source, cond_open + 1, cond_close - 1));
        let inverse: Text = match negate(condition) {
            Some(n) if !n.is_empty() => n,
            _ => { let mut t = cs("!("); t.extend_from_slice(condition); t.push(')'); t }
        };
        let indent = group(&clean, &guard, 1).to_vec();
        let last_line_end = clean[final_at..].iter().position(|c| *c == '\n')? + final_at + 1;
        let moved = slice(source, rest_start, last_line_end);
        let mut body: Text = vec![];
        for line in splitlines_keep(moved) {
            if line.iter().any(|c| !py_isspace(*c)) { body.extend(cs("    ")); }
            body.extend_from_slice(line);
        }
        let value = slice(source, cond_close + arm[2].unwrap(), cond_close + arm[3].unwrap());
        let mut text: Text = source[..gs].to_vec();
        text.extend_from_slice(&indent);
        text.extend(cs("if ("));
        text.extend_from_slice(&inverse);
        text.extend(cs(") {\n"));
        text.extend(body);
        text.extend_from_slice(&indent);
        text.extend(cs("}\n"));
        text.extend_from_slice(&indent);
        text.extend(cs("return"));
        text.extend_from_slice(value);
        text.extend(cs(";\n"));
        text.extend_from_slice(slice_from(source, last_line_end));
        result.push((FAMILY.to_string(), text));
        if result.len() >= 2 { break; }
    }
    Some(result)
}

/// `_toggle_target(asm)`: `(offset, bit, clear)`; the outer `None` is `ni`.
fn toggle_target(asm: &[char]) -> Option<Option<(i128, i128, i128)>> {
    if !has(asm, "beql") || !has(asm, "lbu") || !has(asm, "sb") { return Some(None); }
    let mut text: Text = vec![];
    for (i, line) in lines_of(asm)?.iter().enumerate() {
        if i > 0 { text.push('\n'); }
        text.extend(line.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' '));
    }
    let pattern = re_m(&format!(
        r"^lbu (?P<value>\$\w+), (?P<offset>{NUMBER})?\((?P<base>\$\w+)\)\nandi (?P<result>\$\w+), (?P=value), (?P<bit>{NUMBER})\nbeql (?P=result), \$zero, (?P<merge>\.L\w+)\nori (?P=result), (?P=value), (?P<set>{NUMBER})\nandi (?P=result), (?P=value), (?P<clear>{NUMBER})\n(?P=merge):\nsb (?P=result), (?(offset)(?P=offset))\((?P=base)\)$"
    ));
    let mut evidence = vec![];
    for hit in finditer(&pattern, &text, 0, text.len()) {
        // value1 offset2 base3 result4 bit5 merge6 set7 clear8
        let bit = integer(group(&text, &hit, 5))?;
        let set_bit = integer(group(&text, &hit, 7))?;
        let clear = integer(group(&text, &hit, 8))?;
        let distinct = {
            let mut v = vec![group(&text, &hit, 3), group(&text, &hit, 1), group(&text, &hit, 4)];
            v.sort();
            v.dedup();
            v.len() == 3
        };
        if 0 < bit && bit < 256 && bit & (bit - 1) == 0 && bit == set_bit && bit ^ clear == 255 && distinct {
            let offset = if hit[4].is_some() { integer(group(&text, &hit, 2))? } else { 0 };
            evidence.push((offset, bit, clear));
        }
    }
    Some(if evidence.len() == 1 { Some(evidence[0]) } else { None })
}

/// `byte_toggle_applies(asm)`.
pub fn byte_toggle_applies(asm: &[char]) -> Option<bool> {
    Some(toggle_target(asm)?.is_some())
}

/// `rewrite_byte_toggle(source, name, asm, header='')`: orient the bit update so the set path uses the target's likely delay
/// slot. The outer `None` is `ni`.
pub fn rewrite_byte_toggle(source: &[char], name: &[char], asm: &[char]) -> Option<Option<Text>> {
    if !has(source, "M2C_FIELD") { return Some(None); }
    let Some(evidence) = toggle_target(asm)? else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let field = format!(r"M2C_FIELD\((?P<base>{IDENT}), u8 \*, (?P<offset>{NUMBER})\)");
    let pattern = re(&format!(
        r"(?P<value>{IDENT})\s*=\s*{field};\s*if\s*\((?P<condition>!\(\s*(?P=value)\s*&\s*(?P<bit>{NUMBER})\s*\))\)\s*\{{\s*(?P<set>(?P<result>{IDENT})\s*=\s*(?P=value)\s*\|\s*(?P<set_bit>{NUMBER});)\s*\}}\s*else\s*\{{\s*(?P<clear>(?P=result)\s*=\s*(?P=value)\s*&\s*(?P<mask>{NUMBER});)\s*\}}\s*M2C_FIELD\((?P=base), u8 \*, (?P=offset)\)\s*=\s*(?P=result);"
    ));
    let clean = &part.clean;
    // value1 base2 offset3 condition4 bit5 set6 result7 set_bit8 clear9 mask10
    let mut matches: Vec<Vec<Option<usize>>> = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (offset, bit, mask) = (integer(group(clean, &hit, 3))?, integer(group(clean, &hit, 5))?, integer(group(clean, &hit, 10))?);
        let distinct = {
            let mut v = vec![group(clean, &hit, 2), group(clean, &hit, 1), group(clean, &hit, 7)];
            v.sort();
            v.dedup();
            v.len() == 3
        };
        if (offset, bit, mask) != evidence || integer(group(clean, &hit, 8))? != evidence.1 || !distinct { continue; }
        let body = part.body();
        let declared = |k: usize| re(&format!(r"\bu8\s+{}\s*;", txt(group(clean, &hit, k)))).search(body, 0).is_some();
        if !declared(1) || !declared(7) { continue; }
        matches.push(hit);
    }
    if matches.len() != 1 { return Some(None); }
    let hit = &matches[0];
    let (cs_, ce) = span(hit, 4);
    let (ss, se) = span(hit, 6);
    let (ks, ke) = span(hit, 9);
    let mut cond: Text = group(clean, hit, 1).to_vec();
    cond.extend(cs(" & "));
    cond.extend_from_slice(group(clean, hit, 5));
    Some(Some(edit(source, &[(cs_, ce, cond), (ss, se, source[ks..ke].to_vec()), (ks, ke, source[ss..se].to_vec())])))
}

/// `measured_null_return_variants(source, name, rows)`: `rows` as `(_, target, candidate)` texts.
pub fn measured_null_return_variants(source: &[char], name: &[char], rows: &[(Text, Text)]) -> Option<Vec<(String, Text)>> {
    let side = |pick: fn(&(Text, Text)) -> &Text| -> Text {
        let mut out: Text = vec![];
        let mut first = true;
        for row in rows {
            let t = pick(row);
            if t.is_empty() { continue; }
            if !first { out.push('\n'); }
            first = false;
            out.extend(t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' '));
        }
        out
    };
    let (target, candidate) = (side(|r| &r.0), side(|r| &r.1));
    let target_guard = re(r"\bbnez \$v0, [^\n]+\nnop\nj [^\n]+\n(?:move \$v0, \$zero|addu \$v0, \$zero, \$zero)");
    let candidate_guard = re(r"\bbeql \$v0, \$zero, [^\n]+\n(?:move \$v0, \$zero|addu \$v0, \$zero, \$zero)");
    if target_guard.search(&target, 0).is_none() || candidate_guard.search(&candidate, 0).is_none() { return Some(vec![]); }
    variants(source, name)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let enc = |v: Vec<(String, Text)>| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "guard_inversion_repairs.variants" => variants(&text(a[0]), &text(a[1])).map(enc),
        "guard_inversion_repairs.byte_toggle_applies" => byte_toggle_applies(&text(a[0])).map(b),
        "guard_inversion_repairs.rewrite_byte_toggle" => {
            let _ = a.get(3);
            rewrite_byte_toggle(&text(a[0]), &text(a[1]), &text(a[2])).map(|r| opt(r, |t| s(&t)))
        }
        "guard_inversion_repairs.measured_null_return_variants" => {
            let rows: Vec<(Text, Text)> = items(a[2]).iter().map(|r| { let it = items(r); (text(it[1]), text(it[2])) }).collect();
            measured_null_return_variants(&text(a[0]), &text(a[1]), &rows).map(enc)
        }
        _ => None,
    }
}
