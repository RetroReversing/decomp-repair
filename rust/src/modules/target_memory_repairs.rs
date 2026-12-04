//! target_memory_repairs.py: bounded rewrites for observed memory accesses and register lifetimes.
//! Public: [`volatile_postfix`], [`branch_offset`], [`split_decrement`], [`post_call_float_literal`], [`direct_timer`]
//! (each `(source, name, header, set)`, the set being symbols, callees or offsets). Complete. A symbol that is not a plain
//! identifier (Python interpolates it into a regex unescaped), a literal Python's `int` rejects and a `name` the
//! Python's `find` does not know (it raises) are handed back (`None`, `ni`).
use super::csource::find;
use super::integer_repair_support::{edit, integer, View, IDENT, INTEGER, NUMBER};
use super::operand_lifetime_repairs::{escaped, in_scope, local, plain_expression, typed_locals, visible, FLOAT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, span};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Out = Vec<(String, Text)>;

pub const POSTFIX: &str = "volatile_byte_postfix_reload";
pub const ARM_OFFSET: &str = "one_arm_scaled_offset";
pub const LOAD_DECREMENT: &str = "split_global_load_decrement";
pub const FLOAT_LITERAL: &str = "post_call_float_literal";
pub const TIMER: &str = "direct_countdown_field";
const WORD: &str = r"(?:s32|u32|int|unsigned(?:\s+int)?|signed(?:\s+int)?)";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String { t.iter().collect() }
fn plain(s: &[char]) -> bool { !s.is_empty() && s.iter().all(|c| c.is_ascii_alphanumeric() || *c == '_') }
fn ident_like(s: &[char]) -> bool { plain(s) && !s[0].is_ascii_digit() }

/// `_statement(part, position)`.
fn statement(part: &View, position: usize) -> bool {
    let prefix = rstrip(slice(&part.clean, part.opening + 1, position));
    match prefix.last() {
        None => true,
        Some(c) if ";{}".contains(*c) => true,
        _ => re(&format!(r"(?:^|[;{{}}])\s*{IDENT}\s*:$")).search(prefix, 0).is_some(),
    }
}

fn comma_free_replace(source: &[char], a: usize, b: usize, text: &str) -> Text { edit(source, &[(a, b, cs(text))]) }

/// `volatile_postfix(source, name, header, symbols)`.
pub fn volatile_postfix(source: &[char], name: &[char], header: &[char], symbols: &BTreeSet<Text>) -> Option<Out> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    if symbols.iter().any(|s| !plain(s)) { return None; }
    let mut out: Out = vec![];
    let from = find(source, name)?.0;
    for symbol in symbols {
        let s = st(symbol);
        if re(&format!(r"\bextern\s+(?:volatile\s+(?:u8|unsigned\s+char)|(?:u8|unsigned\s+char)\s+volatile)\s+{s}\s*;")).search(&context, 0).is_none() { continue; }
        if re(&format!(r"\b(?:{INTEGER})\s+\**\s*{s}\b")).search(&part.clean[from..], 0).is_some() || re(&format!(r"#\s*define\s+{s}\b")).search(&context, 0).is_some() { continue; }
        for hit in finditer(&re(&format!(r"\b{s}\s*\+=\s*(?:1[uU]?|0[xX]1[uU]?)\s*;")), &part.clean, part.opening + 1, part.end - 1) {
            if statement(&part, hit[0].unwrap()) {
                out.push((POSTFIX.to_string(), comma_free_replace(source, hit[0].unwrap(), hit[1].unwrap(), &format!("{s}++;"))));
                if out.len() == 2 { return Some(out); }
            }
        }
    }
    Some(out)
}

