//! balanced_sign_field_clamp.py: pair a typed sign-field read with the missing slot in a later clamp.
//! Public: [`variants`]`(source, name, rows, header, max_bytes)`, `rows` being `[marker, left, right]` triples. Complete; a row
//! that is not three strings, a literal Python's `int` rejects (or beyond `i128`), and a function nested too deeply for the flow
//! analysis are handed back (`None`, `ni`). [`rows_of`] decodes the rows argument for sibling ports in this batch.
use super::balanced_clamp_predicates::{clamp_edit, clamp_sites, clamp_sources, source_within_limit};
use super::clamp_return_local::field;
use super::compiler_phase_repairs::fresh;
use super::csource::sub;
use super::integer_repair_support::{edit, integer, IDENT, NUMBER};
use super::operand_lifetime_repairs::{local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const FAMILY: &str = "balanced_sign_field_clamp";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

type Site = (usize, Text, i128, i128, i128);

/// `_sign_sites(rows, target)`; `None` where Python raises.
fn sign_sites(rows: &[[Text; 3]], target: &[(usize, &Text)]) -> Option<Vec<Site>> {
    let axis_p = format!(r"lwc1 ({SAVED}), ({NUMBER})\(\$\w+\)");
    let pointer_p = format!(r"lw (\$\w+), ({NUMBER})\(\$\w+\)");
    let sign_p = format!(r"lwc1 \$f4, ({NUMBER})\((\$\w+)\)");
    let global_p = format!(r"lui \$at, %hi\(({IDENT})\)");
    let mut out = vec![];
    for index in 0..target.len().saturating_sub(12) {
        let window: Vec<&Text> = target[index..index + 13].iter().map(|t| t.1).collect();
        let (Some(axis), Some(pointer)) = (full(&axis_p, window[0]), full(&pointer_p, window[1])) else { continue };
        let (Some(symbol), Some(sign)) = (full(&global_p, window[2]), full(&sign_p, window[4])) else { continue };
        if group(window[1], &pointer, 1) != group(window[4], &sign, 2) {
            continue;
        }
        let sym = st(group(window[2], &symbol, 1));
        let load = cs(&format!("lwc1 $f0, %lo({sym})($at)"));
        let store = cs(&format!("swc1 $f0, %lo({sym})($at)"));
        let subtract = cs(&format!("sub.s $f0, $f0, {}", st(group(window[0], &axis, 1))));
        let middle = [subtract.clone(), cs("mtc1 $zero, $f2"), cs("nop"), cs("c.le.s $f4, $f2"), window[2].clone(), store.clone()];
        if *window[3] != load || window[5..11].iter().zip(middle.iter()).any(|(a, b)| *a != b)
            || !window[11].starts_with(&cs("bc1f ")) || *window[12] != cs("nop")
        {
            continue;
        }
        let (first, last) = (target[index].0, target[index + 12].0);
        let candidate: Vec<&Text> = rows[first..(last + 1).min(rows.len())].iter().map(|r| &r[2]).filter(|r| !r.is_empty()).collect();
        let lw = st(group(window[4], &sign, 1));
        let expected = [
            window[0].clone(), window[2].clone(), load, subtract, window[1].clone(), window[2].clone(), store,
            cs(&format!("lwc1 $f2, {lw}({})", st(group(window[4], &sign, 2)))), cs("mtc1 $zero, $f0"), cs("nop"), cs("c.le.s $f2, $f0"), cs("nop"),
        ];
        if candidate.len() == 14 && candidate[..12].iter().zip(expected.iter()).all(|(a, b)| *a == b)
            && candidate[12].starts_with(&cs("bc1f ")) && *candidate[13] == cs("nop")
        {
            out.push((index, group(window[2], &symbol, 1).to_vec(), integer(group(window[1], &pointer, 2))?, integer(&cs(&lw))?, integer(group(window[0], &axis, 2))?));
        }
    }
    Some(out)
}

fn source_re() -> crate::pyre::Regex {
    re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*(\*[^;={{}}\n]+)\s*;\s*\{{\s*f32\s+({IDENT})\s*=\s*({IDENT})\s*;\s*\4\s*=\s*(\*[^;={{}}\n]+)\s*;\s*({IDENT})\s*-=\s*\4\s*;\s*\4\s*=\s*\3\s*;\s*\}}\s*if\s*\(\s*(\(\s*(\*[^;{{}}\n]+)\s*\))\s*<=\s*0\.0[fF]\s*\)"
    ))
}

