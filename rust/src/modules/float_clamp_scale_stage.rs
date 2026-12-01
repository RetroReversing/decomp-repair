//! float_clamp_scale_stage.py: stage a float scale before a smoothing clamp.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings, a literal Python's `int` rejects and a code constant beyond 2^100 are handed back (`None`, `ni`).
use super::clamp_return_local::field;
use super::integer_repair_support::{edit, integer, View, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Fld = Option<(Text, i128)>;

pub const FAMILY: &str = "float_clamp_scale_stage";
pub const IN_PLACE: &str = "float_clamp_axis_stage";
pub const SIGNED_SQUARE: &str = "float_clamp_signed_square";
const FPR: &str = r"\$f(?:[12]?[0-9]|3[01])";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";
const LIT: &str = r"\d+\.\d+[fF]";
const FIELD: &str = r"\*[^;={}\n]+?";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { st(&escape(t)) }

fn blend() -> String {
    format!(
        r"^([ \t]*)({IDENT})\s*=\s*({FIELD})\s*;\s*(({IDENT})\s*=\s*\(\(\s*(\(\s*({IDENT})\s*\*\s*({LIT})\s*\))\s*-\s*\2\)\s*\*\s*{LIT}\)\s*\+\s*\2;)\s*({FIELD})\s*=\s*\5;\s*if\s*\(\s*\5\s*<\s*\(-(?P<bound>{LIT})\)\s*\)\s*\{{"
    )
}
fn tail() -> String {
    format!(r"\s*({FIELD})\s*=\s*-(?P=bound)\s*;\s*\}}\s*else\s*if\s*\(\s*\5\s*>\s*(?P=bound)\s*\)\s*\{{\s*({FIELD})\s*=\s*(?P=bound)\s*;\s*\}}")
}

type W = BTreeSet<(i128, i128)>;

/// `_sign_copy(rows, targets, current, axis)`.
fn sign_copy(rows: &[[Text; 3]], targets: &[(usize, &Text, &Text)], current: usize, axis: &[char]) -> bool {
    let copy_p = format!(r"mov\.s ({SAVED}), ({SAVED})");
    let zero_p = format!(r"mtc1 \$zero, ({FPR})");
    for i in 2.max(current.saturating_sub(14))..current.saturating_sub(4) {
        let (index, _, op) = targets[i];
        let Some(copy) = full(&copy_p, op) else { continue };
        if group(op, &copy, 2) != axis || group(op, &copy, 1) == axis { continue; }
        let zero = full(&zero_p, targets[i - 1].2);
        let czero = full(&zero_p, &rows[targets[i - 1].0][2]);
        let (compare, _, comparison) = targets[i + 1];
        let (Some(zero), Some(czero)) = (zero, czero) else { continue };
        let a = st(axis);
        if *comparison == cs(&format!("c.lt.s {}, {}", st(group(op, &copy, 1)), st(group(targets[i - 1].2, &zero, 1))))
            && rows[index][2] == cs("nop")
            && rows[compare][2] == cs(&format!("c.lt.s $f0, {}", st(group(&rows[targets[i - 1].0][2], &czero, 1))))
            && *targets[i + 5].2 == cs(&format!("mul.s {a}, {a}, {a}"))
            && *targets[i + 6].2 == cs(&format!("neg.s {a}, {a}")) { return true; }
    }
    false
}

/// `_witnesses(rows, signed=...)`; `None` where Python raises.
pub fn witnesses(rows: &[[Text; 3]], signed: bool) -> Option<W> {
    let mul_p = format!(r"mul\.s ({FPR}), ({FPR}), ({FPR})");
    let load_p = format!(r"lwc1 ({FPR}), ({NUMBER})(\(\$\w+\))");
    let targets: Vec<(usize, &Text, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[0], &r[1])).collect();
    let mut out = W::new();
    if targets.len() < 6 { return Some(out); }
    for current in 3..targets.len() - 2 {
        let (_, marker, op) = targets[current];
        let Some(mul) = full(&mul_p, op) else { continue };
        let (m1, m2, m3) = (group(op, &mul, 1), group(op, &mul, 2), group(op, &mul, 3));
        if *marker == cs(" ") || m1 != m2 || full(SAVED, m1).is_none() { continue; }
        let line = targets[current - 1].2;
        let mv = full(&format!(r"mtc1 \$at, ({FPR})"), targets[current - 2].2);
        let partial = targets[current - 3].2;
        let lower = full(&format!(r"ori \$at, \$at, ({NUMBER})"), partial);
        let (upper, upper_src) = if lower.is_some() && current >= 4 {
            (full(&format!(r"lui \$at, ({NUMBER})"), targets[current - 4].2), targets[current - 4].2)
        } else { (full(&format!(r"lui \$at, ({NUMBER})"), partial), partial) };
        let Some(mv) = mv else { continue };
        let Some(upper) = upper else { continue };
        if *line != cs("nop") || group(targets[current - 2].2, &mv, 1) != m3 { continue; }
        let ld = targets[current + 1].2;
        let Some(load) = full(&load_p, ld) else { continue };
        if full(&format!(r"sub\.s {FPR}, {}, {}", esc(m1), esc(group(ld, &load, 1))), targets[current + 2].2).is_none() { continue; }
        if signed && !sign_copy(rows, &targets, current, m1) { continue; }
        let (start, end) = (targets[current - 2].0, targets[current + 2].0);
        let nearby: Vec<&Text> = rows[start..=end].iter().map(|r| &r[2]).filter(|r| !r.is_empty()).collect();
        for w in nearby.windows(3) {
            let (first, second, third) = (w[0], w[1], w[2]);
            let (Some(om), Some(ol)) = (full(&mul_p, first), full(&load_p, second)) else { continue };
            if group(first, &om, 1) == group(first, &om, 2) || group(first, &om, 3) != m3 { continue; }
            if group(second, &ol, 2) != group(ld, &load, 2) || group(second, &ol, 3) != group(ld, &load, 3) { continue; }
            if full(&format!(r"sub\.s {FPR}, {}, {}", esc(group(first, &om, 1)), esc(group(second, &ol, 1))), third).is_none() { continue; }
            let u = integer(group(upper_src, &upper, 1))?;
            let l = match &lower { Some(lm) => integer(group(partial, lm, 1))?, None => 0 };
            if !(0..1i128 << 100).contains(&u) { return None; }
            out.insert((integer(group(ld, &load, 2))?, (u << 16) | l));
        }
    }
    Some(out)
}

