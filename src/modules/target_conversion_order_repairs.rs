//! target_conversion_order_repairs.py: source candidates selected by the host's measured MIPS diff.
//! The Python `variants(source, name, header, evidence)` takes `(repair function, args)` pairs; a function object cannot cross
//! this boundary, so [`Evidence`] names each repair with its arguments and [`variants`] runs them in order. `dispatch` answers each
//! repair under its own name: `target_conversion_order_repairs.<repair>(source, name, header, args...)` is Python's
//! `variants(source, name, header, [(<repair>, (args...))])`. A symbol or callee that is not a plain identifier, a negative
//! parameter position and a literal Python's `int` rejects are handed back (`ni`), as the Python would interpolate such text
//! into a regular expression.
use super::call_lifetime_repairs::block_path;
use super::compiler_phase_repairs::fresh;
use super::csource::{find, sub, sub_with};
use super::integer_repair_support::{edit, integer, plain_repair_view, split_args, View, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, in_scope};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const WORD: &str = r"(?:s32|u32|int|unsigned(?:\s+int)?|signed(?:\s+int)?)";
pub const SIGNED: &str = r"(?:s32|int|signed(?:\s+int)?)";
pub const UNSIGNED: &str = r"(?:u32|unsigned(?:\s+int)?)";
pub const F32: &str = r"(?:f32|float)";
pub const F64: &str = r"(?:f64|double)";
pub const S64: &str = r"(?:s64|(?:signed\s+)?long\s+long(?:\s+int)?)";
pub const U64: &str = r"(?:u64|unsigned\s+long\s+long(?:\s+int)?)";

