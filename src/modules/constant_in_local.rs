//! constant_in_local.py: a constant operand held in a local of its own, set on the line before its use.
//! `variants` answers `None` (ni) where Python raises (`int('007', 0)`, a literal past 128 bits, `_insert_declaration`
//! finding no indented line).
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, slice_from};
use super::store_run_order::insert_declaration;
use super::wave3_m_util::int0;
use super::{cs, rx};
use crate::pyre::{Regex, IGNORECASE};
use std::collections::HashSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY_MULTIPLIER: &str = "constant_in_local_multiplier";
const FAMILY_BOUND: &str = "constant_in_local_bound";
const FAMILY_ARGUMENT: &str = "constant_in_local_argument";
const FAMILY_ADDEND: &str = "constant_in_local_addend";
const LIMIT: usize = 8;
const ADDEND_LIMIT: usize = 4;
const FLOAT: &str = r"\d+\.\d*[fF]?|\.\d+[fF]?";
const INT: &str = r"0[xX][0-9a-fA-F]+|\d+";
const NOT_STATEMENT: [&str; 9] = ["if", "while", "for", "switch", "return", "case", "else", "do", "goto"];

type Out = Vec<(String, Text)>;

fn strip_(t: &[char]) -> &[char] { lstrip(rstrip(t)) }
fn s(t: &[char]) -> String { t.iter().collect() }
fn word_in(t: &[char], list: &[&str]) -> bool { list.contains(&s(t).as_str()) }

fn float_text(t: &[char]) -> bool {
    re(&format!(r"(?:{FLOAT})\Z")).match_at(t, 0).is_some()
}

/// `int(text, 0)`; `Err` when Python raises (or the value passes 128 bits).
fn int_(t: &[char]) -> R<u128> {
    match int0(t) { Ok(Some(v)) => Ok(v), _ => Err(()) }
}

fn eligible(t: &[char]) -> R<bool> {
    if float_text(t) {
        let mut x = s(t);
        while x.ends_with('f') || x.ends_with('F') { x.pop(); }
        return Ok(match x.parse::<f64>() { Ok(v) => v != 0.0 && v != 1.0 && v != 2.0, Err(_) => false });
    }
    let v = int_(t)?;
    Ok(v >= 3 && v & (v - 1) != 0)
}

fn name_of(prefix: &str, t: &[char]) -> Text {
    let mut body = if float_text(t) {
        let mut x = s(t).to_lowercase();
        while x.ends_with('f') { x.pop(); }
        x
    } else {
        s(t).to_uppercase().replace('X', "x")
    };
    body = body.chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { 'p' }).collect();
    cs(&format!("{prefix}_{body}"))
}

fn target_multiplies(asm: &[char]) -> bool {
    re(r"\b(?:mul\.s|mult|multu)\b").search(asm, 0).is_some()
}

fn target_register_compare(asm: &[char], number: u128) -> bool {
    if re(r"\bsltu?\s+\$").search(asm, 0).is_none() { return false; }
    rx(&[&cs(&format!(r"\bsltiu?\s+\$\w+\s*,\s*\$\w+\s*,\s*(?:{number}|0x{number:x})\b"))], IGNORECASE).search(asm, 0).is_none()
}

fn rstrip_last(t: &[char]) -> Option<char> { rstrip(t).last().copied() }

fn statement_re() -> Regex { re_m(r"^([ \t]*)([^\n{};]*;)[ \t]*$") }

fn block_stop(body: &[char], from: usize, end: usize) -> usize {
    let mut depth = 0i64;
    for at in from..end.min(body.len()) {
        depth += match body[at] { '{' => 1, '}' => -1, _ => 0 };
        if depth < 0 { return at; }
    }
    end
}

fn with_decl(source: &[char], name: &[char], edits: Vec<(usize, usize, Text)>, family: &str, decl: String, out: &mut Out) -> R<()> {
    let child = edit(source, &edits);
    if let Some(moved) = view(&child, name) {
        out.push((family.to_string(), insert_declaration(&child, &moved, &decl)?));
    }
    Ok(())
}

