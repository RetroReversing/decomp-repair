//! target_inline_storage_repairs.py: source candidates for measured inline, address, and storage differences.
//! The Python `variants(source, name, header, evidence)` takes `(repair function, argument)` pairs; a function object cannot cross
//! this boundary, so `dispatch` answers each repair under its own name: `target_inline_storage_repairs.<repair>(source, name,
//! header[, argument])` is Python's `variants(source, name, header, [(<repair>, argument)])` (the repairs that ignore their
//! argument take none; `narrow_arm_calls` takes the `{width: {(callee, position)}}` dict as a list of pairs). A symbol that is not a
//! plain identifier (Python interpolates it into a regex unescaped), a literal Python's `int` rejects (or beyond `i128`), and a
//! float-bit pattern Python's `struct` rejects are handed back (`None`, `ni`).
use super::compiler_phase_repairs::fresh;
use super::csource::{blank, sub};
use super::integer_repair_support::{edit, integer, split_args, View, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, in_scope, visible};
use super::pattern_repairs::{close, finditer, group, re, slice, span, find_text, Edit};
use super::target_conversion_order_repairs::{context, local, plain, refs, result, statement, Data, F32, SIGNED, UNSIGNED, WORD};
use super::target_guard_width_repairs::{fields_ok, BYTE};
use super::wave21a_util::encode;
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Out = Vec<(String, Text)>;

const SHORT: &str = r"(?:s16|(?:signed\s+)?short(?:\s+int)?)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn has(pattern: &str, t: &[char]) -> bool {
    re(pattern).search(t, 0).is_some()
}
fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|x| **x == c).count()
}

/// `shared_signed_return(data, _evidence)`.
pub fn shared_signed_return(data: &Data) -> Out {
    let part = &data.part;
    let header = &data.header;
    let helper = re(&format!(r"\bstatic\s+(?:inline|__inline__)\s+{SIGNED}\s+({IDENT})\s*\([^{{}};]*\)\s*{{"));
    for hit in finditer(&helper, &part.clean, 0, part.opening) {
        let (hs, he) = span(&hit, 0);
        let Some(end) = close(&part.clean, he - 1, '{', '}') else { continue };
        if end == 0 || end >= part.opening {
            continue;
        }
        let callee = st(group(&part.clean, &hit, 1));
        let mut ctx = blank(header);
        ctx.push('\n');
        ctx.extend_from_slice(slice(&part.clean, 0, hs));
        ctx.push('\n');
        ctx.extend_from_slice(slice(&part.clean, end, part.clean.len()));
        let cast = format!(r"\(\s*{SHORT}\s*\)\s*{callee}\s*\(");
        if !has(&cast, part.body()) {
            continue;
        }
        let stripped = sub(&re(&cast), &ctx, &cs("("));
        if has(&format!(r"\b{callee}\b"), &stripped) {
            continue;
        }
        let body = slice(&part.clean, he, end - 1);
        let fail = finditer(&re(r"\bif\s*\([^;{}]+\)\s*(?:{\s*)?(return\s+0\s*;)\s*(?:})?"), body, 0, body.len());
        let finals = re(&format!(r"\breturn\s+({IDENT}|{NUMBER})\s*;\s*$")).search(body, 0);
        let Some(fin) = finals else { continue };
        let (fs, fe) = span(&fin, 0);
        if fail.len() < 2
            || count(&body[..fs], '{') != count(&body[..fs], '}')
            || re(r"\breturn\b").find_all(body).len() != fail.len() + 1
        {
            continue;
        }
        if has(r"\b(?:goto|switch|do|while|for)\b|(?:^|[;{}])\s*\w+\s*:", body) {
            continue;
        }
        let local_name = fresh(&part.source, header, "repair_status");
        let label = fresh(&part.source, header, "repair_return");
        let mut changes: Vec<Edit> = vec![(he, he, cs(&format!(" int {local_name}; ")))];
        for m in &fail {
            let (a, b) = span(m, 1);
            changes.push((he + a, he + b, cs(&format!("{{ {local_name} = 0; goto {label}; }}"))));
        }
        let value = st(group(body, &fin, 1));
        changes.push((he + fs, he + fe, cs(&format!("{local_name} = {value}; {label}: return (short){local_name}; "))));
        return result("inline_shared_signed_halfword_return", part, &changes);
    }
    vec![]
}