fn types() -> String {
    format!("(?:{WORD}|{F32}|{F64}|{S64}|{U64})")
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
pub fn refs(text: &[char], name: &[char]) -> bool {
    re(&format!(r"\b{}\b", st(&escape(name)))).search(text, 0).is_some()
}
pub fn plain(s: &[char]) -> bool {
    !s.is_empty() && !s[0].is_ascii_digit() && s.iter().all(|c| c.is_ascii_alphanumeric() || *c == '_')
}

/// `_statement(part, position)` from target_memory_repairs.
pub fn statement(part: &View, position: usize) -> bool {
    let prefix = rstrip(slice(&part.clean, part.opening + 1, position));
    match prefix.last() {
        None => true,
        Some(c) if ";{}".contains(*c) => true,
        _ => re(&format!(r"(?:^|[;{{}}])\s*{IDENT}\s*:$")).search(prefix, 0).is_some(),
    }
}

/// `_context(...)`'s result: the view, the parameters `(type, name)` (`None` for one that is not a plain `type name`), the declarations.
#[derive(Clone)]
pub struct Data {
    pub part: View,
    pub params: Vec<Option<(Text, Text)>>,
    pub declarations: BTreeMap<Text, Vec<(Text, usize)>>,
    pub header: Text,
}

/// `_context(source, name, header)`.
/// Kept in the source's shared index (`crate::index`): many repairs ask it about the same function.
pub fn context(source: &[char], name: &[char], header: &[char]) -> Option<Data> {
    let key: String = "target_conversion_order_repairs.context".chars().chain(std::iter::once('\u{0}')).chain(name.iter().copied()).chain(std::iter::once('\u{0}')).chain(header.iter().copied()).collect();
    crate::index::cached(source, &key, || context_uncached(source, name, header))
}

fn context_uncached(source: &[char], name: &[char], header: &[char]) -> Option<Data> {
    let part = plain_repair_view(source, name, header)?;
    if re_m(r"\b(?:setjmp|longjmp)\b|^\s*#\s*(?:if|elif|else|undef)\b").search(part.body(), 0).is_some() {
        return None;
    }
    let start = find(source, name)?.0;
    let region = slice(&part.clean, start, part.opening);
    let signature = re(&format!(r"\b{}\s*\(([^()]*)\)\s*$", st(&escape(name)))).search(region, 0)?;
    let args = group(region, &signature, 1);
    let mut params = vec![];
    for (a, b) in split_args(args) {
        let text = slice(args, a, b);
        params.push(full(&format!(r"\s*({})\s+({IDENT})\s*", types()), text).map(|m| (group(text, &m, 1).to_vec(), group(text, &m, 2).to_vec())));
    }
    let mut declarations: BTreeMap<Text, Vec<(Text, usize)>> = BTreeMap::new();
    let body = part.body();
    for m in finditer(&re(&format!(r"\b({})\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*(?=[;=])", types())), body, 0, body.len()) {
        let pos = part.opening + 1 + m[0].unwrap();
        if !statement(&part, pos) {
            continue;
        }
        let ty = group(body, &m, 1).to_vec();
        for v in re(IDENT).find_all(group(body, &m, 2)) {
            declarations.entry(group(group(body, &m, 2), &v, 0).to_vec()).or_default().push((ty.clone(), pos));
        }
    }
    for p in params.iter().flatten() {
        declarations.entry(p.1.clone()).or_default().push((p.0.clone(), part.opening));
    }
    Some(Data { part, params, declarations, header: header.to_vec() })
}

/// `_local(data, var, types, pos)`.
pub fn local(data: &Data, var: &[char], kinds: &str, pos: usize) -> bool {
    let part = &data.part;
    let Some(defs) = data.declarations.get(var) else { return false };
    if defs.len() != 1 || escaped(part.body(), var) {
        return false;
    }
    let (typ, start) = &defs[0];
    let v = st(var);
    if re(&format!(r"(?:^|[;{{}}]|\bfor\s*\()\s*(?:{IDENT}\s+)+\*+\s*{v}\b")).search(part.body(), 0).is_some() {
        return false;
    }
    let declared = re(&format!(r"(?:^|[;{{}}]|\bfor\s*\()\s*((?:{IDENT}\s+)+){v}\s*(?=[=;\[])")).find_all(part.body());
    for d in declared {
        let t = super::wave3_m_util::strip(group(part.body(), &d, 1));
        if t != cs("return").as_slice() && full(&types(), t).is_none() {
            return false;
        }
    }
    full(kinds, typ).is_some() && (*start == part.opening || in_scope(part, *start, pos))
}

pub fn result(family: &str, part: &View, changes: &[Edit]) -> Vec<(String, Text)> {
    vec![(family.to_string(), edit(&part.source, changes))]
}

/// `inequality(data, witnesses)`; `None` where Python raises.
pub fn inequality(data: &Data, witnesses: &BTreeSet<(Text, i128)>) -> Option<Vec<(String, Text)>> {
    let part = &data.part;
    let c = &part.clean;
    let xor = format!(r"({IDENT})\s*=\s*({IDENT})\s*\^\s*({NUMBER})\s*;");
    let call = format!(r"(({IDENT})\s*\([^;{{}}]*\)\s*;)");
    // pattern 1 groups: remove 1, tmp 2, word 3, imm 4, test 5, call 6, callee 7
    let p1 = format!(r"({xor})\s*if\s*\(\s*!?\s*({IDENT})\s*\)\s*\{{\s*{call}\s*\}}");
    // pattern 2 groups: test 1, call 2, callee 3, remove 4, tmp 5, word 6, imm 7, elsearm 8
    let p2 = format!(r"if\s*\(\s*!?\s*({IDENT})\s*\)\s*\{{\s*{call}\s*({xor})\s*\}}\s*(else\s*\{{\s*\5\s*=\s*\6\s*\^\s*\7\s*;\s*\}})");
    // (pattern, remove, tmp, word, imm, test, call, callee, elsearm)
    let layouts = [(p1, 1, 2, 3, 4, 5, 6, 7, 0), (p2, 4, 5, 6, 7, 1, 2, 3, 8)];
    for (pattern, remove, tmp, word, imm, test, call_g, callee, elsearm) in layouts {
        for hit in finditer(&re(&pattern), c, part.opening + 1, part.end - 1) {
            let (w, t) = (group(c, &hit, word), group(c, &hit, tmp));
            let value = integer(group(c, &hit, imm))?;
            let hs = hit[0].unwrap();
            if !witnesses.contains(&(group(c, &hit, callee).to_vec(), value)) || w == t || group(c, &hit, test) == t || !statement(part, hs) {
                continue;
            }
            if block_path(part, hs) != vec![part.opening] || ![w, t].iter().all(|v| local(data, v, WORD, hs)) || refs(group(c, &hit, call_g), t) {
                continue;
            }
            let he = hit[1].unwrap();
            let rest = slice(c, he, part.end);
            let Some(tail) = re(&format!(r"\s*(?:return\s+|{IDENT}\s*=\s*)({}\s*!=\s*0[uU]?)\s*;", st(t))).match_at(rest, 0) else { continue };
            let expr = span(&tail, 1);
            if refs(slice(c, he + tail[1].unwrap(), part.end), t) {
                continue;
            }
            let rm = span(&hit, remove);
            let mut changes: Vec<Edit> = vec![(rm.0, rm.1, vec![]), (he + expr.0, he + expr.1, cs(&format!("{} != {}", st(w), st(group(c, &hit, imm)))))];
            if elsearm != 0 {
                let e = span(&hit, elsearm);
                changes.push((e.0, e.1, vec![]));
            }
            return Some(result("conditional_call_inequality", part, &changes));
        }
    }
    Some(vec![])
}

/// `argument_carriers(data, positions)`.
pub fn argument_carriers(data: &Data, positions: &[usize]) -> Vec<(String, Text)> {
    let part = &data.part;
    let c = &part.clean;
    let params = &data.params;
    if positions.is_empty() || *positions.iter().max().unwrap() >= params.len() || !positions.iter().all(|&i| params[i].is_some()) {
        return vec![];
    }
    let carriers: Vec<&Text> = positions.iter().map(|&i| &params[i].as_ref().unwrap().1).collect();
    let conversion = re(&format!(r"(?:({SIGNED})\s+)?({IDENT})\s*=\s*\(\s*{SIGNED}\s*\)\s*({IDENT})\s*;"));
    for first in finditer(&conversion, c, part.opening + 1, part.end - 1) {
        if !statement(part, first[0].unwrap()) {
            continue;
        }
        let mut hits = vec![first];
        for _ in &carriers[1..] {
            let last_end = hits.last().unwrap()[1].unwrap();
            let rest = slice(c, last_end, part.end);
            let skip = rest.iter().take_while(|&&ch| crate::scan::py_isspace(ch)).count();
            match conversion.match_at(&c[..part.end.min(c.len())], last_end + skip) {
                Some(h) => hits.push(h),
                None => break,
            }
        }
        if hits.len() != carriers.len() {
            continue;
        }
        let destinations: Vec<&[char]> = hits.iter().map(|h| group(c, h, 2)).collect();
        let tail = slice(c, hits.last().unwrap()[1].unwrap(), part.end.saturating_sub(1));
        let distinct: BTreeSet<&[char]> = destinations.iter().copied().collect();
        let first_start = hits[0][0].unwrap();
        if distinct.len() != hits.len() || destinations.iter().any(|d| carriers.iter().any(|k| k.as_slice() == *d)) {
            continue;
        }
        if carriers.iter().any(|p| !local(data, p, SIGNED, first_start) || refs(tail, p))
            || hits.iter().any(|h| !local(data, group(c, h, 3), F32, h[0].unwrap()))
            || hits.iter().any(|h| span_empty(h, 1) && !local(data, group(c, h, 2), SIGNED, h[0].unwrap()))
        {
            continue;
        }
        let Some(pack) = full(r"\s*return\s+([^;{}]+);\s*", tail) else { continue };
        let body = group(tail, &pack, 1);
        if re(r"<<|\|").search(body, 0).is_none() || full(r"[\w\s()<>|&^~+-]+", body).is_none() {
            continue;
        }
        if !destinations.iter().all(|v| refs(body, v)) || re(&format!(r"{IDENT}\s*\(")).search(body, 0).is_some() {
            continue;
        }
        let mut mapped: Vec<(&[char], &Text)> = vec![];
        for (d, k) in destinations.iter().zip(carriers.iter()) {
            match mapped.iter_mut().find(|(x, _)| x == d) {
                Some(slot) => slot.1 = k,
                None => mapped.push((d, k)),
            }
        }
        let expr = sub_with(&re(IDENT), body, |t, m| {
            let word = &t[m[0].unwrap()..m[1].unwrap()];
            mapped.iter().find(|(x, _)| *x == word).map_or(word.to_vec(), |(_, k)| (*k).clone())
        });
        let mut changes: Vec<Edit> = hits
            .iter()
            .zip(carriers.iter())
            .map(|(h, p)| (h[0].unwrap(), h[1].unwrap(), cs(&format!("{} = (int){};", st(p), st(group(c, h, 3))))))
            .collect();
        let base = hits.last().unwrap()[1].unwrap();
        let ps = span(&pack, 1);
        changes.push((base + ps.0, base + ps.1, expr));
        return result("float_to_int_argument_carriers", part, &changes);
    }
    vec![]
}

fn span_empty(m: &Caps, k: usize) -> bool {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}

/// `float_products(data, precision)`.
pub fn float_products(data: &Data, precision: &[char]) -> Vec<(String, Text)> {
    let part = &data.part;
    let c = &part.clean;
    let typ = if precision == ['s'] { F32 } else { F64 };
    let term = format!(r"-?\s*{IDENT}");
    let product = format!(r"{IDENT}\s*=\s*{term}\s*\*\s*{term}\s*;");
    let pair = re(&format!(r"({product})\s*({product})"));
    for hit in finditer(&pair, c, part.opening + 1, part.end - 1) {
        if !statement(part, hit[0].unwrap()) {
            continue;
        }
        let ids = |k: usize| -> Vec<Text> { let t = group(c, &hit, k); re(IDENT).find_all(t).iter().map(|m| group(t, m, 0).to_vec()).collect() };
        let (la, lb) = (ids(1), ids(2));
        let (a, left, b, right) = (&la[0], &la[1..], &lb[0], &lb[1..]);
        let mut both: Vec<&Text> = left.iter().collect();
        both.extend(right.iter());
        let left_set: BTreeSet<&Text> = left.iter().collect();
        let right_set: BTreeSet<&Text> = right.iter().collect();
        if a == b || both.iter().any(|x| *x == a || *x == b) || left_set.intersection(&right_set).count() != 1 {
            continue;
        }
        let hs = hit[0].unwrap();
        let mut every: Vec<&Text> = vec![a, b];
        every.extend(both);
        if !every.iter().all(|v| local(data, v, typ, hs)) {
            continue;
        }
        let (sa, sb) = (span(&hit, 1), span(&hit, 2));
        return result("independent_float_product_order", part, &[(sa.0, sa.1, part.source[sb.0..sb.1].to_vec()), (sb.0, sb.1, part.source[sa.0..sa.1].to_vec())]);
    }
    vec![]
}

/// `modulo_selector(data, divisors)`; `None` where Python raises.
pub fn modulo_selector(data: &Data, divisors: &BTreeSet<i128>) -> Option<Vec<(String, Text)>> {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(r"({IDENT})\s*=\s*(({IDENT})\s*\([^;{{}}]*\))\s*%\s*({NUMBER})\s*;\s*switch\s*\(\s*\1\s*\)"));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let (var, callee) = (group(c, &hit, 1), group(c, &hit, 3));
        let hs = hit[0].unwrap();
        if !statement(part, hs) || !divisors.contains(&integer(group(c, &hit, 4))?) || !local(data, var, WORD, hs) || refs(group(c, &hit, 2), var) || refs(slice(c, hit[1].unwrap(), part.end), var) {
            continue;
        }
        let mut hay = slice(c, 0, part.opening).to_vec();
        hay.extend_from_slice(&data.header);
        let declarations: Vec<Text> = re(&format!(r"\b({WORD})\s+{}\s*\([^{{}};]*\)\s*[;{{]", st(callee))).find_all(&hay).iter().map(|m| group(&hay, m, 1).to_vec()).collect();
        let signed = local(data, var, SIGNED, hs);
        let kind = if signed { SIGNED } else { UNSIGNED };
        if declarations.is_empty() || !declarations.iter().all(|t| full(kind, t).is_some()) {
            continue;
        }
        let n = group(c, &hit, 4);
        if n.iter().any(|&ch| ch == 'l' || ch == 'L') || (signed && n.iter().any(|&ch| ch == 'u' || ch == 'U')) {
            continue;
        }
        let replacement = format!("{} = {}; switch ({} %= {})", st(var), st(group(c, &hit, 2)), st(var), st(n));
        return Some(result("in_place_modulo_switch_selector", part, &[(hs, hit[1].unwrap(), cs(&replacement))]));
    }
    Some(vec![])
}

