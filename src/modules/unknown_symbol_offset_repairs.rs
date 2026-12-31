//! unknown_symbol_offset_repairs.py: byte offsets m2c added to symbols of unknown type, scaled again by the drafted type.
//! Keep-Python domain: `variants` answers `Err` where the Python raises (`int(text, 0)` on a leading-zero or huge
//! literal) or reads a negative index (`source.find('\n', ...)` finding nothing after a folded temporary's statement).
use super::csource::{blank, find};
use super::pattern_repairs::{close_paren, re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, int0, lstrip, strip};
use super::integer_repair_support::view;
use super::{cs, escape};
use crate::pyre::DOTALL;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "unknown_symbol_offsets";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn size_of(kind: &[char]) -> usize {
    if kind == &cs("M2C_UNK16")[..] { 2 } else { 4 }
}

fn number(t: &[char]) -> R<u128> {
    int0(t)?.ok_or(())
}

/// `_like(original, value)`.
fn like(original: &[char], value: u128) -> String {
    if original.len() >= 2 && original[0] == '0' && (original[1] == 'x' || original[1] == 'X') { format!("{value:#x}") } else { value.to_string() }
}

fn is_ws(c: char) -> bool {
    crate::scan::py_isspace(c)
}

/// `_scaled(expression, size)`.
fn scaled(expression: &[char], size: usize) -> R<Option<String>> {
    let mut text: Text = strip(expression).to_vec();
    while text.first() == Some(&'(') && close_paren(&text, 0) == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    if fullmatch(&[&cs(NUMBER)], 0, &text).is_some() {
        let value = number(&text)?;
        return Ok(if value % size as u128 == 0 { Some(like(&text, value / size as u128)) } else { None });
    }
    let strip_arrow = |t: &[char]| -> Text { st(t).replace("->", "").chars().collect() };
    let p1 = cs(&format!(r"(.+?)\s*\*\s*({NUMBER})"));
    if let Some(h) = fullmatch(&[&p1], DOTALL, &text) {
        let (g1, g2) = (grp(&text, &h, 1).unwrap(), grp(&text, &h, 2).unwrap());
        if number(g2)? % size as u128 == 0 && re(r"[+\-<>&|^?:,]").search(&strip_arrow(g1), 0).is_none() {
            let factor = number(g2)? / size as u128;
            return Ok(Some(if factor == 1 { st(g1) } else { format!("{} * {}", st(g1), like(g2, factor)) }));
        }
    }
    let p2 = cs(&format!(r"(.+?)\s*<<\s*({NUMBER})"));
    let shift: u128 = if size == 4 { 2 } else { 1 };
    if let Some(h) = fullmatch(&[&p2], DOTALL, &text) {
        let (g1, g2) = (grp(&text, &h, 1).unwrap(), grp(&text, &h, 2).unwrap());
        if number(g2)? >= shift && re(r"[+\-<>&|^?:,*/]").search(&strip_arrow(g1), 0).is_none() {
            let rest = number(g2)? - shift;
            return Ok(Some(if rest == 0 { st(g1) } else { format!("{} << {rest}", st(g1)) }));
        }
    }
    Ok(None)
}

/// `(symbol, size, amp, low, high)`.
type Site = (Text, usize, usize, usize, usize);

/// `_sites(clean, body_start, body_end, symbols)`: `None` when a parenthesis never closes.
fn sites(clean: &[char], body_start: usize, body_end: usize, symbols: &[(Text, usize)]) -> Option<Vec<Site>> {
    let alt: Vec<String> = symbols.iter().map(|(s, _)| e(s)).collect();
    let p = re(&format!(r"\(\s*&\s*({})\s*\+", alt.join("|")));
    let region = slice(clean, body_start, body_end);
    let mut found = vec![];
    for h in p.find_all(region) {
        let opening = body_start + h[0].unwrap();
        let end = close_paren(clean, opening)?;
        if end == 0 {
            return None;
        }
        // a call's own parenthesis, `f(&s + 4, 1)`, opens an argument list and no expression: folding the comma into a
        // cast made one argument of them all
        let mut depth = 0i64;
        let comma = clean[opening + 1..end - 1].iter().any(|&c| {
            depth += matches!(c, '(' | '[' | '{') as i64 - matches!(c, ')' | ']' | '}') as i64;
            c == ',' && depth == 0
        });
        if comma {
            continue;
        }
        let g1 = (h[2].unwrap() + body_start, h[3].unwrap() + body_start);
        let amp = (opening..g1.0).rev().find(|&i| clean[i] == '&').unwrap_or(usize::MAX);
        let symbol = clean[g1.0..g1.1].to_vec();
        let size = symbols.iter().find(|(s, _)| *s == symbol).unwrap().1;
        found.push((symbol, size, amp, body_start + h[1].unwrap(), end - 1));
    }
    Some(found)
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut ed = edits.to_vec();
    ed.sort();
    let mut text = source.to_vec();
    for (a, b, t) in ed.iter().rev() {
        let mut out = text[..(*a).min(text.len())].to_vec();
        out.extend_from_slice(t);
        out.extend_from_slice(&text[(*b).min(text.len())..]);
        text = out;
    }
    text
}