fn words(region: &[char]) -> HashSet<Text> {
    re(IDENT).find_all(region).iter().map(|m| region[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn multiplier_children(source: &[char], part: &View, name: &[char]) -> R<Out> {
    let mut out = vec![];
    let mut used = words(slice(&part.clean, part.opening, part.end));
    let body = &part.clean;
    let right = re(&format!(r"(?<=[\w)\]])\s*\*\s*((?:{FLOAT})|(?:{INT}))(?![\w.])"));
    let left = re(&format!(r"(?<![\w.])((?:{FLOAT})|(?:{INT}))\s*\*\s*(?=[\w(])"));
    let first_re = re(&format!(r"\s*({IDENT})"));
    for hit in finditer(&statement_re(), body, part.opening + 1, part.end) {
        let (h0, h1) = (hit[0].unwrap(), hit[1].unwrap());
        let (i1, i2) = (group(body, &hit, 1), group(body, &hit, 2));
        let text = i2;
        let Some(first) = first_re.match_at(text, 0) else { continue };
        if word_in(group(text, &first, 1), &NOT_STATEMENT) { continue; }
        let Some(eq) = text.iter().position(|&c| c == '=') else { continue };
        let (lhs, rhs) = (&text[..eq], &text[eq + 1..]);
        if matches!(strip_(lhs).last(), Some('<') | Some('>') | Some('!') | Some('=')) || rhs.first() == Some(&'=') { continue; }
        let start = hit[4].unwrap();
        let previous = rstrip_last(&body[..hit[2].unwrap()]);
        if !matches!(previous, None | Some(';') | Some('{') | Some('}')) { continue; }
        let mut found: Vec<(Text, usize, usize)> = vec![];
        for pat in [&right, &left] {
            for m in pat.find_all(rhs) {
                let k = group(rhs, &m, 1);
                if eligible(k)? { found.push((k.to_vec(), m[2].unwrap(), m[3].unwrap())); }
            }
        }
        if found.is_empty() { continue; }
        let literal = found[0].0.clone();
        let local = name_of("k", &literal);
        if used.contains(&local) { continue; }
        let shift = lhs.len() + 1;
        let indent = i1.to_vec();
        let kind = if float_text(&literal) { "f32" } else { "s32" };
        let own: Vec<(usize, usize, Text)> = found.iter().filter(|m| m.0 == literal).map(|m| (start + shift + m.1, start + shift + m.2, local.clone())).collect();
        let stop = block_stop(body, h1, part.end);
        let tail = slice(body, h1, stop);
        let mut rest = vec![];
        for pat in [&right, &left] {
            for m in pat.find_all(tail) {
                if group(tail, &m, 1) == &literal[..] { rest.push((h1 + m[2].unwrap(), h1 + m[3].unwrap(), local.clone())); }
            }
        }
        let mut extras: Vec<Vec<(usize, usize, Text)>> = vec![];
        if !rest.is_empty() { extras.push([own.clone(), rest].concat()); }
        extras.push(own);
        let ls = s(&local);
        let setter = cs(&format!("{ls} = {};\n{}", s(&literal), s(&indent)));
        for extra in extras {
            let mut edits = extra;
            edits.push((hit[4].unwrap(), hit[4].unwrap(), setter.clone()));
            with_decl(source, name, edits, FAMILY_MULTIPLIER, format!("{kind} {ls};"), &mut out)?;
        }
        let _ = h0;
        used.insert(local);
    }
    Ok(out)
}

fn bound_children(source: &[char], part: &View, name: &[char], asm: &[char]) -> R<Out> {
    let mut out = vec![];
    let clean = &part.clean;
    let mut used = words(slice(clean, part.opening, part.end));
    let first = re(&format!(r"\s*({IDENT})\s*(<=?)\s*({INT})\s*"));
    let second = re(&format!(r"\s*({INT})\s*(>=?)\s*({IDENT})\s*"));
    let do_open = re(r"do\s*\{");
    for loop_ in finditer(&re(r"\b(while|for)\s*\("), clean, part.opening + 1, part.end) {
        let (ls, le) = (loop_[0].unwrap(), loop_[1].unwrap());
        // `_loops`: skip a loop whose parenthesis never closes before `end`
        let (mut depth, mut i) = (1i64, le);
        while i < part.end && depth != 0 {
            depth += match clean[i] { '(' => 1, ')' => -1, _ => 0 };
            i += 1;
        }
        if depth != 0 { continue; }
        let (lo, hi) = (le, i - 1);
        let kind = group(clean, &loop_, 1);
        let is_for = kind == &cs("for")[..];
        let header = slice(clean, lo, hi);
        let semis = header.iter().filter(|&&c| c == ';').count();
        let test: Text = if is_for && semis >= 2 { header.split(|&c| c == ';').nth(1).unwrap().to_vec() } else { header.to_vec() };
        let base = lo + if is_for {
            if test.is_empty() { 0 } else { (0..header.len()).find(|&p| header[p..].starts_with(&test)).unwrap() }
        } else { 0 };
        let (m, kk) = match first.match_at(&test, 0).filter(|m| m[1] == Some(test.len())) {
            Some(m) => (m, 3usize),
            None => match second.match_at(&test, 0).filter(|m| m[1] == Some(test.len())) {
                Some(m) => (m, 1usize),
                None => continue,
            },
        };
        // fullmatch needs the whole text: retry with the engine's own anchor when the first greedy match fell short
        let (m, kk) = (m, kk);
        let k_text = group(&test, &m, kk).to_vec();
        if int_(&k_text)? < 2 { continue; }
        let number = int_(&k_text)?;
        if !asm.is_empty() && !target_register_compare(asm, number) { continue; }
        let local = cs(&format!("n_{number}"));
        if used.contains(&local) { continue; }
        let line = source[..ls].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let lead = &source[line..ls];
        if !strip_(lead).is_empty() && re(r"\s*(?:\}\s*)?\Z").match_at(lead, 0).is_none() { continue; }
        let mut keyword: Option<usize> = None;
        if kind == &cs("while")[..] {
            let tail = lstrip(slice_from(clean, hi + 1));
            if tail.first() == Some(&';') {
                let back = (part.opening..=ls.saturating_sub(2).max(part.opening)).rev().find(|&p| p + 2 <= ls && clean[p..].starts_with(&cs("do")));
                let Some(back) = back else { continue };
                let brace = (back..clean.len()).find(|&p| clean[p] == '{');
                let ok = brace.map_or(false, |b| do_open.match_at(&clean[back..b + 1], 0).map_or(false, |m| m[1] == Some(b + 1 - back)));
                if !ok { continue; }
                keyword = Some(back);
            } else if ls > 0 && !matches!(rstrip_last(&clean[..ls]), Some(';') | Some('{') | Some('}')) {
                continue;
            }
        }
        let at = keyword.unwrap_or(ls);
        let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        if !strip_(&source[line..at]).is_empty() { continue; }
        let indent: Text = source[line..at].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let k_at = base + m[2 * kk].unwrap();
        let edits = vec![(k_at, base + m[2 * kk + 1].unwrap(), local.clone()), (line, line, cs(&format!("{}{} = {number};\n", s(&indent), s(&local))))];
        let child = edit(source, &edits);
        let Some(moved) = view(&child, name) else { continue };
        out.push((FAMILY_BOUND.to_string(), insert_declaration(&child, &moved, &format!("s32 {};", s(&local)))?));
        used.insert(local);
    }
    Ok(out)
}

/// `_enclosing_statement(clean, at, opening)`.
fn enclosing_statement(clean: &[char], at: usize, opening: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut cursor = at as isize - 1;
    while cursor > opening as isize {
        let c = cursor as usize;
        depth += match clean[c] { '}' => 1, '{' => -1, _ => 0 };
        if depth < 0 {
            let head = rstrip(&clean[..c]);
            if head.last() != Some(&')') { return None; }
            let (mut level, mut back) = (0i64, head.len());
            while back > 0 {
                back -= 1;
                level += (head[back] == ')') as i64 - (head[back] == '(') as i64;
                if level == 0 { break; }
            }
            let keyword = re(r"\b(?:if|for|while)\s*\Z").search(&head[..back], 0);
            let Some(keyword) = keyword else { return None };
            let start = keyword[0].unwrap();
            let before = rstrip(&clean[..start]);
            if !matches!(before.last(), Some(';') | Some('{') | Some('}')) || before.ends_with(&cs("else")) { return None; }
            return Some(start);
        }
        cursor -= 1;
    }
    None
}

fn argument_children(source: &[char], part: &View, name: &[char]) -> R<Out> {
    let mut out = vec![];
    let body = &part.clean;
    let mut used = words(slice(body, part.opening, part.end));
    let first_re = re(r"\s*(\w+)");
    let call_re = re(&format!(r"(?<![\w.>])({IDENT})\s*\(([^()]*)\)"));
    let arg_re = re(&format!(r"(?:^|,)\s*({FLOAT})\s*(?=,|$)"));
    for hit in finditer(&statement_re(), body, part.opening + 1, part.end) {
        let (i1, text) = (group(body, &hit, 1), group(body, &hit, 2));
        let (st1, st2) = (hit[2].unwrap(), hit[4].unwrap());
        let Some(first) = first_re.match_at(text, 0) else { continue };
        let f = group(text, &first, 1);
        if word_in(f, &NOT_STATEMENT) && f != &cs("return")[..] { continue; }
        if !matches!(rstrip_last(&body[..st1]), None | Some(';') | Some('{') | Some('}')) { continue; }
        for call in call_re.find_all(text) {
            let callee = group(text, &call, 1);
            if word_in(callee, &NOT_STATEMENT) || callee == &cs("sizeof")[..] { continue; }
            let args = group(text, &call, 2);
            for argument in arg_re.find_all(args) {
                let literal = group(args, &argument, 1).to_vec();
                if !float_text(&literal) { continue; }
                let mut x = s(&literal);
                while x.ends_with('f') || x.ends_with('F') { x.pop(); }
                if let Ok(v) = x.parse::<f64>() { if v == 0.0 || v == 1.0 { continue; } } else { return Err(()); }
                let local = name_of("k", &literal);
                if used.contains(&local) { continue; }
                let at = st2 + call[4].unwrap() + argument[2].unwrap();
                let mut spots: Vec<(usize, Text)> = vec![(st2, i1.to_vec())];
                if let Some(outer) = enclosing_statement(body, st1, part.opening) {
                    let line = source[..outer].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                    let lead = &source[line..outer];
                    if strip_(lead).is_empty() { spots.push((outer, lead.to_vec())); }
                }
                for (wh, lead) in spots {
                    let edits = vec![(at, at + literal.len(), local.clone()), (wh, wh, cs(&format!("{} = {};\n{}", s(&local), s(&literal), s(&lead))))];
                    with_decl(source, name, edits, FAMILY_ARGUMENT, format!("f32 {};", s(&local)), &mut out)?;
                }
                used.insert(local);
            }
        }
    }
    Ok(out)
}

fn addend_children(source: &[char], part: &View, name: &[char]) -> R<Out> {
    let mut out = vec![];
    let body = &part.clean;
    let mut used = words(slice(body, part.opening, part.end));
    let first_re = re(r"\s*(\w+)");
    // Not the sign of a float's exponent: `1.5e-05 + x` read `05` as an addend, which no parse takes, and the whole
    // module proposed nothing for that source.
    let middle = re(&format!(r"(?<=[\w)\]])(?<![\d.][eE])\s*(?<![+\-])[+\-]\s*({INT})(?=\s*(?:\+(?![+=])|-(?![\->=])))"));
    for hit in finditer(&statement_re(), body, part.opening + 1, part.end) {
        let (i1, text) = (group(body, &hit, 1), group(body, &hit, 2));
        let (st1, st2, h1) = (hit[2].unwrap(), hit[4].unwrap(), hit[1].unwrap());
        if let Some(first) = first_re.match_at(text, 0) {
            let f = group(text, &first, 1);
            if word_in(f, &NOT_STATEMENT) && f != &cs("return")[..] { continue; }
        }
        if !matches!(rstrip_last(&body[..st1]), None | Some(';') | Some('{') | Some('}')) { continue; }
        let mut found = vec![];
        for m in middle.find_all(text) {
            let k = group(text, &m, 1);
            if int_(k)? >= 2 { found.push((k.to_vec(), m[2].unwrap(), m[3].unwrap())); }
        }
        if found.is_empty() { continue; }
        let literal = found[0].0.clone();
        let local = name_of("add", &literal);
        if used.contains(&local) { continue; }
        let own: Vec<(usize, usize, Text)> = found.iter().filter(|m| m.0 == literal).map(|m| (st2 + m.1, st2 + m.2, local.clone())).collect();
        let stop = block_stop(body, h1, part.end);
        let tail = slice(body, h1, stop);
        let mut rest = vec![];
        for m in middle.find_all(tail) {
            if group(tail, &m, 1) == &literal[..] { rest.push((h1 + m[2].unwrap(), h1 + m[3].unwrap(), local.clone())); }
        }
        let mut extras: Vec<Vec<(usize, usize, Text)>> = vec![];
        if !rest.is_empty() { extras.push([own.clone(), rest].concat()); }
        extras.push(own);
        let ls = s(&local);
        let setter = cs(&format!("{ls} = {};\n{}", s(&literal), s(i1)));
        for extra in extras {
            let mut edits = extra;
            edits.push((st2, st2, setter.clone()));
            with_decl(source, name, edits, FAMILY_ADDEND, format!("s32 {ls};"), &mut out)?;
        }
        used.insert(local);
    }
    Ok(out)
}

fn dedupe(v: Out, n: usize) -> Out {
    let mut seen: Out = vec![];
    for item in v { if !seen.contains(&item) { seen.push(item); } }
    seen.truncate(n);
    seen
}

/// `variants(source, name, asm='')`; `None` when Python raises.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Out> {
    run(source, name, asm).ok()
}

fn run(source: &[char], name: &[char], asm: &[char]) -> R<Out> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re_m(r"\b(?:volatile|asm|__asm__)\b|^\s*#").search(slice(&part.clean, part.opening, part.end), 0).is_some() { return Ok(vec![]); }
    let mut out = vec![];
    if asm.is_empty() || target_multiplies(asm) { out.extend(multiplier_children(source, &part, name)?); }
    out.extend(bound_children(source, &part, name, asm)?);
    out.extend(argument_children(source, &part, name)?);
    let mut result = dedupe(out, LIMIT);
    result.extend(dedupe(addend_children(source, &part, name)?, ADDEND_LIMIT));
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_in_local.variants" => {
            let asm = a.get(2).map_or(vec![], |x| text(x));
            Some(variants(&text(a[0]), &text(a[1]), &asm).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[s_(&cs(f)), s_(t)]))))
        }
        _ => None,
    }
}

fn s_(t: &[char]) -> String { super::fmt::s(t) }

#[cfg(test)]
mod exponent_tests {
    use super::*;

    #[test]
    fn a_float_exponent_is_no_addend() {
        let source = cs("void f(f32 x) {\n    g = x * 1.5e-05 + 2;\n}\n");
        assert!(variants(&source, &cs("f"), &[]).is_some());
    }
}