/// `ido_store(data, callees)`.
pub fn ido_store(data: &Data, callees: &BTreeSet<Text>) -> Vec<(String, Text)> {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(
        r"(({IDENT})->({IDENT})\s*=\s*{NUMBER}\s*;)\s*(\2->({IDENT})\s*=\s*({IDENT})\s*;)\s*({IDENT})\s*\("
    ));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let (base, constant, field_, arg, call) = (group(c, &hit, 2), group(c, &hit, 3), group(c, &hit, 5), group(c, &hit, 6), group(c, &hit, 7));
        let hs = hit[0].unwrap();
        if !statement(part, hs) || !callees.contains(call) || constant == field_ || !local(data, arg, WORD, hs) {
            continue;
        }
        let Some(record) = re(&format!(r"\bstruct\s+({IDENT})\s*\*\s*{}\b", st(base))).search(slice(c, 0, part.opening), 0) else { continue };
        let rname = group(slice(c, 0, part.opening), &record, 1).to_vec();
        if refs(part.body(), &rname) {
            continue;
        }
        let mut hay = data.header.clone();
        hay.push('\n');
        hay.extend_from_slice(c);
        let Some(fields) = re(&format!(r"\bstruct\s+{}\s*\{{([^{{}}]+)\}}", st(&rname))).search(&hay, 0) else { continue };
        let ftext = group(&hay, &fields, 1);
        if ![constant, field_].iter().all(|v| re(&format!(r"(?:^|;)\s*{WORD}\s+{}\s*;", st(v))).search(ftext, 0).is_some()) {
            continue;
        }
        let (sa, sb) = (span(&hit, 1), span(&hit, 4));
        return result("ido_reload_before_constant_store", part, &[(sa.0, sa.1, part.source[sb.0..sb.1].to_vec()), (sb.0, sb.1, part.source[sa.0..sa.1].to_vec())]);
    }
    vec![]
}