/// `branch_offset(source, name, header, symbols)`.
pub fn branch_offset(source: &[char], name: &[char], header: &[char], symbols: &BTreeSet<Text>) -> Option<Out> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    let c = &part.clean;
    let writes = typed_locals(&part, WORD);
    let setup = re(&format!(r"({IDENT})\s*=(?!=)\s*(({IDENT})\s*\*\s*{NUMBER})\s*;"));
    let mut out: Out = vec![];
    for start in finditer(&setup, c, part.opening + 1, part.end - 1) {
        let (ss, se) = (start[0].unwrap(), start[1].unwrap());
        let (offset, value, index) = (group(c, &start, 1), group(c, &start, 2), group(c, &start, 3));
        if offset == index || !statement(&part, ss) { continue; }
        if ![offset, index].iter().all(|v| local(&writes, v).is_some_and(|d| !escaped(part.body(), v) && in_scope(&part, d.1, ss))) { continue; }
        let (o, i) = (st(offset), st(index));
        if !plain_expression(value, &context)
            || re(&format!(r"\bvolatile\b[^;{{}}\n]*\b(?:{i}|{o})\b|#\s*define\s+[^\n]*\b(?:{i}|{o})\b")).search(&context, 0).is_some() { continue; }
        for guard in finditer(&re(r"\bif\s*\("), c, se, (se + 420).min(part.end - 1)) {
            let Some(test_end) = close_paren(c, guard[1].unwrap() - 1) else { continue };
            let Some(opening) = re(r"\s*\{").match_at(c, test_end) else { continue };
            let first_start = opening[1].unwrap();
            let first_end = close(c, first_start - 1, '{', '}');
            let alt = first_end.and_then(|fe| re(r"\s*else\s*\{").match_at(c, fe));
            let second_start = alt.as_ref().map(|a| a[1].unwrap());
            let second_end = second_start.and_then(|s| close(c, s - 1, '{', '}'));
            let (Some(first_end), Some(second_start), Some(second_end)) = (first_end, second_start, second_end) else { continue };
            if second_end == 0 { continue; }
            let prefix = slice(c, se, first_start);
            if re(&format!(r"\b(?:{i}|{o})\s*(?:=(?!=)|\+\+|--|[-+*/|&^%]=)|(?:\+\+|--)\s*(?:{i}|{o})\b|\bgoto\b|(?:^|[;{{}}])\s*\w+\s*:")).search(prefix, 0).is_some() { continue; }
            let arms = [slice(c, first_start, first_end - 1), slice(c, second_start, second_end - 1)];
            let call_p = format!(r"\s*({IDENT})\([^;{{}}]+\);\s*");
            let (Some(c0), Some(c1)) = (full(&call_p, arms[0]), full(&call_p, arms[1])) else { continue };
            if group(arms[0], &c0, 1) != group(arms[1], &c1, 1) { continue; }
            let mp = format!(r"(?<!\w)&?({IDENT})\s*\+\s*({o})\b");
            let (Some(m0), Some(m1)) = (re(&mp).search(arms[0], 0), re(&mp).search(arms[1], 0)) else { continue };
            if group(arms[0], &m0, 1) == group(arms[1], &m1, 1) { continue; }
            if arms.iter().any(|arm| re(&format!(r"\b{o}\b")).find_all(arm).len() != 1) { continue; }
            let ty = &local(&writes, offset)?.0;
            for (beginning, hit, arm) in [(first_start, &m0, arms[0]), (second_start, &m1, arms[1])] {
                if symbols.contains(group(arm, hit, 1)) {
                    let o2 = span(hit, 2);
                    let text = format!("(({})({}))", st(ty), st(value));
                    out.push((ARM_OFFSET.to_string(), edit(source, &[(beginning + o2.0, beginning + o2.1, cs(&text))])));
                    if out.len() == 2 { return Some(out); }
                }
            }
        }
    }
    Some(out)
}