/// `split_byte_address(data, _evidence)`.
pub fn split_byte_address(data: &Data) -> Out {
    let part = &data.part;
    let pattern = re(&format!(
        r"(return\s+|{IDENT}\s*=\s*)\*\s*\(\s*({IDENT})\s*\+\s*(\(?\s*({IDENT})\s*(?:\*|<<)\s*{NUMBER}\s*\)?)\s*\)\s*;"
    ));
    for hit in finditer(&pattern, &part.clean, part.opening + 1, part.end - 1) {
        let (hs, he) = span(&hit, 0);
        let base = group(&part.clean, &hit, 2);
        let b = st(base);
        let types: Vec<Text> = re(&format!(r"\b((?:const\s+)?{BYTE}|(?:const\s+)?(?:signed\s+)?char)\s*\*\s*{b}\s*(?=[,);])"))
            .find_all(slice(&part.clean, 0, hs))
            .iter()
            .map(|m| group(&part.clean, m, 1).to_vec())
            .collect();
        let offset = group(&part.clean, &hit, 3);
        if types.len() != 1
            || !statement(part, hs)
            || !local(data, group(&part.clean, &hit, 4), WORD, hs)
            || count(offset, '(') != count(offset, ')')
            || escaped(part.body(), base)
        {
            continue;
        }
        let name = fresh(&part.source, &data.header, "repair_byte_address");
        let text = format!(
            "{{ {} *{name} = {b}; {name} += {}; {}*{name}; }}",
            st(&types[0]),
            st(offset),
            st(group(&part.clean, &hit, 1))
        );
        return result("split_indexed_byte_address", part, &[(hs, he, cs(&text))]);
    }
    vec![]
}

/// `reuse_dead_float(data, callees)`.
pub fn reuse_dead_float(data: &Data, callees: &BTreeSet<Text>) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let assign = re(&format!(r"({IDENT})\s*=\s*([^;{{}}]+);"));
    let hits: Vec<_> = finditer(&assign, c, part.opening + 1, part.end - 1).into_iter().filter(|m| statement(part, m[0].unwrap())).collect();
    let decl_at_head = |v: &[char]| data.declarations.get(v).map_or(false, |d| d[0].1 == part.opening);
    for (index, late) in hits.iter().enumerate() {
        let dst = group(c, late, 1);
        let (ls, le) = span(late, 0);
        if !local(data, dst, F32, ls) || decl_at_head(dst) || refs(group(c, late, 2), dst) {
            continue;
        }
        let suffix = slice(c, le, part.end - 1);
        let call = re(&format!(r"\s*(?:{IDENT}\s*=\s*)?({IDENT})\s*\([^;{{}}]*\)\s*;")).match_at(suffix, 0);
        let Some(call) = call else { continue };
        let (_, ce) = span(&call, 0);
        if !callees.contains(group(suffix, &call, 1)) || refs(slice(suffix, 0, ce), dst) || !refs(slice(suffix, ce, suffix.len()), dst) {
            continue;
        }
        let mut candidates: Out = vec![];
        for earlier in hits[..index].iter().rev() {
            let old = group(c, earlier, 1);
            let (es, ee) = span(earlier, 0);
            let middle = slice(c, ee, ls);
            if old == dst
                || refs(suffix, old)
                || refs(group(c, late, 2), old)
                || !local(data, old, F32, es)
                || !local(data, old, F32, ls)
                || decl_at_head(old)
                || !refs(middle, old)
                || refs(middle, dst)
                || has(r"[{}:]|\b(?:if|switch|for|do|while|goto|return)\b", middle)
                || has(&format!(r"\b{F32}\s+(?:\w+\s*,\s*)*{}\b", st(dst)), suffix)
            {
                continue;
            }
            let mut changes: Vec<Edit> = vec![(span(late, 1).0, span(late, 1).1, old.to_vec())];
            for m in re(&format!(r"\b{}\b", st(dst))).find_all(suffix) {
                let (ms, me) = (m[0].unwrap(), m[1].unwrap());
                if !has(r"(?:->|\.)\s*$", &suffix[..ms]) {
                    changes.push((le + ms, le + me, old.to_vec()));
                }
            }
            candidates.extend(result("reuse_dead_float_across_call", part, &changes));
            if candidates.len() == 2 {
                break;
            }
        }
        if !candidates.is_empty() {
            return candidates;
        }
    }
    vec![]
}

