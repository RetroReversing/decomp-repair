//! balanced_selector_zero.py: pair exact signed dispatch recovery with two independent positive-zero materializations.
//! Public: [`variants`]`(source, name, rows, header, max_bytes)`, `rows` being `[marker, left, right]` triples. Complete; a row that
//! is not three strings, a literal Python's `int` rejects (or beyond `i128`), a float literal with non-ASCII digits, a missing
//! `max_bytes` (Python compares it) and an edited source the second view rejects are handed back (`None`, `ni`).
use super::balanced_clamp_predicates::bits;
use super::balanced_sign_field_clamp::rows_of;
use super::compiler_phase_repairs::fresh;
use super::csource::splitlines;
use super::integer_repair_support::{edit, integer, locals_for, refs, Decl, View, IDENT, NUMBER};
use super::operand_lifetime_repairs::{local, typed_locals, visible};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Pair = (Text, Text);

pub const FAMILY: &str = "balanced_selector_zero_materialization";
const FLOAT: &str = r"\d+\.\d+[fF]";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn lui(t: &[char]) -> Option<Caps> {
    full(&format!(r"lui \$at, ({NUMBER})"), t)
}
fn ori(t: &[char]) -> Option<Caps> {
    full(&format!(r"ori \$at, \$at, ({NUMBER})"), t)
}

/// `_countdowns(rows)` as `(index, offset)`; `None` where Python raises.
fn countdowns(rows: &[Pair]) -> Option<Vec<(usize, i128)>> {
    let mut out = vec![];
    let pattern = format!(r"lb \$v0, ({NUMBER})(\(\$\w+\))");
    for index in 0..rows.len().saturating_sub(4) {
        let (op, current) = (&rows[index].0, &rows[index].1);
        let Some(load) = full(&pattern, op) else { continue };
        if op != current
            || !rows[index + 1].0.starts_with(&cs("beqz $v0, "))
            || rows[index + 2] != (cs("move $v1, $v0"), vec![])
            || rows[index + 3] != (cs("addiu $v0, $v1, -1"), cs("addiu $v0, $v0, -1"))
        {
            continue;
        }
        let store = cs(&format!("sb $v0, {}{}", st(group(op, &load, 1)), st(group(op, &load, 2))));
        if rows[index + 4] == (store.clone(), store) {
            out.push((index, integer(group(op, &load, 1))?));
        }
    }
    Some(out)
}

/// `_factor_at(rows, index)`; outer `None` where Python raises.
fn factor_at(rows: &[Pair], index: usize) -> Option<Option<i128>> {
    let (upper, lower) = (lui(&rows[index].0), ori(&rows[index + 1].0));
    match (upper, lower) {
        (Some(u), Some(l)) => {
            let (h, lo) = (integer(group(&rows[index].0, &u, 1))?, integer(group(&rows[index + 1].0, &l, 1))?);
            if !(0..1i128 << 100).contains(&h) || lo < 0 {
                return None;
            }
            Some(Some((h << 16) | lo))
        }
        _ => Some(None),
    }
}

/// `_factor_sites(rows, raw, positions)` as `(index, positive, negative)`; `None` where Python raises.
fn factor_sites(rows: &[Pair], raw: &[[Text; 3]], positions: &[usize]) -> Option<Vec<(usize, i128, i128)>> {
    let mut out = vec![];
    let square = format!(r"mul\.s (\$f\d+), (\$f\d+), \2");
    for index in 4..rows.len().saturating_sub(12) {
        let (op, actual) = (&rows[index].0, &rows[index].1);
        if full(&square, op).is_none()
            || op != actual
            || !rows[index - 1].0.starts_with(&cs("bc1f "))
            || !rows[index + 6].0.starts_with(&cs("mul.s "))
            || !rows[index + 5].0.starts_with(&cs("j "))
        {
            continue;
        }
        let (a, b) = (positions[index] + 1, positions[index + 8]);
        let following = if a < b { &raw[a.min(raw.len())..b.min(raw.len())] } else { &raw[0..0] };
        if !following.iter().any(|r| r[2].starts_with(&cs("sll $v0, $s0, "))) {
            continue;
        }
        let (positive, negative) = (factor_at(rows, index + 1)?, factor_at(rows, index + 7)?);
        if let (Some(p), Some(n)) = (positive, negative) {
            out.push((index, p, n));
        }
    }
    Some(out)
}