/// `reciprocal(data)`.
pub fn reciprocal(data: &Data) -> Vec<(String, Text)> {
    let part = &data.part;
    let c = &part.clean;
    let float_params: BTreeSet<&Text> = data.params.iter().flatten().filter(|p| full(F32, &p.0).is_some()).map(|p| &p.1).collect();
    for lp in re(r"\b(?:for|while)\s*\(").find_all(part.body()) {
        let start = part.opening + 1 + lp[0].unwrap();
        if !statement(part, start) || block_path(part, start) != vec![part.opening] {
            continue;
        }
        let test_end = close(c, part.opening + lp[1].unwrap(), '(', ')').filter(|&x| x != 0);
        let brace = test_end.and_then(|t| re(r"\s*\{").match_at(slice(c, t, part.end), 0));
        let end = match (test_end, &brace) {
            (Some(t), Some(b)) => close(c, t + b[1].unwrap() - 1, '{', '}').filter(|&x| x != 0),
            _ => None,
        };
        let (Some(test_end), Some(end)) = (test_end, end) else { continue };
        for var in &float_params {
            let expr = re(&format!(r"(\(\s*1\.0[fF]\s*/\s*{}\s*\))", st(var)));
            let hits = finditer(&expr, c, test_end, end);
            let body = sub(&expr, slice(c, test_end, end), &[]);
            if hits.is_empty() || !local(data, var, F32, start) || refs(&body, var) || refs(slice(c, start, test_end), var) || refs(slice(c, end, part.end), var) {
                continue;
            }
            let test = slice(c, start, test_end);
            if full(&format!(r"for\s*\(\s*({IDENT})\s*=\s*0\s*;\s*\1\s*<\s*[1-9][0-9]*\s*;\s*(?:\1\+\+|\+\+\1)\s*\)"), test).is_none() {
                continue;
            }
            let v = st(var);
            let mut changes: Vec<Edit> = vec![(start, start, cs(&format!("{v} = 1.0f / {v}; ")))];
            changes.extend(hits.iter().map(|h| (h[0].unwrap(), h[1].unwrap(), (*var).clone())));
            return result("reciprocal_in_float_parameter", part, &changes);
        }
    }
    vec![]
}