fn f32_bits(literal: &[char]) -> Option<Option<i128>> {
    let digits = st(&literal[..literal.len() - 1]);
    if !digits.is_ascii() { return None; }
    let x: f64 = digits.parse().ok()?;
    if x.is_finite() && (x as f32).is_infinite() { return Some(None); }
    Some(Some((x as f32).to_bits() as i128))
}

struct Ctx<'a> {
    source: &'a [char],
    part: &'a View,
    context: &'a [char],
    macros: &'a BTreeSet<Text>,
    types: &'a [(Text, (Text, usize))],
    prefix: &'a [char],
}

impl Ctx<'_> {
    fn clash(&self, text: &[char]) -> bool { re(IDENT).find_all(text).iter().any(|id| self.macros.contains(group(text, id, 0))) }
    fn volatile(&self, locals: &[&[char]]) -> bool {
        locals.iter().any(|l| re(&format!(r"\b(?:volatile|_Atomic)\b[^;{{}}\n]*\b{}\b", st(l))).search(self.context, 0).is_some())
    }
    fn locals_ok(&self, locals: &[&[char]], at: usize) -> bool {
        locals.iter().all(|l| local(self.types, l).is_some_and(|d| in_scope(self.part, d.1, at)) && !escaped(self.part.body(), l))
    }
}

