//! loop_copy_address_stage.py: a record copy loop's source address, staged part by part inside the loop.
//! Complete for every argument; `None` ("keep the Python") only where Python's `int(text, 0)` would raise or the sum overflows an `i128`.
use super::arm_block_support::{brace_pairs, local_declaration, statements};
use super::csource::{blank, rfind_char, rfind_str, sub, sl, strip};
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, slice_from, span};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "loop_copy_address_stage";
const BYTE: &str = r"(?:char|unsigned\s+char|signed\s+char|u8|s8)";
const CAST: &str = r"(?:\(\s*(?:u8|s8|u16|s16|u32|s32|int|short|char|unsigned\s+(?:char|short|int)|signed\s+char)\s*\)\s*)";

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn fm(p: &str, t: &[char]) -> Option<(crate::pyre::Regex, Vec<Option<usize>>)> {
    let r = re(&format!(r"(?:{p})\Z"));
    let c = r.match_at(t, 0)?;
    Some((r, c))
}

fn leaf() -> String {
    format!(r"(?:\(\s*{IDENT}\s*&\s*{NUMBER}\s*\)|{IDENT}\s*&\s*{NUMBER}|{CAST}?{IDENT})")
}

/// `_unwrapped(text)`.
fn unwrapped(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    loop {
        let inner = fm(r"do\s*\{([\s\S]*)\}\s*while\s*\(\s*0\s*\)\s*;?", &text).or_else(|| fm(r"\{([\s\S]*)\}", &text));
        match inner {
            None => return text,
            Some((_, c)) => text = strip(group(&text, &c, 1)).to_vec(),
        }
    }
}

/// `_closed(text)`: a quirk kept as is: a text that does not open with `(` is "closed" when it is one character long.
fn closed(text: &[char]) -> bool {
    let mut depth = 0i64;
    for (at, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth == 0 { return at == text.len() - 1; }
    }
    false
}

fn terms(text: &[char]) -> Vec<Text> {
    let mut text = strip(text);
    while text.first() == Some(&'(') && text.last() == Some(&')') && closed(text) {
        text = strip(&text[1..text.len() - 1]);
    }
    let (mut parts, mut depth, mut last) = (vec![], 0i64, 0usize);
    for (at, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if c == '+' && depth == 0 {
            parts.push(&text[last..at]);
            last = at + 1;
        }
    }
    if parts.is_empty() { return vec![text.to_vec()]; }
    parts.push(&text[last..]);
    parts.into_iter().flat_map(terms).collect()
}

fn unsuffixed(t: &[char]) -> Text {
    let mut v = t.to_vec();
    while v.last().is_some_and(|c| "uUlL".contains(*c)) { v.pop(); }
    v
}

/// `int(text, 0)` of a literal: `Err` when Python raises or the value does not fit an `i128`.
fn int_base0(t: &[char]) -> R<i128> {
    match int0(&unsuffixed(t)) {
        Ok(Some(v)) if v <= i128::MAX as u128 => Ok(v as i128),
        _ => Err(()),
    }
}

type Address = (Text, i128, Vec<(Text, Text)>);

fn address(addr: &[char], element: &[char], byte_arrays: &[Text], names: &[Text]) -> R<Option<Address>> {
    let Some(cast) = re(&format!(r"\(\s*{}\s*\*\s*\)\s*", esc(element))).match_at(addr, 0) else { return Ok(None) };
    let (mut symbol, mut offset, mut scaled): (Option<Text>, i128, Vec<(Text, Text)>) = (None, 0, vec![]);
    let leaf_p = leaf();
    for term in terms(slice_from(addr, cast[1].unwrap())) {
        if byte_arrays.contains(&term) && symbol.is_none() {
            symbol = Some(term);
        } else if fm(NUMBER, &term).is_some() {
            offset = offset.checked_add(int_base0(&term)?).ok_or(())?;
        } else {
            let Some((pr, product)) = fm(&format!(r"(?P<x>[\s\S]+?)\s*\*\s*(?P<k>{NUMBER})"), &term) else { return Ok(None) };
            let mut operand = strip(group(&term, &product, pr.names["x"])).to_vec();
            if operand.first() == Some(&'(') && closed(&operand) && fm(&leaf_p, strip(&operand[1..operand.len() - 1])).is_some() {
                operand = strip(&operand[1..operand.len() - 1]).to_vec();
            }
            if fm(&leaf_p, &operand).is_none() { return Ok(None); }
            let stripped = sub(&re(&format!(r"{CAST}|\b{NUMBER}")), &operand, &[' ']);
            let used = re(&format!(r"(?<![\w])(?<!0x){IDENT}")).find_all(&stripped);
            if used.len() != 1 { return Ok(None); }
            let word = &stripped[used[0][0].unwrap()..used[0][1].unwrap()];
            if !names.iter().any(|n| n == word) { return Ok(None); }
            scaled.push((operand, group(&term, &product, pr.names["k"]).to_vec()));
        }
    }
    match symbol {
        Some(sym) if scaled.len() == 2 => Ok(Some((sym, offset, scaled))),
        _ => Ok(None),
    }
}