/// `split_decrement(source, name, header, symbols)`.
pub fn split_decrement(source: &[char], name: &[char], header: &[char], symbols: &BTreeSet<Text>) -> Option<Out> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    if symbols.iter().any(|s| !plain(s)) { return None; }
    let c = &part.clean;
    let mut types = typed_locals(&part, WORD);
    for m in finditer(&re(&format!(r"\b({WORD})\s+({IDENT})\s*=(?!=)\s*[^;{{}}]+;")), c, part.opening + 1, part.end - 1) {
        if statement(&part, m[0].unwrap()) {
            let (n, v) = (group(c, &m, 2).to_vec(), (group(c, &m, 1).to_vec(), m[0].unwrap()));
            match types.iter_mut().find(|(k, _)| *k == n) { Some(slot) => slot.1 = v, None => types.push((n, v)) }
        }
    }
    let pat = re(&format!(r"\b({IDENT})\s*=(?!=)\s*({IDENT})\s*-\s*(1[uU]?)\s*;"));
    let signed_words = ["s32", "int", "signed", "signed int"];
    let mut out: Out = vec![];
    for hit in finditer(&pat, c, part.opening + 1, part.end - 1) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let (var, symbol) = (group(c, &hit, 1), group(c, &hit, 2));
        let Some(t) = local(&types, var) else { continue };
        if !symbols.contains(symbol) || !in_scope(&part, t.1, hs) { continue; }
        let (v, s) = (st(var), st(symbol));
        if !statement(&part, hs) || escaped(part.body(), var) || re(&format!(r"\b(?:volatile|{INTEGER})\s+{s}\b")).search(part.body(), 0).is_some() { continue; }
        let decls: Vec<Text> = re(&format!(r"\bextern\s+({INTEGER})\s+(?:{IDENT}\s*,\s*)*{s}(?:\s*,\s*{IDENT})*\s*;")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
        let distinct: BTreeSet<&Text> = decls.iter().collect();
        if decls.is_empty() || distinct.len() != 1 { continue; }
        let d0 = st(&decls[0]);
        let ty = st(&t.0);
        if signed_words.contains(&ty.as_str())
            && (d0 == "u32" || d0 == "unsigned int" || (signed_words.contains(&d0.as_str()) && st(group(c, &hit, 3)) != "1")) { continue; }
        if re(&format!(r"\bvolatile\b[^;{{}}\n]*\b{v}\b|#\s*define\s+[^\n]*\b{v}\b")).search(&context, 0).is_some() { continue; }
        let prior = if t.1 < hs { slice(c, t.1, hs) } else { &[] };
        if re(&format!(r"(?:--\s*{v}\b|\b{v}\s*(?:--|-=\s*1\s*;))")).search(prior, 0).is_none() { continue; }
        out.push((LOAD_DECREMENT.to_string(), comma_free_replace(source, hs, he, &format!("{v} = {s}; --{v};"))));
        if out.len() == 2 { break; }
    }
    Some(out)
}

/// `post_call_float_literal(source, name, header, callees)`.
pub fn post_call_float_literal(source: &[char], name: &[char], header: &[char], callees: &BTreeSet<Text>) -> Option<Out> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    let c = &part.clean;
    let literal = r"[+-]?(?:[0-9]+\.[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?[fF]?";
    let init = re(&format!(r"\b({FLOAT})\s+({IDENT})\s*=\s*{literal}\s*;"));
    let mut result: Out = vec![];
    for hit in finditer(&init, c, part.opening + 1, part.end - 1) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let var = group(c, &hit, 2);
        let v = st(var);
        if !statement(&part, hs) || escaped(part.body(), var)
            || re(&format!(r"#\s*define\s+[^\n]*\b{v}\b|\bgoto\b")).search(&context, 0).is_some() { continue; }
        let tail = slice(c, he, part.end - 1);
        let stores = re(&format!(r"({IDENT}\s*->\s*{IDENT}\s*=\s*{v}\s*;)\s*({IDENT}\s*->\s*{IDENT}\s*=\s*{v}\s*;)")).search(tail, 0);
        let Some(stores) = stores else { continue };
        if re(&format!(r"\b{v}\b")).find_all(tail).len() != 2 { continue; }
        let before = &tail[..stores[0].unwrap()];
        if !re(&format!(r"\b({IDENT})\s*\(")).find_all(before).iter().any(|m| callees.contains(group(before, m, 1))) { continue; }
        let (start, stop) = (he + stores[0].unwrap(), he + stores[1].unwrap());
        if !statement(&part, start) { continue; }
        let mut head = cs("{ ");
        head.extend_from_slice(slice(source, hs, he));
        head.push(' ');
        result.push((FLOAT_LITERAL.to_string(), edit(source, &[(hs, he, vec![]), (start, start, head), (stop, stop, cs(" }"))])));
        if result.len() == 2 { break; }
    }
    Some(result)
}

