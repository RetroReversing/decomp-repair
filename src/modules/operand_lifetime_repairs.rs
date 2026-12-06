//! operand_lifetime_repairs.py: call argument positions and specific computed lifetimes. Public Python-named helpers
//! (`visible`, `typed_locals`, `escaped`, `plain_expression`, `in_scope`) are shared by the modules that import them.
//! `float_argument_order` answers `None` (ni) where Python raises: a `positions` entry that is not exactly two
//! non-negative indexes.
use super::call_lifetime_repairs::block_path;
use super::compiler_phase_repairs::fresh;
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, integer, split_args, view, View, IDENT, INTEGER};
use super::pattern_repairs::{close_paren, finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::HashSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

pub const FLOAT_ARGUMENTS: &str = "float_argument_evaluation_order";
pub const DIVIDE_SQUARE: &str = "in_place_float_divide_square";
pub const FINAL_OFFSET: &str = "final_indexed_store_offset";
/// `FLOAT`.
pub const FLOAT: &str = r"(?:f32|float|f64|double)";
const F32: [&str; 2] = ["float", "f32"];

fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn st(t: &[char]) -> String { t.iter().collect() }
fn last_in(t: &[char], set: &str) -> bool { match rstrip(t).last() { None => true, Some(c) => set.contains(*c) } }

/// `_visible(source, name, header)`: the view and the context text (header + function), `None` when asm/setjmp/include.
/// Kept in the source's shared index (`crate::index`): many repairs ask it about the same function.
pub fn visible(source: &[char], name: &[char], header: &[char]) -> Option<(View, Text)> {
    let key: String = "operand_lifetime_repairs.visible".chars().chain(std::iter::once('\u{0}')).chain(name.iter().copied()).chain(std::iter::once('\u{0}')).chain(header.iter().copied()).collect();
    crate::index::cached(source, &key, || visible_uncached(source, name, header))
}

fn visible_uncached(source: &[char], name: &[char], header: &[char]) -> Option<(View, Text)> {
    let part = view(source, name)?;
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#\s*include\b").search(&context, 0).is_some() { return None; }
    Some((part, context))
}

/// `_typed_locals(part, types)`: name -> (declared type text, offset), in dict insertion order.
/// Kept in the shared index of the view's source (`view_cached`): many repairs ask it about the same function.
pub fn typed_locals(part: &View, types: &str) -> Vec<(Text, (Text, usize))> {
    let key = format!("operand_lifetime_repairs.typed_locals\u{0}{}", types.to_string());
    super::integer_repair_support::view_cached(part, &key, || typed_locals_uncached(part, types))
}

fn typed_locals_uncached(part: &View, types: &str) -> Vec<(Text, (Text, usize))> {
    let mut result: Vec<(Text, (Text, usize))> = vec![];
    let body = part.body();
    for decl in re(&format!(r"\b({types})\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;")).find_all(body) {
        let offset = part.opening + 1 + decl[0].unwrap();
        if !last_in(slice(&part.clean, part.opening + 1, offset), ";{}") { continue; }
        let names = group(body, &decl, 2);
        for m in re(IDENT).find_all(names) {
            let n = names[m[0].unwrap()..m[1].unwrap()].to_vec();
            let count = re(&format!(r"\b(?:{types}|void|char|int|float|double)\s+\**\s*{}(?=\s*[,;=\[)])", esc(&n))).find_all(body).len();
            if count <= 1 && !result.iter().any(|(k, _)| *k == n) {
                result.push((n, (group(body, &decl, 1).to_vec(), offset)));
            } else {
                result.retain(|(k, _)| *k != n);
            }
        }
    }
    result
}

/// Lookup in `typed_locals`' result.
pub fn local<'a>(types: &'a [(Text, (Text, usize))], name: &[char]) -> Option<&'a (Text, usize)> {
    types.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

/// `_escaped(text, name)`: the address of `name` is taken in `text`.
pub fn escaped(text: &[char], name: &[char]) -> bool {
    re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{}\b", esc(name))).search(text, 0).is_some()
}