fn dedup_push(set: &mut Vec<Text>, t: Text) { if !set.contains(&t) { set.push(t); } }

fn run(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(slice(clean, 0, part.opening));
    let byte_re = re_m(&format!(r"^[ \t]*extern\s+{BYTE}\s+({IDENT})\s*\[\s*\w*\s*\]\s*;"));
    let mut byte_arrays: Vec<Text> = vec![];
    for m in byte_re.find_all(&context) { dedup_push(&mut byte_arrays, group(&context, &m, 1).to_vec()); }
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize) { Some(p) => p, None => return Err(()) };
    let mut pairs = pairs.unwrap_or_default();
    if pairs.is_empty() || byte_arrays.is_empty() { return Ok(vec![]); }
    for word in ["dst", "first", "second", "base"] {
        if re(&format!(r"\bstage_{word}\b")).search(clean, 0).is_some() { return Ok(vec![]); }
    }
    pairs.sort();
    let sig_at = rfind_str(clean, name, part.opening);
    if sig_at < 0 { return Err(()); }
    let signature = slice(clean, sig_at as usize, part.opening);
    let mut parameters: Vec<Text> = vec![];
    for m in re(&format!(r"({IDENT})\s*(?=[,)])")).find_all(signature) { dedup_push(&mut parameters, group(signature, &m, 1).to_vec()); }
    let assign_re = re(&format!(r"(?P<ptr>{IDENT})\s*=(?!=)\s*(?P<addr>[^;{{}}]+);"));
    let head_re = re(&format!(
        r"for\s*\(\s*(?P<i>{IDENT})\s*=\s*0\s*;\s*(?P=i)\s*<\s*(?P<n>{NUMBER})\s*;\s*(?:(?P=i)\s*\+\+|\+\+\s*(?P=i)|(?P=i)\s*\+=\s*1)\s*\)"
    ));
    let mut out: Vec<(String, Text)> = vec![];
    for (block_open, block_close) in pairs {
        let Some(spans) = statements(clean, block_open as isize + 1, block_close as isize) else { return Err(()) };
        for w in spans.windows(2) {
            let ((start, end), (loop_start, loop_end)) = (w[0], w[1]);
            let stmt = strip(slice(clean, start, end));
            let Some((ar, assign)) = fm(&format!(r"(?P<ptr>{IDENT})\s*=(?!=)\s*(?P<addr>[^;{{}}]+);"), stmt) else { continue };
            let _ = &assign_re;
            let pointer = group(stmt, &assign, ar.names["ptr"]).to_vec();
            let addr = group(stmt, &assign, ar.names["addr"]).to_vec();
            let Some((element, stars)) = local_declaration(clean, part.opening, &pointer) else { continue };
            if stars != cs("*") { continue; }
            let lp = unwrapped(slice(clean, loop_start, loop_end));
            let Some(head) = head_re.match_at(&lp, 0) else { continue };
            let n = unsuffixed(group(&lp, &head, head_re.names["n"]));
            match int0(&n) {
                Err(()) => return Err(()),
                Ok(Some(v)) if v <= 128 => {}
                _ => continue,
            }
            let index = group(&lp, &head, head_re.names["i"]).to_vec();
            let (is, ps) = (esc(&index), esc(&pointer));
            let at = format!(r"{CAST}*(?:\(\s*)?{CAST}*{is}(?:\s*\))?");
            let rest = unwrapped(slice_from(&lp, head[1].unwrap()));
            let Some((cr, copy)) = fm(&format!(r"(?P<dst>{IDENT})\s*\[\s*{at}\s*\]\s*=\s*{ps}\s*\[\s*{at}\s*\]\s*;"), &rest) else { continue };
            let dst = group(&rest, &copy, cr.names["dst"]).to_vec();
            if dst == pointer { continue; }
            if re_m(&format!(r"^[ \t]*extern\s+{}\s+{}\s*\[\s*\w*\s*\]\s*;", esc(&element), esc(&dst))).search(&context, 0).is_none() { continue; }
            let later_part = slice(clean, loop_end, part.end);
            if let Some(later) = re(&format!(r"\b{ps}\b")).search(later_part, 0) {
                if re(&format!(r"{ps}\s*=(?!=)")).match_at(slice_from(clean, loop_end + later[0].unwrap()), 0).is_none() { continue; }
            }
            let mut names: Vec<Text> = vec![];
            for p in &parameters { if *p != index { dedup_push(&mut names, p.clone()); } }
            for m in re(&format!(r"\b{IDENT}\b")).find_all(&addr) {
                let word = &addr[m[0].unwrap()..m[1].unwrap()];
                if word != &index[..] && local_declaration(clean, part.opening, word).is_some() { dedup_push(&mut names, word.to_vec()); }
            }
            let Some((symbol, offset, scaled)) = address(strip(&addr), &element, &byte_arrays, &names)? else { continue };
            let alt: String = if names.is_empty() { "$^".into() } else { names.iter().map(|n| n.iter().collect::<String>()).collect::<Vec<_>>().join("|") };
            if re(&format!(r"(?&)\s*(?:{alt})\b")).search(slice(clean, part.opening, part.end), 0).is_some() { continue; }
            let src_to = &source[..loop_end.min(source.len())];
            let Some(header_text) = head_re.search(src_to, loop_start) else { continue };
            let line = (rfind_char(source, '\n', loop_start) + 1) as usize;
            let pad: Text = slice(source, line, loop_start).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let mut inner = pad.clone();
            inner.extend(cs("  "));
            let s = |t: &[char]| -> String { t.iter().collect() };
            let base = if offset != 0 { format!("{} + {:#x}", s(&symbol), offset) } else { s(&symbol) };
            let (pads, inn, el, ix, ds) = (s(&pad), s(&inner), s(&element), s(&index), s(&dst));
            let head_text = s(slice(source, header_text[0].unwrap(), header_text[1].unwrap()));
            let reversed: Vec<(Text, Text)> = scaled.iter().rev().cloned().collect();
            for (first, second) in [(&scaled[0], &scaled[1]), (&reversed[0], &reversed[1])] {
                let factor = if first.0.contains(&'&') { format!("({})", s(&first.0)) } else { s(&first.0) };
                let body = format!(
                    "{head_text}\n{pads}{{\n{inn}{el} *stage_dst = &{ds}[{ix}];\n{inn}int stage_first = {factor} * {fk};\n{inn}int stage_second = {s0};\n{inn}char *stage_base = (char *) {base};\n{inn}*stage_dst = (({el} *) (stage_second * {s1} + (stage_first + (int) stage_base)))[{ix}];\n{pads}}}",
                    fk = s(&first.1), s0 = s(&second.0), s1 = s(&second.1)
                );
                let text = edit(source, &[(start, end, vec![]), (loop_start, loop_end, cs(&body))]);
                if text != source && !out.iter().any(|(_, t)| *t == text) { out.push((FAMILY.into(), text)); }
            }
        }
    }
    let _ = (span as fn(&[Option<usize>], usize) -> (usize, usize), finditer, rstrip, sl, py_isspace);
    Ok(out)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name, header).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_copy_address_stage.variants" => match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".into()),
        },
        _ => None,
    }
}