/// `_zero_sites(rows)` as `(index, check, call)`.
fn zero_sites(rows: &[Pair]) -> Vec<(usize, Text, Text)> {
    let mut out = vec![];
    let call_p = format!(r"jal ({IDENT})");
    for index in 14..rows.len().saturating_sub(5) {
        let (expected, current) = (&rows[index].0, &rows[index].1);
        let (Some(zero), Some(copy)) = (full(r"mtc1 \$zero, (\$f\d+)", expected), full(r"mov\.s (\$f\d+), (\$f\d+)", current)) else { continue };
        if group(expected, &zero, 1) == &cs("$f0")[..] || group(current, &copy, 1) != group(expected, &zero, 1) || rows[index + 1] != (cs("nop"), vec![]) {
            continue;
        }
        let consumer = full(&call_p, &rows[index + 2].0);
        let calls: Vec<Text> = rows[index - 14..index]
            .iter()
            .filter(|(op, actual)| op == actual)
            .filter_map(|(op, _)| full(&call_p, op).map(|m| group(op, &m, 1).to_vec()))
            .collect();
        let Some(consumer) = consumer else { continue };
        if rows[index + 2].0 != rows[index + 2].1 || calls.len() != 1 {
            continue;
        }
        let copied = st(group(current, &copy, 2));
        for i in index + 8..(index + 75).min(rows.len().saturating_sub(2)) {
            let compare = full(r"c\.lt\.s \$f0, (\$f\d+)", &rows[i + 2].0);
            let Some(compare) = compare else { continue };
            if rows[i] == (cs("mtc1 $zero, $f0"), vec![])
                && rows[i + 1] == (cs("nop"), vec![])
                && rows[i + 2].1 == cs(&format!("c.lt.s {copied}, {}", st(group(&rows[i + 2].0, &compare, 1))))
            {
                out.push((index, calls[0].clone(), group(&rows[index + 2].0, &consumer, 1).to_vec()));
            }
        }
    }
    out
}

type Required = BTreeSet<(i128, i128, i128, Text, Text)>;

/// `_evidence(rows)`; `None` where Python raises.
fn evidence(rows: &[[Text; 3]]) -> Option<Required> {
    let positions: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, _)| i).collect();
    let aligned: Vec<Pair> = positions.iter().map(|&i| (rows[i][1].clone(), rows[i][2].clone())).collect();
    let starts = countdowns(&aligned)?;
    let mut out = BTreeSet::new();
    if starts.is_empty() {
        return Some(out);
    }
    let sites = factor_sites(&aligned, rows, &positions)?;
    let zeros = zero_sites(&aligned);
    for (start, offset) in &starts {
        for (square, positive, negative) in &sites {
            for (zero, check, call) in &zeros {
                if start < square && square < zero && zero - start < 480 {
                    out.insert((*offset, *positive, *negative, check.clone(), call.clone()));
                }
            }
        }
    }
    Some(out)
}