/// `unsigned_byte_entry(data, _evidence)`.
pub fn unsigned_byte_entry(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let shape = re(&format!(
        r"({IDENT})\s*=\s*0\s*;\s*if\s*\(\s*(!?\s*({IDENT})(?:\s*==\s*0)?)\s*\)\s*(?:{{\s*)?return(?:\s+[^;{{}}]+)?\s*;\s*(?:}}\s*)?"
    ));
    for hit in finditer(&shape, c, part.opening + 1, part.end - 1) {
        let (hs, he) = span(&hit, 0);
        let index = group(c, &hit, 1);
        let count_ = group(c, &hit, 3);
        let cn = st(count_);
        let test = group(c, &hit, 2);
        if count_ == index
            || !statement(part, hs)
            || !local(data, index, SIGNED, hs)
            || fullmatch(&[&cs(&format!(r"!\s*{cn}|{cn}\s*==\s*0"))], 0, test).is_none()
        {
            continue;
        }
        let Some(declaration) = re(&format!(r"\b{BYTE}\s+{cn}\s*(?=[=,;)])")).search(slice(c, 0, hs), 0) else { continue };
        if escaped(part.body(), count_)
            || re(&format!(r"\b(?:{BYTE}|{WORD})\s+\**\s*{cn}\b")).find_all(slice(c, 0, part.end)).len() != 1
            || !has(&format!(r"\b(?:for|do|while)\b[^{{}};]*|\b{}\s*\+\+", st(index)), slice(c, he, part.end))
        {
            continue;
        }
        let ds = declaration[0].unwrap();
        if ds > part.opening && !in_scope(part, ds, hs) {
            continue;
        }
        let (ts, te) = span(&hit, 2);
        return result("zero_index_unsigned_byte_entry", part, &[(ts, te, cs(&format!("{} >= {cn}", st(index))))]);
    }
    vec![]
}

/// `coordinate_blocks(data, _evidence)`.
pub fn coordinate_blocks(data: &Data) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let expr = re(&format!(r"({IDENT})\s*=\s*({IDENT})->({IDENT})\s*-\s*({IDENT})->({IDENT})\s*;"));
    let items = finditer(&expr, c, part.opening + 1, part.end - 1);
    for w in items.windows(3) {
        let (a, b, cc) = (&w[0], &w[1], &w[2]);
        let group3 = [a, b, cc];
        let dsts: BTreeSet<Text> = group3.iter().map(|m| group(c, m, 1).to_vec()).collect();
        let pairs: BTreeSet<(Text, Text)> = group3.iter().map(|m| (group(c, m, 2).to_vec(), group(c, m, 4).to_vec())).collect();
        let (ae, bs_, be, cs_) = (a[1].unwrap(), b[0].unwrap(), b[1].unwrap(), cc[0].unwrap());
        if !statement(part, a[0].unwrap())
            || !strip(slice(c, ae, bs_)).is_empty()
            || !strip(slice(c, be, cs_)).is_empty()
            || dsts.len() != 3
            || pairs.len() != 1
            || !group3.iter().all(|m| local(data, group(c, m, 1), F32, m[0].unwrap()))
        {
            continue;
        }
        let ok = [(2usize, 3usize), (4, 5)].iter().all(|&(side, field)| {
            let spec: Vec<(Text, String)> = group3.iter().map(|m| (group(c, m, field).to_vec(), F32.to_string())).collect();
            fields_ok(data, group(c, a, side), &spec)
        });
        if !ok {
            continue;
        }
        let changes: Vec<Edit> = group3
            .iter()
            .map(|m| {
                let (s, e) = span(m, 0);
                let mut t = cs("do { ");
                t.extend_from_slice(slice(&part.source, s, e));
                t.extend(cs(" } while (0);"));
                (s, e, t)
            })
            .collect();
        return result("coordinate_difference_scopes", part, &changes);
    }
    vec![]
}