/// `_signed_square(...)`, stopping after `limit` candidates.
fn signed_square(cx: &Ctx, witness: &W, limit: usize) -> Option<Vec<(String, Text)>> {
    let c = &cx.part.clean;
    let part = cx.part;
    let clamp_re = re_m(&format!("{}{}", blend(), tail()));
    let reloaded_re = re_m(&format!("{}{}{}", blend(), tail(), format!(r"\s*\7\s*=\s*({FIELD})\s*;")));
    let clamps = finditer(&clamp_re, c, part.opening + 1, part.end);
    let direct = finditer(&reloaded_re, c, part.opening + 1, part.end);
    let signed_re = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*({IDENT})\s*;\s*\2\s*=\s*\2\s*\*\s*\2\s*;\s*if\s*\(\s*(\1)\s*<\s*0\.0[fF]\s*\)\s*\{{\s*\2\s*=\s*-\2\s*;\s*\}}\s*\n"
    ));
    let saved_re = re(&format!(
        r"\s*\{{\s*(?:f32|float)\s+({IDENT})\s*=\s*({IDENT})\s*;\s*\2\s*=\s*({FIELD})\s*;\s*({IDENT})\s*-=\s*\2\s*;\s*\2\s*=\s*\1\s*;\s*\}}\s*\2\s*=\s*{IDENT}\(([^;{{}}\n]+)\)\s*;"
    ));
    let mut out = vec![];
    for sq in finditer(&signed_re, c, part.opening + 1, part.end) {
        let (ss, se) = (sq[0].unwrap(), sq[1].unwrap());
        let Some(clamp) = clamps.iter().find(|m| m[0] == Some(se)) else { continue };
        let (axis, original) = (group(c, &sq, 2), group(c, &sq, 1));
        if group(c, clamp, 7) != axis { continue; }
        let (result, scale) = (group(c, clamp, 5), group(c, clamp, 8));
        let used: [&[char]; 4] = [axis, original, group(c, clamp, 2), result];
        let distinct: BTreeSet<&[char]> = used.iter().copied().collect();
        if distinct.len() != 4 || !cx.locals_ok(&used, ss) { continue; }
        if re(&format!(r"\b{}\b", st(original))).find_all(part.body()).len() != 3 { continue; }
        if cx.volatile(&used) { continue; }
        let f = field(group(c, clamp, 3), cx.prefix)?;
        let Some(f) = f else { continue };
        if used.iter().any(|l| *l == &f.0[..]) { continue; }
        let mut differs = false;
        for key in [9usize, 11, 12] {
            if field(group(c, clamp, key), cx.prefix)? != Some(f.clone()) { differs = true; break; }
        }
        if differs { continue; }
        let Some(bits) = f32_bits(scale)? else { continue };
        if !witness.contains(&(f.1, bits)) { continue; }
        let cs_ = clamp[0].unwrap();
        let reload = direct.iter().find(|m| m[0] == Some(cs_));
        let ce = clamp[1].unwrap();
        let restored = saved_re.match_at(&c[..part.end], ce);
        let mut end = None;
        let ok = match reload {
            Some(r) => field(group(c, r, 13), cx.prefix)? == Some(f.clone()),
            None => false,
        };
        if ok { end = reload.map(|r| r[1].unwrap()); } else {
            let Some(rs) = restored else { continue };
            let (saved, start, glob) = (group(c, &rs, 1), group(c, &rs, 2), group(c, &rs, 4));
            if start != axis { continue; }
            if field(group(c, &rs, 3), cx.prefix)? != Some(f.clone()) { continue; }
            if used.iter().any(|l| *l == saved) || saved == glob || used.iter().any(|l| *l == glob)
                || re(IDENT).find_all(group(c, &rs, 5)).iter().any(|id| group(group(c, &rs, 5), id, 0) == axis) { continue; }
            if end.is_none() { end = rs[1]; }
        }
        let end = end.unwrap();
        let snippet = slice(cx.source, ss, end);
        if re(r"/[*/]|#").search(snippet, 0).is_some() || cx.clash(snippet) { continue; }
        let prior = rstrip(slice(c, part.opening + 1, ss));
        if let Some(l) = prior.last() { if !";{}:".contains(*l) { continue; } }
        let (o, ch, mu) = (span(&sq, 1), span(&sq, 3), span(clamp, 6));
        let edits: Vec<Edit> = vec![
            (o.0, o.1, result.to_vec()),
            (ch.0, ch.1, result.to_vec()),
            (cs_, cs_, cs(&format!("{}{} *= {};\n", st(group(c, clamp, 1)), st(axis), st(scale)))),
            (mu.0, mu.1, axis.to_vec()),
        ];
        out.push((SIGNED_SQUARE.to_string(), edit(cx.source, &edits)));
        if out.len() >= limit { break; }
    }
    Some(out)
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let witness = witnesses(rows, false)?;
    let vis = if witness.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bf32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let types = typed_locals(&part, r"(?:f32|float)");
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let c = &part.clean;
    let prefix = slice(c, 0, part.opening);
    let signed = witnesses(rows, true)?;
    let cx = Ctx { source, part: &part, context: &context, macros: &macros, types: &types, prefix };
    let mut proposals: Vec<(String, Text)> = if signed.is_empty() { vec![] } else { signed_square(&cx, &signed, 4)? };
    if proposals.len() == 4 { return Some(proposals); }
    let reloaded_re = re_m(&format!("{}{}{}", blend(), tail(), format!(r"\s*\7\s*=\s*({FIELD})\s*;")));
    let reloaded = finditer(&reloaded_re, c, part.opening + 1, part.end);
    let blend_re = re_m(&blend());
    for m in finditer(&blend_re, c, part.opening + 1, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let (axis, result, scale, old) = (group(c, &m, 7), group(c, &m, 5), group(c, &m, 8), group(c, &m, 2));
        let used: [&[char]; 3] = [axis, result, old];
        let distinct: BTreeSet<&[char]> = used.iter().copied().collect();
        if distinct.len() != 3 || !cx.locals_ok(&used, ms) { continue; }
        if cx.volatile(&used) { continue; }
        let Some(bits) = f32_bits(scale)? else { continue };
        let f = field(group(c, &m, 3), prefix)?;
        let Some(f) = f else { continue };
        if used.iter().any(|l| *l == &f.0[..]) { continue; }
        if field(group(c, &m, 9), prefix)? != Some(f.clone()) || !witness.contains(&(f.1, bits)) { continue; }
        if re(r"/[*/]|#").search(slice(source, ms, me), 0).is_some() || cx.clash(slice(c, ms, me)) { continue; }
        let prior = rstrip(slice(c, part.opening + 1, ms));
        if let Some(l) = prior.last() { if !";{}:".contains(*l) { continue; } }
        let pad = st(group(c, &m, 1));
        let mu = span(&m, 6);
        if let Some(j) = reloaded.iter().find(|j| j[0] == Some(ms)) {
            let mut all = true;
            for key in [11usize, 12, 13] {
                if field(group(c, j, key), prefix)? != Some(f.clone()) { all = false; break; }
            }
            if all && re(r"/[*/]|#").search(slice(source, j[0].unwrap(), j[1].unwrap()), 0).is_none() && !cx.clash(slice(c, j[0].unwrap(), j[1].unwrap())) {
                let change = cs(&format!("{pad}{} = {} * {};\n", st(axis), st(axis), st(scale)));
                proposals.push((IN_PLACE.to_string(), edit(source, &[(ms, ms, change), (mu.0, mu.1, axis.to_vec())])));
            }
        }
        let assignment = span(&m, 4).0;
        let replacement = cs(&format!("{} = {} * {};\n{pad}", st(result), st(axis), st(scale)));
        proposals.push((FAMILY.to_string(), edit(source, &[(assignment, assignment, replacement), (mu.0, mu.1, result.to_vec())])));
        if proposals.len() >= 4 { break; }
    }
    proposals.truncate(4);
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "float_clamp_scale_stage.variants" => {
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