/// `_word_field(context, expression, kind, offsets)`; `None` where Python raises.
fn word_field(context: &[char], expression: &[char], kind: &[char], offsets: &BTreeSet<i128>) -> Option<bool> {
    if let Some(call) = full(&format!(r"({IDENT})\(\s*{IDENT}\s*,\s*({WORD})\s*,\s*({NUMBER})\s*\)"), expression) {
        if !offsets.contains(&integer(group(expression, &call, 3))?) || group(expression, &call, 2) != kind { return Some(false); }
        let defs = re(&format!(r"#\s*define\s+{}\(\s*({IDENT})\s*,\s*({IDENT})\s*,\s*({IDENT})\s*\)\s+([^\n]+)", st(group(expression, &call, 1)))).find_all(context);
        let ok = !defs.is_empty() && defs.iter().all(|d| {
            let body: Text = group(context, d, 4).iter().copied().filter(|c| !py_isspace(*c)).collect();
            body == cs(&format!("(*({}*)(({})+({})))", st(group(context, d, 2)), st(group(context, d, 1)), st(group(context, d, 3))))
        });
        return Some(ok);
    }
    let Some(member) = full(&format!(r"({IDENT})\s*->\s*({IDENT})"), expression) else { return Some(false) };
    let (m1, m2) = (st(group(expression, &member, 1)), st(group(expression, &member, 2)));
    let receivers: BTreeSet<Text> = re(&format!(r"\b((?:struct\s+)?{IDENT})\s*\*\s*{m1}\s*(?=[,);=])")).find_all(context).iter().map(|m| group(context, m, 1).to_vec()).collect();
    if receivers.len() != 1 { return Some(false); }
    let receiver = st(receivers.iter().next().unwrap()).split_whitespace().collect::<Vec<_>>().join(" ");
    let mut fields: Vec<Text> = vec![];
    for record in re(&format!(r"\b(typedef\s+)?struct(?:\s+({IDENT}))?\s*\{{")).find_all(context) {
        let Some(end) = close(context, record[1].unwrap() - 1, '{', '}') else { continue };
        if end == 0 { continue; }
        let alias = if record[2].is_some() { re(&format!(r"\s*({IDENT})\s*;")).match_at(slice(context, end, context.len()), 0).map(|m| st(group(slice(context, end, context.len()), &m, 1))) } else { None };
        let sname = if record[4].is_some() { st(group(context, &record, 2)) } else { "None".to_string() };
        if receiver == format!("struct {sname}") || alias.as_deref() == Some(receiver.as_str()) {
            let region = slice(context, record[1].unwrap(), end.saturating_sub(1).max(record[1].unwrap()));
            for m in re(&format!(r"(?:^|;)\s*({WORD})\s+{m2}\s*;")).find_all(region) { fields.push(group(region, &m, 1).to_vec()); }
        }
    }
    Some(fields.len() == 1 && fields[0] == kind)
}