/// `_plain_expression(text, context)`.
pub fn plain_expression(text: &[char], context: &[char]) -> bool {
    if re(r"[=?;{},]|\b(?:volatile|sizeof|typeof)\b|\+\+|--|\b\w+\s*\(").search(text, 0).is_some() { return false; }
    let macros: HashSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(context).iter().map(|m| group(context, m, 1).to_vec()).collect();
    !re(IDENT).find_all(text).iter().any(|m| macros.contains(&text[m[0].unwrap()..m[1].unwrap()]))
}

/// `_in_scope(part, declaration, position)`.
pub fn in_scope(part: &View, declaration: usize, position: usize) -> bool {
    let path = block_path(part, declaration);
    let other = block_path(part, position);
    declaration < position && other.len() >= path.len() && other[..path.len()] == path[..]
}

fn clean_slice(part: &View, a: usize, b: usize) -> &[char] { slice(&part.clean, a, b) }

fn collect_names(text: &[char]) -> Vec<Text> {
    re(IDENT).find_all(text).iter().map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `float_argument_order(source, name, header, calls)`; `None` where Python raises.
pub fn float_argument_order(source: &[char], name: &[char], header: &[char], calls: &[(Text, Vec<isize>)]) -> Option<Vec<(String, Text)>> {
    run_order(source, name, header, calls).ok()
}

fn run_order(source: &[char], name: &[char], header: &[char], calls: &[(Text, Vec<isize>)]) -> R<Vec<(String, Text)>> {
    let Some((part, context)) = visible(source, name, header) else { return Ok(vec![]) };
    if re(r"\bvolatile\b").search(&context, 0).is_some() { return Ok(vec![]); }
    let types = typed_locals(&part, FLOAT);
    let mut result: Vec<(String, Text)> = vec![];
    let mut sorted: Vec<&(Text, Vec<isize>)> = calls.iter().collect();
    sorted.sort();
    let clean = &part.clean;
    for (callee, positions) in sorted {
        let call_re = re(&format!(r"(?<![.>\w]){}\s*\(", st(callee)));
        for call in finditer(&call_re, clean, part.opening + 1, part.end - 1) {
            let (call_start, call_end) = (span(&call, 0).0, span(&call, 0).1);
            let Some(end) = close_paren(clean, call_end - 1) else { continue };
            let args: Vec<(usize, usize)> = split_args(slice(clean, call_end, end - 1)).into_iter().map(|(a, b)| (a + call_end, b + call_end)).collect();
            let Some(&biggest) = positions.iter().max() else { return Err(()) };
            if biggest >= args.len() as isize { continue; }
            if positions.len() != 2 || positions.iter().any(|&p| p < 0) { return Err(()); }
            let (x, y) = (strip(clean_slice(&part, args[positions[0] as usize].0, args[positions[0] as usize].1)).to_vec(),
                          strip(clean_slice(&part, args[positions[1] as usize].0, args[positions[1] as usize].1)).to_vec());
            let (tx, ty) = (local(&types, &x), local(&types, &y));
            if let (Some(tx), Some(ty)) = (tx, ty) {
                if x != y && F32.contains(&st(&tx.0).as_str()) && F32.contains(&st(&ty.0).as_str()) {
                    let (xs, ys) = (st(&x), st(&y));
                    let pattern = re(&format!(r"({xs}\s*=(?!=)\s*[^;{{}}]+;)\s*({ys}\s*=(?!=)\s*[^;{{}}]+;)"));
                    let second_order = re(&format!(r"({ys}\s*=(?!=)\s*[^;{{}}]+;)\s*({xs}\s*=(?!=)\s*[^;{{}}]+;)"));
                    let from = (part.opening + 1).max(call_start.saturating_sub(500));
                    let mut options = finditer(&pattern, clean, from, call_start);
                    options.extend(finditer(&second_order, clean, from, call_start));
                    if !options.is_empty() {
                        let mut pair = &options[0];
                        for o in &options { if span(o, 0).0 > span(pair, 0).0 { pair = o; } }
                        let one = span(pair, 1);
                        let two = span(pair, 2);
                        let first_text = &clean[one.0..one.1];
                        let second_text = &clean[two.0..two.1];
                        let split = |t: &[char]| { let i = t.iter().position(|&c| c == '=').unwrap(); (t[..i].to_vec(), t[i + 1..].to_vec()) };
                        let (f0, f1) = split(first_text);
                        let (s0, s1) = split(second_text);
                        let (lhs, rhs) = (strip(&f0).to_vec(), strip(&s0).to_vec());
                        let between = slice(clean, span(pair, 0).1, call_start);
                        let ok = block_path(&part, span(pair, 0).0) == block_path(&part, call_start)
                            && last_in(slice(clean, part.opening + 1, span(pair, 0).0), ";{}")
                            && [&x, &y].iter().all(|v| in_scope(&part, local(&types, v).unwrap().1, span(pair, 0).0) && !escaped(part.body(), v))
                            && plain_expression(&f1[..f1.len() - 1], &context) && plain_expression(&s1[..s1.len() - 1], &context)
                            && re(&format!(r"\b{}\b", esc(&lhs))).search(&s1, 0).is_none()
                            && re(&format!(r"\b{}\b", esc(&rhs))).search(&f1, 0).is_none()
                            && re(&format!(r"[{{}}:]|\b(?:{xs}|{ys})\b")).search(between, 0).is_none();
                        if ok {
                            let new = edit(source, &[(one.0, one.1, source[two.0..two.1].to_vec()), (two.0, two.1, source[one.0..one.1].to_vec())]);
                            if !result.iter().any(|(_, s)| *s == new) {
                                result.push((FLOAT_ARGUMENTS.to_string(), new));
                                if result.len() >= 4 { return Ok(result); }
                            }
                            continue;
                        }
                    }
                }
            }
            // Stage two computed arguments only with an explicit float prototype, a standalone call, and plain operands.
            if !last_in(slice(clean, part.opening + 1, call_start), ";{}") { continue; }
            let Some(following) = re(r"\s*;").match_at(slice_from(clean, end), 0) else { continue };
            let mut context2 = blank(header);
            context2.push('\n');
            context2.extend_from_slice(slice(clean, 0, find(source, name).unwrap().0));
            let proto_re = re(&format!(r"\b{}\s*\(([^();{{}}]+)\)\s*;", st(callee)));
            let mut prototypes: Vec<Text> = vec![];
            for m in proto_re.find_all(&context2) { let p = group(&context2, &m, 1).to_vec(); if !prototypes.contains(&p) { prototypes.push(p); } }
            if prototypes.len() != 1 { continue; }
            let prototype: Vec<Text> = split_args(&prototypes[0]).into_iter().map(|(a, b)| strip(&prototypes[0][a..b]).to_vec()).collect();
            let fm = cs(&format!(r"(?:f32|float)(?:\s+{IDENT})?"));
            if prototype.len() != args.len() || positions.iter().any(|&i| fullmatch(&[&fm], 0, &prototype[i as usize]).is_none()) { continue; }
            if !args.iter().all(|&(a, b)| plain_expression(clean_slice(&part, a, b), &context)) { continue; }
            let arith = re(r"[+*/-]");
            if !(arith.search(&x, 0).is_some() && arith.search(&y, 0).is_some()) { continue; }
            let names: Vec<String> = positions.iter().map(|i| fresh(source, header, &format!("repair_arg_{i}"))).collect();
            let changes: Vec<(usize, usize, Text)> = positions.iter().zip(&names).map(|(&i, n)| (args[i as usize].0, args[i as usize].1, cs(&format!(" {n}")))).collect();
            let decls: Vec<String> = names.iter().zip([&x, &y]).map(|(n, e)| format!("float {n} = {};", st(e))).collect();
            let stop = end + span(&following, 0).1;
            let reversed: Vec<String> = decls.iter().rev().cloned().collect();
            for order in [&decls, &reversed] {
                let mut edits = vec![(call_start, call_start, cs(&format!("{{ {} ", order.join(" ")))), (stop, stop, cs(" }"))];
                edits.extend(changes.iter().cloned());
                result.push((FLOAT_ARGUMENTS.to_string(), edit(source, &edits)));
            }
            if result.len() >= 4 { result.truncate(4); return Ok(result); }
        }
    }
    Ok(result)
}

/// `divide_square(source, name, header, widths)`: `widths` is the text (or set) of the letters `s` and `d` allowed.
pub fn divide_square(source: &[char], name: &[char], header: &[char], widths: &[char]) -> Vec<(String, Text)> {
    let Some((part, context)) = visible(source, name, header) else { return vec![] };
    if re(r"\bvolatile\b").search(&context, 0).is_some() { return vec![]; }
    let types = typed_locals(&part, FLOAT);
    let pattern = re(&format!(r"({IDENT})\s*=(?!=)\s*({IDENT})\s*/\s*({IDENT}|\(\s*{IDENT}\s*[-+]\s*{IDENT}\s*\))\s*;"));
    let clean = &part.clean;
    let mut out = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end - 1) {
        let (h0, h1) = span(&hit, 0);
        let (q, x, den) = (group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).to_vec(), group(clean, &hit, 3).to_vec());
        let bad = [&q, &x].iter().any(|v| match local(&types, v) { None => true, Some(t) => escaped(part.body(), v) || !in_scope(&part, t.1, h0) });
        if bad { continue; }
        let (tq, tx) = (local(&types, &q).unwrap(), local(&types, &x).unwrap());
        let width = if F32.contains(&st(&tx.0).as_str()) { 's' } else { 'd' };
        if q == x || tq.0 != tx.0 || !widths.contains(&width) { continue; }
        if !plain_expression(&den, &context) || !last_in(slice(clean, part.opening + 1, h0), ";{}") { continue; }
        if re(&format!(r"\b{}\b", esc(&x))).search(slice(clean, h1, part.end), 0).is_some() || re(&format!(r"\b{}\b", esc(&q))).search(&den, 0).is_some() { continue; }
        let mut den_bad = false;
        for v in collect_names(&den) {
            match local(&types, &v) { Some(t) if t.0 == tx.0 && in_scope(&part, t.1, h0) => {}, _ => { den_bad = true; break; } }
        }
        if den_bad { continue; }
        let before = slice(clean, part.opening + 1, h0);
        let label_re = re(&format!(r"(?:^|[;{{}}])\s*({IDENT})\s*:"));
        let labels: HashSet<Text> = label_re.find_all(before).iter().map(|m| group(before, m, 1).to_vec()).collect();
        let tail = slice(clean, h1, part.end);
        let goto_re = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
        if goto_re.find_all(tail).iter().any(|m| labels.contains(group(tail, m, 1))) { continue; }
        let Some(statement) = re(r"\s*[^;{}]+;").match_at(tail, 0) else { continue };
        let stmt = &tail[..span(&statement, 0).1];
        let qs = esc(&q);
        let squares = re(&format!(r"\b{qs}\s*\*\s*{qs}\b")).find_all(stmt);
        if squares.len() != 1 || re(&format!(r"\b{qs}\b")).find_all(tail).len() != 2
            || re(r"\?|&&|\|\||\b(?:if|while|for|switch)\s*\(").search(stmt, 0).is_some() { continue; }
        let sq = span(&squares[0], 0);
        out.push((DIVIDE_SQUARE.to_string(), edit(source, &[
            (h0, h1, cs(&format!("{} /= {}; {} *= {};", st(&x), st(&den), st(&x), st(&x)))),
            (h1 + sq.0, h1 + sq.1, x.clone()),
        ])));
        if out.len() == 2 { break; }
    }
    out
}