/// `early_index(data, counts)`; `None` where Python raises.
pub fn early_index(data: &Data, counts: &BTreeSet<i128>) -> Option<Vec<(String, Text)>> {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(
        r"({IDENT})\s*=\s*\(\s*({F32})\s*\)\s*({IDENT}|\([^;{{}}]+\))\s*;\s*({IDENT})\s*=\s*({IDENT})\s*>>\s*({NUMBER})\s*;"
    ));
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let (dst, index, word, value) = (group(c, &hit, 1), group(c, &hit, 4), group(c, &hit, 5), group(c, &hit, 3));
        let hs = hit[0].unwrap();
        if !counts.contains(&integer(group(c, &hit, 6))?) || !statement(part, hs) {
            continue;
        }
        let distinct: BTreeSet<&[char]> = [dst, index, word].into_iter().collect();
        if distinct.len() != 3 || refs(value, index) || !local(data, dst, F32, hs) || !local(data, index, WORD, hs) || !local(data, word, UNSIGNED, hs) {
            continue;
        }
        if full(&format!(r"{IDENT}|\(\s*{IDENT}\s*&\s*{NUMBER}\s*\)"), value).is_none() {
            continue;
        }
        let first = re(IDENT).search(value, 0).unwrap();
        if !local(data, group(value, &first, 0), UNSIGNED, hs) || re(&format!(r"\[\s*{}\s*\]", st(index))).search(slice(c, hit[1].unwrap(), part.end), 0).is_none() {
            continue;
        }
        let text = format!("{} = {} >> {}; {} = ({}){};", st(index), st(word), st(group(c, &hit, 6)), st(dst), st(group(c, &hit, 2)), st(value));
        return Some(result("table_index_before_float_conversion", part, &[(hs, hit[1].unwrap(), cs(&text))]));
    }
    Some(vec![])
}