/// `pointer_volatile(source, name, header, symbols)`; `None` when a symbol is not a plain identifier.
pub fn pointer_volatile(source: &[char], name: &[char], header: &[char], symbols: &BTreeSet<Text>) -> Option<Out> {
    let Some((part, ctx)) = visible(source, name, header) else { return Some(vec![]) };
    if symbols.iter().any(|s| !plain(s)) {
        return None;
    }
    let c = &part.clean;
    for symbol in symbols {
        let sy = st(symbol);
        let declarations = re(&format!(r"\bextern\s+((?:const\s+)?(?:struct\s+)?{IDENT})\s*\*\s*{sy}\s*;")).find_all(slice(c, 0, part.opening));
        if declarations.len() != 1
            || refs(header, symbol)
            || super::pattern_repairs::re_m(&format!(r"^\s*#\s*define\s+{sy}\b")).search(&ctx, 0).is_some()
        {
            continue;
        }
        let decl = &declarations[0];
        let base = group(c, decl, 1);
        let loaded = re(&format!(r"\*\s*\(\s*{}\s*\*\s*volatile\s*\*\s*\)\s*&\s*{sy}\b", st(&escape(base))));
        let sites = finditer(&loaded, c, part.opening + 1, part.end - 1);
        let mut other = slice(c, 0, decl[0].unwrap()).to_vec();
        other.extend_from_slice(slice(c, decl[1].unwrap(), part.opening));
        other.extend_from_slice(slice(c, part.end, c.len()));
        let assigned = re(r"\s*(?:=(?!=)|[+*/%&|^<>-]=|\+\+|--)");
        if sites.len() < 2
            || refs(&sub(&loaded, part.body(), &[]), symbol)
            || refs(&other, symbol)
            || sites.iter().any(|m| assigned.match_at(slice(c, m[1].unwrap(), c.len()), 0).is_some())
        {
            continue;
        }
        let from = span(decl, 1).1;
        let pos = find_text(c, symbol, from)?;
        let mut changes: Vec<Edit> = vec![(pos, pos, cs("volatile "))];
        changes.extend(sites.iter().map(|m| (m[0].unwrap(), m[1].unwrap(), symbol.clone())));
        return Some(vec![("direct_volatile_pointer_object".to_string(), edit(source, &changes))]);
    }
    Some(vec![])
}

fn split_commas(t: &[char]) -> Vec<&[char]> {
    t.split(|c| *c == ',').collect()
}