/// `variants(source, name, rows, *, header='', max_bytes=None)`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char], max_bytes: Option<isize>) -> Option<Vec<(String, Text)>> {
    let target: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let signs = sign_sites(rows, &target)?;
    let clamps = clamp_sites(rows, &target)?;
    let mut pairs = vec![];
    for s in &signs {
        for c in &clamps {
            if c.0 > s.0 && c.0 - s.0 <= 160 {
                pairs.push((s, c));
            }
        }
    }
    let vis = if pairs.len() == 1 { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    let ((_, symbol, pointer_offset, sign_offset, axis_offset), (_, clamp_offset, bits)) = pairs[0];
    let (pointer_offset, sign_offset, axis_offset, clamp_offset, bits) = (*pointer_offset, *sign_offset, *axis_offset, *clamp_offset, *bits);
    let sym = st(symbol);
    let typedefs = re(r"\btypedef\s+([^;{}]+?)\s+f32\s*;").find_all(&context);
    let aliased = typedefs.iter().any(|m| {
        let a = group(&context, m, 1);
        crate::modules::wave3_m_util::strip(a) != cs("float")
    });
    if sign_offset <= 0 || sign_offset > 4096 || sign_offset % 4 != 0
        || re(&format!(r"\bextern\s+f32\s+{sym}\s*;")).search(&context, 0).is_none() || aliased
    {
        return Some(vec![]);
    }
    let floats = typed_locals(&part, r"(?:float|f32)");
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    if macros.contains(&cs("f32")) || macros.contains(&cs("char")) {
        return Some(vec![]);
    }
    let sites: BTreeSet<(i128, i128)> = [(clamp_offset, bits)].into_iter().collect();
    let candidates = clamp_sources(&part, &floats, &macros, &sites)?;
    if candidates.len() != 1 {
        return Some(vec![]);
    }
    let clamp = &candidates[0];
    let c = &part.clean;
    let prefix = slice(c, 0, part.opening);
    let ws = re(r"\s+");
    let pointer_source = format!(r"\*\(\(void\*\*\)\(\(\(char\*\)({IDENT})\)\+({NUMBER})\)\)");
    let mut matches: Vec<Caps> = vec![];
    for hit in finditer(&source_re(), c, part.opening + 1, clamp[0].unwrap()) {
        let g = |k: usize| group(c, &hit, k);
        let whole = slice(c, hit[0].unwrap(), hit[1].unwrap());
        if g(6) != &symbol[..] || local(&floats, g(4)).is_none()
            || re(IDENT).find_all(whole).iter().any(|m| macros.contains(&whole[m[0].unwrap()..m[1].unwrap()]))
        {
            continue;
        }
        let squeezed = sub(&ws, g(2), &[]);
        let address = full(&pointer_source, &squeezed);
        let axis = field(g(5), prefix)?;
        let sign = field(g(8), prefix)?;
        let Some(address) = address else { continue };
        let off = integer(group(&squeezed, &address, 2))?;
        if off == pointer_offset && axis.as_ref().is_some_and(|a| a.1 == axis_offset) && sign == Some((g(1).to_vec(), sign_offset)) {
            matches.push(hit);
        }
    }
    if matches.len() != 1 {
        return Some(vec![]);
    }
    let hit = &matches[0];
    let layout = fresh(source, header, "RepairSignRecord");
    let member = fresh(source, header, "repair_sign_sample");
    let padding = fresh(source, header, "repair_sign_padding");
    let pointer = st(group(c, hit, 1));
    let edits: Vec<Edit> = vec![
        (part.opening + 1, part.opening + 1, cs(&format!("\n    typedef struct {{ unsigned char {padding}[{sign_offset:#x}]; f32 {member}; }} {layout};"))),
        (span(hit, 7).0, span(hit, 7).1, cs(&format!("(({layout} *) {pointer})->{member}"))),
        (span(clamp, 3).0, clamp[1].unwrap(), clamp_edit(c, clamp)),
    ];
    let result = edit(source, &edits);
    Some(match source_within_limit(&result, max_bytes) {
        Some(checked) => vec![(FAMILY.to_string(), checked)],
        None => vec![],
    })
}

/// Decodes a `[[marker, left, right], ...]` argument; `None` for any other shape.
pub fn rows_of(arg: &str) -> Option<Vec<[Text; 3]>> {
    use super::fmt::{items, text};
    if !arg.starts_with('[') {
        return None;
    }
    let mut rows: Vec<[Text; 3]> = vec![];
    for item in items(arg) {
        if !item.starts_with('[') {
            return None;
        }
        let parts = items(item);
        if parts.len() != 3 || parts.iter().any(|p| p.starts_with('[')) {
            return None;
        }
        rows.push([text(parts[0]), text(parts[1]), text(parts[2])]);
    }
    Some(rows)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "balanced_sign_field_clamp.variants" => {
            if a.len() < 3 || a.len() > 5 || a[..a.len().min(4)].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let Some(rows) = rows_of(a[2]) else { return Some("ni".into()) };
            let header = if a.len() >= 4 { text(a[3]) } else { vec![] };
            let max_bytes = if a.len() == 5 && a[4] != "none" { match a[4].parse::<isize>() { Ok(v) => Some(v), Err(_) => return Some("ni".into()) } } else { None };
            Some(match variants(&text(a[0]), &text(a[1]), &rows, &header, max_bytes) {
                Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