/// `table_offset(data, symbols)`; `None` where Python raises.
pub fn table_offset(data: &Data, symbols: &BTreeSet<Text>) -> Option<Vec<(String, Text)>> {
    let part = &data.part;
    let c = &part.clean;
    for symbol in symbols {
        let s = st(symbol);
        let mut hay = data.header.clone();
        hay.push('\n');
        hay.extend_from_slice(slice(c, 0, part.opening));
        let found: BTreeSet<Text> = re(&format!(r"\b(?:s8|signed\s+char)\s+{s}\s*\[\s*(?:{NUMBER})?\s*\]\s*\[\s*({NUMBER})\s*\]")).find_all(&hay).iter().map(|m| group(&hay, m, 1).to_vec()).collect();
        if found.len() != 1 {
            continue;
        }
        let stride = integer(found.iter().next().unwrap())?;
        if !(stride > 1 && stride <= 65535) || re(&format!(r"\b{s}\b\s*(?=[;=])")).search(part.body(), 0).is_some() {
            continue;
        }
        let pattern = re(&format!(r"\b{s}\s*\[\s*({IDENT})\s*\]\s*\[\s*({IDENT}|{NUMBER})\s*\]"));
        let hits = finditer(&pattern, c, part.opening + 1, part.end - 1);
        if hits.len() != 2 {
            continue;
        }
        let (p0, p1) = (block_path(part, hits[0][0].unwrap()), block_path(part, hits[1][0].unwrap()));
        if p0.is_empty() || p0 != p1 {
            continue;
        }
        let mut out = vec![];
        for hit in &hits {
            let (row, col, hs, he) = (group(c, hit, 1), group(c, hit, 2), hit[0].unwrap(), hit[1].unwrap());
            if !local(data, row, WORD, hs)
                || (full(IDENT, col).is_some() && !local(data, col, WORD, hs))
                || re(r"\s*(?:[+*/%&|^<>-]?=(?!=)|\+\+|--)").match_at(slice(c, he, c.len()), 0).is_some()
                || re(r"(?:&|\+\+|--|sizeof)\s*\(?\s*$").search(slice(c, 0, hs), 0).is_some()
            {
                return Some(vec![]);
            }
            let address = format!("((signed char *)&{s})[(long){} * {stride} + (long){}]", st(row), st(col));
            out.extend(result("one_strided_table_byte_offset", part, &[(hs, he, cs(&address))]));
        }
        return Some(out);
    }
    Some(vec![])
}