/// `narrow_arm_calls(data, profiles)`: `profiles` maps a width (8 or 16) to the `(callee, position)` pairs known to take it.
pub fn narrow_arm_calls(data: &Data, profiles: &BTreeMap<i128, BTreeSet<(Text, i128)>>) -> Out {
    let part = &data.part;
    let c = &part.clean;
    let header = &data.header;
    let pattern = re(r"if\s*\([^;{}]+\)\s*{([^{}]+)}\s*else\s*{([^{}]+)}");
    let narrow = r"(?:u8|u16|unsigned\s+(?:char|short))";
    let setup = re(&format!(r"\s*({IDENT})\s*=\s*\(\s*({narrow})\s*\)\s*({IDENT})\s*;"));
    let empty = BTreeSet::new();
    for hit in finditer(&pattern, c, part.opening + 1, part.end - 1) {
        let (hs, he) = span(&hit, 0);
        let arms: Vec<Option<Vec<Option<usize>>>> = [1usize, 2].iter().map(|k| setup.match_at(group(c, &hit, *k), 0)).collect();
        let (Some(a0), Some(a1)) = (&arms[0], &arms[1]) else { continue };
        let g = |k: usize, arm: &Vec<Option<usize>>, n: usize| group(group(c, &hit, k), arm, n).to_vec();
        let (dst, typ, value) = (g(1, a0, 1), g(1, a0, 2), g(1, a0, 3));
        if (dst.clone(), typ.clone(), value.clone()) != (g(2, a1, 1), g(2, a1, 2), g(2, a1, 3)) || !statement(part, hs) {
            continue;
        }
        if dst == value
            || ![&dst, &value].iter().all(|v| local(data, v, WORD, hs))
            || refs(slice(c, he, part.end), &dst)
        {
            continue;
        }
        let width: i128 = if typ == cs("u8") || typ == cs("unsigned char") { 8 } else { 16 };
        let callees = profiles.get(&width).unwrap_or(&empty);
        let mut changes: Vec<Edit> = vec![];
        let mut sequences: Vec<Vec<(Text, i128)>> = vec![];
        for (key, arm) in [(1usize, a0), (2, a1)] {
            let gtext = group(c, &hit, key);
            let gstart = span(&hit, key).0;
            let arm_end = arm[1].unwrap();
            let tail = &gtext[arm_end..];
            let offset = gstart + arm_end;
            let called = finditer(&re(&format!(r"\s*({IDENT})\s*\(([^();{{}}]*)\)\s*;")), tail, 0, tail.len());
            let joined: Text = called.iter().flat_map(|m| tail[m[0].unwrap()..m[1].unwrap()].iter().copied()).collect();
            if called.len() < 2 || strip(&joined) != strip(tail) {
                break;
            }
            let mut sequence: Vec<(Text, i128)> = vec![];
            let mut edits: Vec<Edit> = vec![(gstart + arm[0].unwrap(), offset, vec![])];
            for m in &called {
                let fnm = group(tail, m, 1);
                let mut hay = header.clone();
                hay.push('\n');
                hay.extend_from_slice(slice(c, 0, part.opening));
                let mut types: Vec<Text> = vec![];
                for t in re(&format!(r"\b{}\s*\(([^();{{}}]*)\)\s*;", st(fnm))).find_all(&hay) {
                    let t = group(&hay, &t, 1).to_vec();
                    if !types.contains(&t) {
                        types.push(t);
                    }
                }
                if types.len() != 1 {
                    break;
                }
                let args_text = group(tail, m, 2);
                let args = split_args(args_text);
                let formal = split_commas(&types[0]);
                let matches: Vec<(usize, usize, usize)> =
                    args.iter().enumerate().filter(|(_, (a, b))| strip(&args_text[*a..*b]) == &dst[..]).map(|(i, (a, b))| (i, *a, *b)).collect();
                if matches.len() != 1
                    || args.len() != formal.len()
                    || re(&format!(r"\b{}\b", st(&dst))).find_all(args_text).len() != 1
                {
                    break;
                }
                let (position, a, b) = matches[0];
                let key_pair = (fnm.to_vec(), position as i128);
                let ty = st(&typ);
                if !callees.contains(&key_pair) || fullmatch(&[&cs(&format!(r"\s*{ty}(?:\s+{IDENT})?\s*"))], 0, formal[position]).is_none() {
                    break;
                }
                let start = offset + span(m, 2).0;
                let mut rep = cs(&format!(" ({ty})"));
                rep.extend_from_slice(&value);
                edits.push((start + a, start + b, rep));
                sequence.push(key_pair);
            }
            if sequence.len() != called.len() {
                break;
            }
            changes.extend(edits);
            sequences.push(sequence);
        }
        if sequences.len() == 2 && sequences[0] == sequences[1] {
            return result("narrow_index_at_calls_in_both_arms", part, &changes);
        }
    }
    vec![]
}