/// `final_offset(source, name, header, strides)`.
pub fn final_offset(source: &[char], name: &[char], header: &[char], strides: &[i128]) -> Vec<(String, Text)> {
    let Some((part, context)) = visible(source, name, header) else { return vec![] };
    let types = typed_locals(&part, INTEGER);
    let initialize = re(&format!(r"({IDENT})\s*=(?!=)\s*({IDENT})\s*\*\s*({})\s*;", super::integer_repair_support::NUMBER));
    let clean = &part.clean;
    let mut out = vec![];
    for hit in finditer(&initialize, clean, part.opening + 1, part.end - 1) {
        let (h0, h1) = span(&hit, 0);
        let offset = group(clean, &hit, 1).to_vec();
        let ok_stride = match integer(group(clean, &hit, 3)) { Some(v) => strides.contains(&v), None => false };
        if !ok_stride || offset == group(clean, &hit, 2) { continue; }
        let Some(info) = local(&types, &offset) else { continue };
        if !in_scope(&part, info.1, h0) || escaped(part.body(), &offset) { continue; }
        let os = esc(&offset);
        let word = re(&format!(r"\b{os}\b"));
        if word.search(slice(clean, part.opening + 1, h0), 0).is_none() { continue; }
        let text = &clean[h0..h1];
        let eq = text.iter().position(|&c| c == '=').unwrap();
        if !plain_expression(&text[eq + 1..text.len() - 1], &context) { continue; }
        let store = re(&format!(r"\s*\*\s*\([^;{{}}=]+\*+\s*\)\s*\([^;{{}}=]*\+\s*{os}\s*\)\s*=(?!=)\s*[^;{{}}]+;"));
        let limited = &clean[..(part.end - 1).min(clean.len())];
        let (mut end, mut count) = (h1, 0);
        while count < 8 {
            let Some(following) = store.match_at(limited, end) else { break };
            end = span(&following, 0).1;
            count += 1;
        }
        let tail = slice(clean, end, part.end);
        if count < 3 || word.search(tail, 0).is_some() { continue; }
        let before = slice(part.body(), 0, h0.saturating_sub(part.opening + 1));
        let label_re = re(&format!(r"(?:^|[;{{}}])\s*({IDENT})\s*:"));
        let labels: HashSet<Text> = label_re.find_all(before).iter().map(|m| group(before, m, 1).to_vec()).collect();
        let goto_re = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
        if goto_re.find_all(tail).iter().any(|m| labels.contains(group(tail, m, 1))) { continue; }
        if re(&format!(r"#\s*define\s+[^\n]*\b{os}\b")).search(&context, 0).is_some() { continue; }
        if !last_in(slice(clean, part.opening + 1, h0), ";{}:") { continue; }
        let temp = fresh(source, header, "repair_insert_offset");
        let region = {
            let seg = slice(source, h0, end);
            let mut o: Text = vec![];
            let mut at = 0;
            for m in word.find_all(seg) { o.extend_from_slice(&seg[at..m[0].unwrap()]); o.extend(cs(&temp)); at = m[1].unwrap(); }
            o.extend_from_slice(&seg[at..]);
            o
        };
        let mut rep = cs(&format!("{{ {} ", st(&info.0)));
        rep.extend(region);
        rep.extend(cs(" }"));
        out.push((FINAL_OFFSET.to_string(), edit(source, &[(h0, end, rep)])));
        if out.len() == 2 { break; }
    }
    out
}

fn decode_calls(a: &str) -> Vec<(Text, Vec<isize>)> {
    use super::fmt::*;
    items(a).into_iter().map(|c| {
        let p = items(c);
        (text(p[0]), items(p[1]).into_iter().map(|x| int(x)).collect())
    }).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |v: &[(String, Text)]| list(v, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "operand_lifetime_repairs.float_argument_order" => Some(match float_argument_order(&text(a[0]), &text(a[1]), &text(a[2]), &decode_calls(a[3])) {
            Some(v) => out(&v),
            None => "ni".into(),
        }),
        "operand_lifetime_repairs.divide_square" => Some(out(&divide_square(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])))),
        "operand_lifetime_repairs.final_offset" => {
            let strides: Vec<i128> = items(a[3]).into_iter().map(|x| x.parse().unwrap()).collect();
            Some(out(&final_offset(&text(a[0]), &text(a[1]), &text(a[2]), &strides)))
        }
        _ => None,
    }
}