/// `signed_bound(data)`.
pub fn signed_bound(data: &Data) -> Vec<(String, Text)> {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(r"(\(?\s*({IDENT})\s*-\s*({IDENT})\s*\)?)\s*(?:<=|>=|<|>)\s*({IDENT})\b(?=\s*(?:[);]|&&|\|\|))"));
    let either = format!("(?:{S64}|{U64})");
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let expr = group(c, &hit, 1);
        let hs = hit[0].unwrap();
        let count = |ch: char| expr.iter().filter(|&&x| x == ch).count();
        if count('(') != count(')') || !local(data, group(c, &hit, 4), S64, hs) {
            continue;
        }
        if !(local(data, group(c, &hit, 2), &either, hs) && local(data, group(c, &hit, 3), &either, hs)) || !(local(data, group(c, &hit, 2), U64, hs) || local(data, group(c, &hit, 3), U64, hs)) {
            continue;
        }
        let prefix = slice(c, part.opening + 1, hs);
        if re(r"(?:\bif\s*\(|\breturn|(?<![=!<>])=)\s*$").search(prefix, 0).is_none() {
            continue;
        }
        let e = span(&hit, 1);
        return result("signed_high_word_bound", part, &[(e.0, e.1, cs(&format!("(long long)({})", st(expr))))]);
    }
    vec![]
}

/// `named_bias(data, symbols)`.
pub fn named_bias(data: &Data, symbols: &BTreeSet<Text>) -> Vec<(String, Text)> {
    let part = &data.part;
    let c = &part.clean;
    let pattern = re(&format!(r"({IDENT})\s*=\s*\(\s*{F64}\s*\)\s*({IDENT})\s*;"));
    for symbol in symbols {
        let s = st(symbol);
        let mut hay = data.header.clone();
        hay.push('\n');
        hay.extend_from_slice(slice(c, 0, part.opening));
        if re(&format!(r"\bextern\s+const\s+{F64}\s+{s}\s*;")).search(&hay, 0).is_none() || refs(part.body(), symbol) {
            continue;
        }
        let mut changes: Vec<Edit> = vec![];
        for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
            let (dst, word, hs) = (group(c, &hit, 1), group(c, &hit, 2), hit[0].unwrap());
            if statement(part, hs) && local(data, dst, F64, hs) && local(data, word, UNSIGNED, hs) {
                let temp = fresh(&part.source, &data.header, "repair_signed_word");
                let (d, w) = (st(dst), st(word));
                let replacement = format!("{{ int {temp} = (int){w}; {d} = (double){temp}; if ({temp} < 0) {{ {d} += {s}; }} }}");
                changes.push((hs, hit[1].unwrap(), cs(&replacement)));
            }
        }
        if !changes.is_empty() {
            changes.truncate(4);
            return result("named_unsigned_double_bias", part, &changes);
        }
    }
    vec![]
}