fn address_values(source: &[char], clean: &[char], low: usize, high: usize, declared: &[(Text, Text)]) -> Vec<(String, Text)> {
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let region = slice(clean, low, high);
    let guard = re(r"(?:,|(?<![=!<>])=|(?<![\w])(?!(?:if|while|switch|return|sizeof)\b)[A-Za-z_]\w*\()\s*\Z");
    for (symbol, kind) in declared {
        let p = re(&format!(r"(?&){}\s*\+\s*({NUMBER})\b(?=\s*[,);])", st(symbol)));
        for h in p.find_all(region) {
            let (start, end) = (low + h[0].unwrap(), low + h[1].unwrap());
            if guard.search(&clean[..start], 0).is_some() {
                edits.push((start, end, cs(&format!("({} *)((s8 *)&{} + {})", st(kind), st(symbol), st(grp(region, &h, 1).unwrap())))));
            }
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    vec![(FAMILY.to_string(), apply(source, &edits))]
}

fn writes_re(temp: &str) -> String {
    format!(r"(?<![\w.>]){temp}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{temp}\b|\b{temp}\s*(?:\+\+|--)")
}

/// Whether `value` reads only this function's own words, which no store or call between here and its use can write:
/// its statement may then be written where the temporary was used.
fn steady(source: &[char], name: &[char], value: &[char]) -> bool {
    let Some(part) = view(source, name) else { return false };
    let text = super::csource::blank(value);
    let memory = r"->|\.[A-Za-z_]|\[|M2C_|(?:^|[(+\-*/%&|^<>=!~,?:])\s*[*&](?![&=])|\(\s*(?:[su](?:8|16|32)|int|unsigned)\s*\**\s*\)\s*[*&]";
    if re(memory).search(&text, 0).is_some() {
        return false;
    }
    re(r"(?<![\w.])[A-Za-z_]\w*").find_all(&text).iter().all(|m| {
        let word: String = text[m[0].unwrap()..m[1].unwrap()].iter().collect();
        matches!(word.as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "int" | "unsigned")
            || super::statement_across_call::own_word(&part, &word).is_some()
    })
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let name_of = name;
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let mut outside = clean[..span.0].to_vec();
    outside.extend_from_slice(&clean[span.1.min(clean.len())..]);
    let mut declared: Vec<(Text, Text)> = vec![];
    let dp = re_m(&format!(r"^[ \t]*extern\s+(M2C_UNK(?:32|16)?)\s+({IDENT})\s*;"));
    for m in dp.find_all(&outside) {
        let (kind, sym) = (grp(&outside, &m, 1).unwrap().to_vec(), grp(&outside, &m, 2).unwrap().to_vec());
        match declared.iter_mut().find(|(s, _)| *s == sym) {
            Some(slot) => slot.1 = kind,
            None => declared.push((sym, kind)),
        }
    }
    let symbols: Vec<(Text, usize)> = declared.iter().map(|(s, k)| (s.clone(), size_of(k))).collect();
    if symbols.is_empty() {
        return Ok(vec![]);
    }
    let values = address_values(source, &clean, opening + 1, span.1, &declared);
    let Some(found) = sites(&clean, opening + 1, span.1, &symbols) else { return Ok(values) };
    if found.is_empty() {
        return Ok(values);
    }
    let body = slice(&clean, opening + 1, span.1);
    let kind_of = |s: &Text| -> String { st(&declared.iter().find(|(d, _)| d == s).unwrap().1) };
    let (mut element, mut byte): (Vec<(usize, usize, Text)>, Vec<(usize, usize, Text)>) = (vec![], vec![]);
    let mut folded: Vec<Text> = vec![];
    let mut temps: Vec<(Text, Vec<usize>)> = vec![];
    let mut usable = true;
    let ident_full = cs(IDENT);
    for (symbol, size, amp, low, high) in &found {
        let seg = slice(&clean, *low, *high);
        let offset = strip(seg);
        let lead = low + seg.len() - lstrip(seg).len();
        byte.push((*amp, *high, cs(&format!("({} *)((s8 *)&{} + {})", kind_of(symbol), st(symbol), st(strip(slice(source, lead, *high)))))));
        if fullmatch(&[&ident_full], 0, offset).is_some() {
            match temps.iter_mut().find(|(t, _)| t == offset) {
                Some(slot) => {
                    if !slot.1.contains(size) {
                        slot.1.push(*size);
                    }
                }
                None => temps.push((offset.to_vec(), vec![*size])),
            }
            continue;
        }
        match scaled(slice(source, lead, *high), *size)? {
            None => usable = false,
            Some(s) => element.push((lead, *high, cs(&s))),
        }
    }
    let mut fold_byte = byte.clone();
    for (temp, sizes) in &temps {
        let t = e(temp);
        let writes = re(&writes_re(&t)).find_all(body);
        let uses = re(&format!(r"\b{t}\b")).find_all(body).len();
        let offsets = found.iter().filter(|(_, _, _, low, high)| strip(slice(&clean, *low, *high)) == &temp[..]).count();
        let declarations = re(&format!(r"\b{IDENT}\s+{t}\s*;")).find_all(body).len();
        let plain = if writes.len() == 1 {
            let tail = slice_from(body, writes[0][0].unwrap());
            re(&format!(r"{t}\s*=\s*([^;]+);")).match_at(tail, 0).map(|m| (tail, m))
        } else {
            None
        };
        let Some((tail, plain)) = plain.filter(|_| sizes.len() == 1 && uses == offsets + 1 + declarations) else {
            usable = false;
            continue;
        };
        let w0 = writes[0][0].unwrap();
        let value_start = opening + 1 + w0 + plain[2].unwrap();
        let value_end = opening + 1 + w0 + plain[3].unwrap();
        match scaled(slice(source, value_start, value_end), sizes[0])? {
            None => usable = false,
            Some(s) => element.push((value_start, value_end, cs(&s))),
        }
        let value = slice(source, value_start, value_end);
        let names: Vec<Text> = re(&format!(r"(?<!\w){IDENT}")).find_all(value).iter().map(|m| value[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let has_call = re(&format!(r"\(\s*{IDENT}\s*\(|{IDENT}\s*\(")).search(value, 0).is_some();
        let assigned = names.iter().any(|n| re(&writes_re(&e(n))).search(body, 0).is_some());
        if !has_call && !assigned && steady(source, name_of, value) {
            let statement_start = opening + 1 + w0;
            let statement_end = opening + 1 + w0 + plain[1].unwrap();
            let line_start = (0..statement_start).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
            let Some(line_end) = (statement_end..source.len()).find(|&i| source[i] == '\n') else { return Err(()) };
            let whole = strip(slice(source, line_start, statement_start)).is_empty() && strip(slice(source, statement_end, line_end)).is_empty();
            let from: Text = cs(&format!("+ {})", st(temp)));
            let to: Text = cs(&format!("+ ({}))", st(value)));
            fold_byte = fold_byte
                .into_iter()
                .map(|(a, b, t)| (a, b, replace_all(&t, &from, &to)))
                .collect();
            fold_byte.push(if whole { (line_start, line_end + 1, vec![]) } else { (statement_start, statement_end, vec![]) });
            folded.push(temp.clone());
        }
        let _ = tail;
    }
    let mut result: Vec<(String, Text)> = vec![];
    if usable && !element.is_empty() {
        result.push((FAMILY.to_string(), apply(source, &element)));
    }
    result.push((FAMILY.to_string(), apply(source, &byte)));
    if !folded.is_empty() {
        result.push((FAMILY.to_string(), apply(source, &fold_byte)));
    }
    for child in values {
        if !result.contains(&child) {
            result.push(child);
        }
    }
    Ok(result)
}

/// `str.replace(from, to)`.
fn replace_all(t: &[char], from: &[char], to: &[char]) -> Text {
    let (mut out, mut i) = (vec![], 0);
    while i < t.len() {
        if t[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unknown_symbol_offset_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(value: &str) -> Vec<String> {
        let source = format!("extern M2C_UNK D_1;\nvoid f(s32 i, s32 *p) {{\n    s32 t;\n    t = {value};\n    g();\n    *(&D_1 + t) = 0;\n}}\n");
        variants(&cs(&source), &cs("f")).unwrap().into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_value_is_moved_to_its_use_only_from_the_function_s_own_words() {
        assert!(kids("i * 8").iter().any(|t| t.contains("+ (i * 8))")));
        for value in ["*p * 8", "p[1] * 8", "D_2 * 8", "p->x * 8", "M2C_FIELD(p, s32 *, 4) * 8", "(s32)*p * 8"] {
            assert!(!kids(value).iter().any(|t| t.contains(&format!("+ ({value}))"))), "{value}");
        }
    }
}