fn selector_re() -> crate::pyre::Regex {
    re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*\*\(\s*\(\s*s16\s*\*[^;{{}}\n]+;\s*switch\s*\(\s*\1\s*\)\s*\{{"))
}

fn selector_edits(source: &[char], part: &View, selector: &Caps, scope_end: usize, ints: &[(Text, Decl)], macros: &BTreeSet<Text>) -> Vec<Edit> {
    let c = &part.clean;
    let local_name = group(c, selector, 1);
    let Some(declaration) = ints.iter().find(|(k, _)| k == local_name).map(|(_, d)| d) else { return vec![] };
    if declaration.type_(part) != cs("s16") || macros.contains(local_name) || refs(part, declaration).len() != 4 {
        return vec![];
    }
    let duplicates = re_m(&format!(r"^([ \t]*)if\s*\(\s*({IDENT})\s*\)\s*\{{([^{{}}]+)\}}\s*else\s*\{{([^{{}}]+)\}}"));
    let sites: Vec<Caps> = finditer(&duplicates, c, selector[1].unwrap(), scope_end).into_iter().filter(|m| group(c, m, 2) == local_name).collect();
    if sites.len() != 2 {
        return vec![];
    }
    let mut changes = vec![];
    for site in &sites {
        let (l, r) = (span(site, 3), span(site, 4));
        let body = &source[l.0..l.1];
        let norm = |t: &[char]| -> Vec<Text> { splitlines(strip(t)).iter().map(|x| strip(x).to_vec()).collect() };
        let (left, right) = (norm(body), norm(&source[r.0..r.1]));
        let joined: Text = left.join(&' ');
        if left != right || re(r"[:#\\]|\b(?:typedef|static|union|struct)\b").search(&joined, 0).is_some() {
            return vec![];
        }
        let mut text = group(c, site, 1).to_vec();
        text.push('{');
        text.extend_from_slice(body);
        text.push('}');
        changes.push((site[0].unwrap(), site[1].unwrap(), text));
    }
    changes
}

#[allow(clippy::too_many_arguments)]
fn zero_edits(source: &[char], part: &View, context: &[char], fallback: &Caps, limit: usize, floats: &[(Text, (Text, usize))], macros: &BTreeSet<Text>) -> Option<Vec<Edit>> {
    let c = &part.clean;
    let value = group(c, fallback, 3);
    if local(floats, value).is_none() || macros.contains(value) {
        return Some(vec![]);
    }
    let Some(stop) = close(c, fallback[1].unwrap() - 1, '{', '}').filter(|&s| s != 0) else { return Some(vec![]) };
    if stop > limit {
        return Some(vec![]);
    }
    let tests = finditer(&re_m(&format!(r"^([ \t]*)if\s*\(\s*!\(\s*({IDENT})\s*>\s*(0\.0[fF])\s*\)\s*\)")), c, fallback[1].unwrap(), stop);
    let slots = finditer(&re_m(&format!(r"^[ \t]*((?:u32|unsigned\s+int)\s+({IDENT})\s*\[\s*1\s*\]\s*;)\s*\}}\s*({IDENT})\s*;")), c, part.opening + 1, part.end);
    if tests.len() != 1 || slots.len() != 1 {
        return Some(vec![]);
    }
    let (test, slot) = (&tests[0], &slots[0]);
    let (frame, member) = (group(c, slot, 3), group(c, slot, 2));
    let test_value = group(c, test, 2);
    if local(floats, test_value).is_none()
        || [test_value, frame, member].iter().any(|n| macros.contains(*n))
        || re(&format!(r"\b{}\b", st(member))).find_all(part.body()).len() != 1
        || re(&format!(r"\b{}\b(?!\s*\.)", st(frame))).search(slice(c, slot[1].unwrap(), part.end), 0).is_some()
    {
        return Some(vec![]);
    }
    let slot_span = span(slot, 1);
    let struct_end = c[slot_span.1..].iter().position(|&x| x == '}')? + slot_span.1;
    let region = slice(c, part.opening, slot[0].unwrap());
    let found = re(r"\bstruct\s*\{").find_all(region).iter().any(|m| close(c, part.opening + m[1].unwrap() - 1, '{', '}') == Some(struct_end + 1));
    if !found {
        return Some(vec![]);
    }
    let field = fresh(context, &[], "repair_branch_zero");
    let reference = format!("{}.{field}", st(frame));
    let cs_start = span(fallback, 2).0;
    let line_start = source[..cs_start].iter().rposition(|&x| x == '\n').map_or(0, |p| p + 1);
    let clear_pad: Text = source[line_start..].iter().take_while(|&&x| x == ' ' || x == '\t').copied().collect();
    let reset = format!("{reference} = 0.0f;");
    let zero = span(fallback, 4);
    let tz = span(test, 3);
    let mut clear_text = cs(&format!("{reset}\n"));
    clear_text.extend_from_slice(&clear_pad);
    let mut test_text = group(c, test, 1).to_vec();
    test_text.extend(cs(&format!("{reset}\n")));
    Some(vec![
        (slot_span.0, slot_span.1, cs(&format!("volatile float {field};"))),
        (cs_start, cs_start, clear_text),
        (zero.0, zero.1, cs(&reference)),
        (test[0].unwrap(), test[0].unwrap(), test_text),
        (tz.0, tz.1, cs(&reference)),
    ])
}

fn py_split_join(t: &[char]) -> Text {
    let mut out = vec![];
    let mut first = true;
    for word in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !first {
            out.push(' ');
        }
        first = false;
        out.extend_from_slice(word);
    }
    out
}

/// `variants(source, name, rows, *, header='', max_bytes=65536)`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char], max_bytes: usize) -> Option<Vec<(String, Text)>> {
    let required = evidence(rows)?;
    let vis = if !required.is_empty() { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let kinds = |k: &str| -> &'static [&'static str] {
        match k {
            "s8" => &["signed char"],
            "s16" => &["signed short", "short", "short int", "signed short int"],
            "u32" => &["unsigned int", "unsigned"],
            _ => &["float"],
        }
    };
    let typedefs = re(r"\btypedef\s+([^;{}]+?)\s+(s8|s16|u32|f32)\s*;").find_all(&context);
    let bad_typedef = typedefs.iter().any(|m| {
        let value = st(&py_split_join(group(&context, m, 1)));
        !kinds(&st(group(&context, m, 2))).contains(&value.as_str())
    });
    if ["s8", "s16", "u32", "f32"].iter().any(|k| macros.contains(&cs(k)))
        || bad_typedef
        || re_m(r"^\s*#\s*pragma\s+STDC\s+FENV_ACCESS\s+ON").search(&context, 0).is_some()
    {
        return Some(vec![]);
    }
    let ints: Vec<(Text, Decl)> = locals_for(&part).into_iter().map(|d| (d.name(&part).to_vec(), d)).collect();
    let helper = re(&format!(
        r"\b(?:static\s+inline|inline\s+static)\s+s8\s+({IDENT})\s*\(\s*char\s*\*\s*({IDENT})\s*,\s*int\s+({IDENT})\s*\)\s*\{{\s*return\s+\*\(\(s8\s*\*\)\s*\(\s*\2\s*\+\s*\3\s*\)\s*\);\s*\}}"
    ));
    let helpers: BTreeSet<Text> = helper.find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let decrement = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*({IDENT})\(\s*\(char\s*\*\)\s*({IDENT})\s*,\s*({NUMBER})\s*\)\s*;\s*if\s*\(\s*\2\s*!=\s*0\s*\)\s*\{{\s*(\*\(\(s8\s*\*\)\s*\(\(\(char\s*\*\)\s*\4\)\s*\+\s*({NUMBER})\s*\)\s*\))\s*=\s*\(s8\)\s*\(\s*\2\s*-\s*1\s*\)\s*;\s*\}}"
    ));
    let c = &part.clean;
    let mut candidates: Vec<(i128, Text, Text)> = vec![];
    for countdown in finditer(&decrement, c, part.opening + 1, part.end) {
        let old = group(c, &countdown, 2);
        let Some(declaration) = ints.iter().find(|(k, _)| k == old).map(|(_, d)| d) else { continue };
        let whole = slice(c, countdown[0].unwrap(), countdown[1].unwrap());
        if declaration.type_(&part) != cs("s8")
            || !helpers.contains(group(c, &countdown, 3))
            || re(IDENT).find_all(whole).iter().any(|k| macros.contains(group(whole, k, 0)))
            || refs(&part, declaration).len() != 3
        {
            continue;
        }
        let offset = integer(group(c, &countdown, 5))?;
        if offset != integer(group(c, &countdown, 7))? || !required.iter().any(|w| w.0 == offset) {
            continue;
        }
        let newline = c[countdown[1].unwrap()..].iter().position(|&x| x == '\n').map(|p| p + countdown[1].unwrap());
        let position = newline.map_or(0, |p| p + 1);
        let Some(sel) = selector_re().match_at(c, position) else { continue };
        let Some(stop) = close(c, sel[1].unwrap() - 1, '{', '}').filter(|&s| s != 0) else { continue };
        let mut changes = selector_edits(source, &part, &sel, stop, &ints, &macros);
        if changes.is_empty() {
            continue;
        }
        let (pad, field) = (st(group(c, &countdown, 1)), st(group(c, &countdown, 6)));
        changes.push((countdown[0].unwrap(), countdown[1].unwrap(), cs(&format!("{pad}if ({field} != 0)\n{pad}{{\n{pad}  ({field})--;\n{pad}}}"))));
        candidates.push((offset, group(c, &sel, 1).to_vec(), edit(source, &changes)));
    }
    if candidates.len() != 1 {
        return Some(vec![]);
    }
    let (offset, selector, source) = candidates.remove(0);
    let (part, context) = visible(&source, name, header)?;
    let c = &part.clean;
    let switches: Vec<Caps> = finditer(&selector_re(), c, 0, c.len()).into_iter().filter(|m| group(c, m, 1) == &selector[..]).collect();
    if switches.len() != 1 {
        return Some(vec![]);
    }
    let switch = &switches[0];
    let Some(stop) = close(c, switch[1].unwrap() - 1, '{', '}').filter(|&s| s != 0) else { return Some(vec![]) };
    let floats = typed_locals(&part, r"(?:f32|float)");
    let factor_re = re_m(&format!(
        r"^([ \t]*({IDENT})\s*=\s*({IDENT})\s*\*\s*\3\s*;\s*\n)[ \t]*if\s*\(\s*\3\s*>\s*0\.0[fF]\s*\)\s*\{{\s*(\{{\s*)?\3\s*=\s*(\2)\s*\*\s*({FLOAT})\s*;(?(4)\s*\}})\s*\}}\s*else\s*\{{\s*\3\s*=\s*(\2)\s*\*\s*\(\s*-({FLOAT})\s*\)\s*;\s*\}}"
    ));
    let fallback_re = re_m(&format!(
        r"^[ \t]*if\s*\(\s*({IDENT})\([^;{{}}\n]+\)\s*<=\s*{FLOAT}\s*\)\s*\{{\s*{IDENT}\s*=\s*\*[^;{{}}\n]+;\s*{IDENT}\s*=\s*{NUMBER}\s*;\s*(({IDENT})\s*=\s*(0\.0[fF])\s*;)\s*({IDENT})\([^;{{}}\n]+\)\s*;\s*\*[^;{{}}\n]+;\s*\}}\s*else\s*\{{"
    ));
    let mut proposals: Vec<(String, Text)> = vec![];
    for factor in finditer(&factor_re, c, switch[1].unwrap(), stop) {
        let (square, axis) = (group(c, &factor, 2), group(c, &factor, 3));
        let whole = slice(c, factor[0].unwrap(), factor[1].unwrap());
        if local(&floats, axis).is_none()
            || local(&floats, square).is_none()
            || re(IDENT).find_all(whole).iter().any(|k| macros.contains(group(whole, k, 0)))
            || re(&format!(r"\b{}\b", st(square))).find_all(part.body()).len() != 4
        {
            continue;
        }
        let pos = bits(group(c, &factor, 6))?;
        let mut neg = cs("-");
        neg.extend_from_slice(group(c, &factor, 8));
        let neg = bits(&neg)?;
        for fallback in finditer(&fallback_re, c, factor[1].unwrap(), (factor[1].unwrap() + 9000).min(stop)) {
            let key = match (pos, neg) {
                (Some(p), Some(n)) => Some((offset, p, n, group(c, &fallback, 1).to_vec(), group(c, &fallback, 5).to_vec())),
                _ => None,
            };
            if !key.is_some_and(|k| required.contains(&k)) {
                continue;
            }
            let mut changed = zero_edits(&source, &part, &context, &fallback, stop, &floats, &macros)?;
            if changed.is_empty() {
                continue;
            }
            let inline = cs(&format!("({} * {})", st(axis), st(axis)));
            let (b, p, n) = (span(&factor, 1), span(&factor, 5), span(&factor, 7));
            changed.extend([(b.0, b.1, vec![]), (p.0, p.1, inline.clone()), (n.0, n.1, inline)]);
            let corrected = edit(&source, &changed);
            if corrected.iter().map(|x| x.len_utf8()).sum::<usize>() <= max_bytes {
                proposals.push((FAMILY.to_string(), corrected));
            }
        }
    }
    Some(if proposals.len() == 1 { proposals } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    if name != "balanced_selector_zero.variants" {
        return None;
    }
    if a.len() < 3 || a.len() > 5 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    let Some(rows) = rows_of(a[2]) else { return Some("ni".into()) };
    let header = if a.len() >= 4 { text(a[3]) } else { vec![] };
    let max_bytes = if a.len() == 5 {
        match a[4].parse::<i128>() {
            Ok(v) if v >= 0 => v as usize,
            Ok(_) => 0,
            Err(_) => return Some("ni".into()),
        }
    } else {
        65536
    };
    Some(match variants(&text(a[0]), &text(a[1]), &rows, &header, max_bytes) {
        Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
        None => "ni".into(),
    })
}