/// `missing_noop_case(data, values)`; `None` where Python's `int` rejects a case label.
pub fn missing_noop_case(data: &Data, values: &BTreeSet<i128>) -> Option<Out> {
    let part = &data.part;
    let c = &part.clean;
    let region = slice(c, part.opening + 1, part.end - 1);
    for sw in re(&format!(r"\bswitch\s*\(\s*{IDENT}\s*\)\s*{{")).find_all(region) {
        let opening = part.opening + sw[1].unwrap();
        let Some(end) = close(c, opening, '{', '}') else { continue };
        if end == 0 {
            continue;
        }
        let body = slice(c, opening + 1, end - 1);
        if has(r"\bswitch\b", body) {
            continue;
        }
        let default = re(r"\bdefault\s*:\s*break\s*;").search(body, 0);
        let mut cases = BTreeSet::new();
        for m in re(&format!(r"\bcase\s+({NUMBER})\s*:")).find_all(body) {
            cases.insert(integer(group(body, &m, 1))?);
        }
        let Some(default) = default else { continue };
        if cases.len() > 5 {
            continue;
        }
        for value in values.difference(&cases) {
            if !cases.contains(&(value + 1)) || !cases.contains(&(value + 2)) {
                continue;
            }
            let pos = opening + 1 + default[0].unwrap();
            return Some(result("explicit_noop_switch_case", part, &[(pos, pos, cs(&format!("case {value}: ")))]));
        }
    }
    Some(vec![])
}

/// `multiply_constant(data, values)`; `None` where Python's `int` rejects a literal.
pub fn multiply_constant(data: &Data, values: &BTreeSet<i128>) -> Option<Out> {
    let part = &data.part;
    let c = &part.clean;
    let region = slice(c, part.opening + 1, part.end - 1);
    for value in values {
        let mut matches: Vec<Vec<Option<usize>>> = vec![];
        for m in re(&format!(r"\b({IDENT})\s*\*\s*({NUMBER})\b")).find_all(region) {
            let absolute = part.opening + 1 + m[0].unwrap();
            let konst = group(region, &m, 2);
            if integer(konst)? == *value && !has("[lL]", konst) && local(data, group(region, &m, 1), WORD, absolute) {
                let before = slice(c, part.opening + 1, absolute);
                let before = match before.iter().rposition(|x| *x == ';') {
                    Some(p) => &before[p + 1..],
                    None => before,
                };
                if has(r"\b(?:case|sizeof|_Static_assert)\b|\[", before) {
                    continue;
                }
                matches.push(m);
            }
        }
        let consts: BTreeSet<Text> = matches.iter().map(|m| group(region, m, 2).to_vec()).collect();
        if matches.len() < 3 || consts.len() != 1 {
            continue;
        }
        let name = fresh(&part.source, &data.header, "repair_multiplier");
        let spelling = group(region, &matches[0], 2).to_vec();
        let lower = st(&spelling).to_lowercase();
        let typ = if lower.ends_with('u') { "unsigned int" } else { "int" };
        let mut changes: Vec<Edit> = vec![(part.opening + 1, part.opening + 1, cs(&format!(" {typ} {name} = {}; ", st(&spelling))))];
        for m in &matches {
            let (a, b) = span(m, 2);
            changes.push((part.opening + 1 + a, part.opening + 1 + b, cs(&name)));
        }
        return Some(result("shared_literal_multiplier", part, &changes));
    }
    Some(vec![])
}

/// Python's `format(value, '.9g')` for a finite `f32` widened to a double.
fn g9(v: f64) -> String {
    let e = format!("{:.8e}", v);
    let (mant, exp) = e.split_once('e').unwrap();
    let x: i32 = exp.parse().unwrap();
    let trim = |s: &str| -> String {
        if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() }
    };
    if x < -4 || x >= 9 {
        format!("{}e{}{:02}", trim(mant), if x < 0 { '-' } else { '+' }, x.abs())
    } else {
        trim(&format!("{:.*}", (8 - x) as usize, v))
    }
}