/// A repair with its arguments (what Python passes as `(repair, args)`).
pub enum Evidence {
    Inequality(BTreeSet<(Text, i128)>),
    ArgumentCarriers(Vec<usize>),
    FloatProducts(Text),
    ModuloSelector(BTreeSet<i128>),
    IdoStore(BTreeSet<Text>),
    Reciprocal,
    EarlyIndex(BTreeSet<i128>),
    TableOffset(BTreeSet<Text>),
    SignedBound,
    NamedBias(BTreeSet<Text>),
}

/// `variants(source, name, header, evidence)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char], evidence: &[Evidence]) -> Option<Vec<(String, Text)>> {
    if evidence.is_empty() {
        return Some(vec![]);
    }
    let Some(data) = context(source, name, header) else { return Some(vec![]) };
    let mut out = vec![];
    for e in evidence {
        out.extend(match e {
            Evidence::Inequality(w) => inequality(&data, w)?,
            Evidence::ArgumentCarriers(p) => argument_carriers(&data, p),
            Evidence::FloatProducts(p) => float_products(&data, p),
            Evidence::ModuloSelector(d) => modulo_selector(&data, d)?,
            Evidence::IdoStore(c) => ido_store(&data, c),
            Evidence::Reciprocal => reciprocal(&data),
            Evidence::EarlyIndex(c) => early_index(&data, c)?,
            Evidence::TableOffset(s) => table_offset(&data, s)?,
            Evidence::SignedBound => signed_bound(&data),
            Evidence::NamedBias(s) => named_bias(&data, s),
        });
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    let repair = name.strip_prefix("target_conversion_order_repairs.")?;
    let ni = || Some("ni".to_string());
    let wants = match repair {
        "reciprocal" | "signed_bound" => 3,
        "inequality" | "argument_carriers" | "float_products" | "modulo_selector" | "ido_store" | "early_index" | "table_offset" | "named_bias" => 4,
        _ => return None,
    };
    if a.len() != wants || a.iter().any(|x| *x == "none") {
        return ni();
    }
    let int_set = |s: &str| -> Option<BTreeSet<i128>> {
        if !s.starts_with('[') {
            return None;
        }
        items(s).iter().map(|x| x.parse::<i128>().ok()).collect()
    };
    let text_set = |s: &str| -> Option<BTreeSet<Text>> {
        if !s.starts_with('[') {
            return None;
        }
        let set: BTreeSet<Text> = items(s).iter().map(|x| text(x)).collect();
        if set.iter().all(|t| plain(t)) { Some(set) } else { None }
    };
    let evidence = match repair {
        "inequality" => {
            if !a[3].starts_with('[') {
                return ni();
            }
            let mut set = BTreeSet::new();
            for item in items(a[3]) {
                let parts = items(item);
                let (true, Some(n)) = (item.starts_with('[') && parts.len() == 2, parts.get(1).and_then(|x| x.parse::<i128>().ok())) else { return ni() };
                set.insert((text(parts[0]), n));
            }
            Some(Evidence::Inequality(set))
        }
        "argument_carriers" => {
            if !a[3].starts_with('[') {
                return ni();
            }
            items(a[3]).iter().map(|x| x.parse::<usize>().ok()).collect::<Option<Vec<_>>>().map(Evidence::ArgumentCarriers)
        }
        "float_products" => Some(Evidence::FloatProducts(text(a[3]))),
        "modulo_selector" => int_set(a[3]).map(Evidence::ModuloSelector),
        "ido_store" => text_set(a[3]).map(Evidence::IdoStore),
        "reciprocal" => Some(Evidence::Reciprocal),
        "early_index" => int_set(a[3]).map(Evidence::EarlyIndex),
        "table_offset" => text_set(a[3]).map(Evidence::TableOffset),
        "signed_bound" => Some(Evidence::SignedBound),
        "named_bias" => text_set(a[3]).map(Evidence::NamedBias),
        _ => None,
    };
    let Some(evidence) = evidence else { return ni() };
    Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &[evidence]) {
        Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
        None => "ni".into(),
    })
}