/// `direct_timer(source, name, header, offsets)`.
pub fn direct_timer(source: &[char], name: &[char], header: &[char], offsets: &BTreeSet<i128>) -> Option<Out> {
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    let c = &part.clean;
    if re(r"\bvolatile\b").search(part.body(), 0).is_some() { return Some(vec![]); }
    let types = typed_locals(&part, WORD);
    let fld = format!(r"(?:{IDENT}\s*->\s*{IDENT}|{IDENT}\(\s*{IDENT}\s*,\s*{WORD}\s*,\s*{NUMBER}\s*\))");
    let shape = re(&format!(
        r"\b({IDENT})\s*=\s*({fld})\s*;\s*if\s*\(\s*\1\s*([!<>]=?)\s*0\s*\)\s*\{{\s*\1\s*(?:-=\s*|=\s*(\(\s*(?:u32|unsigned\s+int)\s*\)\s*)?\1\s*-\s*)({IDENT}|{NUMBER})\s*;\s*\2\s*=\s*\1\s*;\s*if\s*\(\s*\1\s*(<=|>|==)\s*0\s*\)"
    ));
    let mut out: Out = vec![];
    for hit in finditer(&shape, c, part.opening + 1, part.end - 1) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let var = group(c, &hit, 1);
        let Some(t) = local(&types, var) else { continue };
        let guard = st(group(c, &hit, 3));
        if (guard != "!=" && guard != ">") || !statement(&part, hs) { continue; }
        let v = st(var);
        let vre = re(&format!(r"\b{v}\b"));
        if escaped(part.body(), var) || vre.find_all(part.body()).len() != 1 + vre.find_all(slice(c, hs, he)).len() { continue; }
        let (fld_t, step) = (group(c, &hit, 2), group(c, &hit, 5));
        if !word_field(&context, fld_t, &t.0, offsets)? || !plain_expression(step, &context) { continue; }
        if hit[8].is_some() {
            let signature = slice(c, find(source, name)?.0, part.opening);
            let found = re(&format!(r"\b(?:u32|unsigned(?:\s+int)?)\s+{}\s*(?=[,)])", st(step))).search(signature, 0).is_some();
            let listed = types.iter().any(|(n, (k, _))| n == step && ["u32", "unsigned", "unsigned int"].contains(&st(k).as_str()));
            if !found && !listed { continue; }
        }
        let (f, last) = (st(fld_t), st(group(c, &hit, 6)));
        let changed = format!("if ({f} {guard} 0) {{ {f} -= {}; if ({f} {last} 0)", st(step));
        out.push((TIMER.to_string(), comma_free_replace(source, hs, he, &changed)));
        if out.len() == 2 { break; }
    }
    Some(out)
}

fn set_of_text(a: &str) -> Option<BTreeSet<Text>> {
    use super::fmt::{items, text};
    if !a.starts_with('[') { return None; }
    let mut out = BTreeSet::new();
    for i in items(a) { if i.starts_with('[') || i == "none" { return None; } out.insert(text(i)); }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    let which = name.strip_prefix("target_memory_repairs.")?;
    if a.len() != 4 || a.iter().any(|x| *x == "none") { return Some("ni".into()); }
    let (source, nm, header) = (text(a[0]), text(a[1]), text(a[2]));
    let result = if which == "direct_timer" {
        if !a[3].starts_with('[') { return Some("ni".into()); }
        let mut offsets = BTreeSet::new();
        for i in items(a[3]) { match i.parse::<i128>() { Ok(v) => { offsets.insert(v); } Err(_) => return Some("ni".into()) } }
        direct_timer(&source, &nm, &header, &offsets)
    } else {
        let Some(set) = set_of_text(a[3]) else { return Some("ni".into()) };
        match which {
            "volatile_postfix" => volatile_postfix(&source, &nm, &header, &set),
            "branch_offset" => branch_offset(&source, &nm, &header, &set),
            "split_decrement" => split_decrement(&source, &nm, &header, &set),
            "post_call_float_literal" => post_call_float_literal(&source, &nm, &header, &set),
            _ => return None,
        }
    };
    Some(match result {
        Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
        None => "ni".into(),
    })
}