/// `float_bits(data, values)`; `None` where Python raises (`int`, `to_bytes`, or `struct.pack` overflow).
pub fn float_bits(data: &Data, values: &BTreeSet<i128>) -> Option<Out> {
    let part = &data.part;
    let c = &part.clean;
    let shape = re(&format!(r"\*\s*\(\s*{UNSIGNED}\s*\*\s*\)\s*&\s*({IDENT})->({IDENT})\s*=\s*({NUMBER})\s*;"));
    for hit in finditer(&shape, c, part.opening + 1, part.end - 1) {
        let bits = integer(group(c, &hit, 3))?;
        let (hs, he) = span(&hit, 0);
        let (p, f) = (group(c, &hit, 1), group(c, &hit, 2));
        if !values.contains(&bits) || !statement(part, hs) || !fields_ok(data, p, &[(f.to_vec(), F32.to_string())]) {
            continue;
        }
        if !(0..=0xFFFF_FFFF).contains(&bits) {
            return None;
        }
        let value = f32::from_bits(bits as u32);
        if !value.is_finite() {
            continue;
        }
        let mut literal = g9(value as f64);
        if !literal.contains('.') && !literal.contains('e') {
            literal.push_str(".0");
        }
        let back: f64 = literal.parse().ok()?;
        let packed = back as f32;
        if packed.is_infinite() {
            return None;
        }
        if packed.to_bits() != bits as u32 {
            continue;
        }
        let text = format!("{}->{} = {literal}f;", st(p), st(f));
        return Some(result("typed_float_literal_store", part, &[(hs, he, cs(&text))]));
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    let repair = name.strip_prefix("target_inline_storage_repairs.")?;
    let wants = match repair {
        "shared_signed_return" | "split_byte_address" | "unsigned_byte_entry" | "coordinate_blocks" => 3,
        "reuse_dead_float" | "pointer_volatile" | "missing_noop_case" | "multiply_constant" | "float_bits" | "narrow_arm_calls" => 4,
        _ => return None,
    };
    let ni = || Some("ni".to_string());
    if a.len() != wants || a.iter().any(|x| *x == "none") {
        return ni();
    }
    let (source, nm, header) = (text(a[0]), text(a[1]), text(a[2]));
    let enc = |r: Out| encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>());
    let text_set = |s: &str| -> Option<BTreeSet<Text>> {
        if !s.starts_with('[') {
            return None;
        }
        let mut out = BTreeSet::new();
        for i in items(s) {
            if i.starts_with('[') {
                return None;
            }
            out.insert(text(i));
        }
        Some(out)
    };
    let int_set = |s: &str| -> Option<BTreeSet<i128>> {
        if !s.starts_with('[') {
            return None;
        }
        items(s).iter().map(|x| x.parse::<i128>().ok()).collect()
    };
    if repair == "pointer_volatile" {
        let Some(set) = text_set(a[3]) else { return ni() };
        return Some(pointer_volatile(&source, &nm, &header, &set).map_or("ni".into(), enc));
    }
    // Every other repair runs on `_context`; with no context Python's `variants` answers nothing.
    let Some(data) = context(&source, &nm, &header) else { return Some(enc(vec![])) };
    let result = match repair {
        "shared_signed_return" => Some(shared_signed_return(&data)),
        "split_byte_address" => Some(split_byte_address(&data)),
        "unsigned_byte_entry" => Some(unsigned_byte_entry(&data)),
        "coordinate_blocks" => Some(coordinate_blocks(&data)),
        "reuse_dead_float" => text_set(a[3]).map(|s| reuse_dead_float(&data, &s)),
        "missing_noop_case" => int_set(a[3]).and_then(|s| missing_noop_case(&data, &s)),
        "multiply_constant" => int_set(a[3]).and_then(|s| multiply_constant(&data, &s)),
        "float_bits" => int_set(a[3]).and_then(|s| float_bits(&data, &s)),
        "narrow_arm_calls" => {
            if !a[3].starts_with('[') {
                return ni();
            }
            let mut profiles: BTreeMap<i128, BTreeSet<(Text, i128)>> = BTreeMap::new();
            for pair in items(a[3]) {
                let kv = items(pair);
                let (Some(w), true) = (kv.first().and_then(|x| x.parse::<i128>().ok()), kv.len() == 2 && kv[1].starts_with('[')) else { return ni() };
                let mut set = BTreeSet::new();
                for e in items(kv[1]) {
                    let fp = items(e);
                    let (true, Some(p)) = (fp.len() == 2, fp.get(1).and_then(|x| x.parse::<i128>().ok())) else { return ni() };
                    set.insert((text(fp[0]), p));
                }
                profiles.insert(w, set);
            }
            Some(narrow_arm_calls(&data, &profiles))
        }
        _ => None,
    };
    Some(result.map_or("ni".into(), enc))
}
