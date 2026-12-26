//! float_literal_global.py: a float global the function only reads, written as the literal its pool word encodes. Complete.
//! `literal` formats with Rust's correctly rounded `{:e}` digits to reproduce Python's `%g` and `repr(float)`.
use super::csource::{blank, splitlines, strip};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, lstrip, slice, slice_from, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape, rx};
use crate::pyre::IGNORECASE;

type Text = Vec<char>;
type Spans = Vec<(usize, usize)>;

const FAMILY: &str = "float_literal_global";
const LIMIT: usize = 8; // symbols with a child of their own; the combination takes every qualifying symbol
const SCAN: usize = 256; // symbols looked at per function
const WORD_TYPES: [&str; 6] = ["s32", "u32", "int", "unsigned", "M2C_UNK", "M2C_UNK32"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn ends_with_any(t: &[char], any: &[&str]) -> bool {
    any.iter().any(|s| {
        let s = cs(s);
        t.len() >= s.len() && t[t.len() - s.len()..] == s[..]
    })
}

/// Python `'%.{p}g' % value` for a finite value.
fn fmt_g(value: f64, p: usize) -> String {
    let neg = value.is_sign_negative();
    let abs = value.abs();
    let sci = format!("{:.*e}", p - 1, abs);
    let (mant, exp) = sci.split_once('e').unwrap();
    let x: i32 = exp.parse().unwrap();
    let body = if x < -4 || x >= p as i32 {
        let mut m = mant.to_string();
        if m.contains('.') {
            m = m.trim_end_matches('0').trim_end_matches('.').to_string();
        }
        format!("{m}e{}{:02}", if x < 0 { '-' } else { '+' }, x.abs())
    } else {
        let mut f = format!("{:.*}", (p as i32 - 1 - x) as usize, abs);
        if f.contains('.') {
            f = f.trim_end_matches('0').trim_end_matches('.').to_string();
        }
        f
    };
    if neg { format!("-{body}") } else { body }
}

/// Python `repr(float)`.
pub fn py_repr(value: f64) -> String {
    let neg = value.is_sign_negative();
    let sci = format!("{:e}", value.abs());
    let (mant, exp) = sci.split_once('e').unwrap();
    let x: i32 = exp.parse().unwrap();
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let n = digits.len() as i32;
    let body = if x < -4 || x >= 16 {
        let rest = &digits[1..];
        format!("{}{}{}e{}{:02}", &digits[..1], if rest.is_empty() { "" } else { "." }, rest, if x < 0 { '-' } else { '+' }, x.abs())
    } else if x >= 0 {
        if n <= x + 1 {
            format!("{}{}.0", digits, "0".repeat((x + 1 - n) as usize))
        } else {
            format!("{}.{}", &digits[..(x + 1) as usize], &digits[(x + 1) as usize..])
        }
    } else {
        format!("0.{}{}", "0".repeat((-x - 1) as usize), digits)
    };
    if neg { format!("-{body}") } else { body }
}

/// `literal(word)`: the C literal whose f32 has exactly the bits `word`, or `None` when it is not a plausible literal.
pub fn literal(word: i128) -> Option<String> {
    if !(0..=0xFFFF_FFFF).contains(&word) {
        return None;
    }
    let word = word as u32;
    // FLT_MAX, the start of a search for the least: outside the range a scale or a distance has, and no other word's shape
    if word & 0x7FFF_FFFF == 0x7F7F_FFFF {
        return Some(if word >> 31 == 1 { "(-3.4028235e+38f)" } else { "3.4028235e+38f" }.to_string());
    }
    let exponent = ((word >> 23) & 0xFF) as i32;
    if exponent == 0 || exponent == 0xFF || !(-32 <= exponent - 127 && exponent - 127 < 32) {
        return None;
    }
    let value = f32::from_bits(word) as f64;
    if !value.is_finite() {
        return None;
    }
    let mut found = None;
    for digits in 1..10 {
        let text = fmt_g(value, digits);
        let back: f64 = text.parse().ok()?;
        if (back as f32).to_bits() == word {
            found = Some(text);
            break;
        }
    }
    let text: f64 = found?.parse().ok()?;
    let mut text = py_repr(text);
    if !text.contains('e') && !text.contains('.') {
        text.push_str(".0");
    }
    text.push('f');
    Some(if text.starts_with('-') { format!("({text})") } else { text })
}

pub fn declared_float(symbol: &[char], texts: &[&[char]]) -> bool {
    let mut found = false;
    let pattern = re_m(&format!(
        r"^[ \t]*((?:(?:extern|static|const|volatile)[ \t]+)*)({IDENT})[ \t]*(\**)[ \t]*{}[ \t]*(\[[^\]]*\])?[ \t]*(?:=[^;]*)?;", esc(symbol)));
    for text in texts {
        let clean = blank(text);
        for m in finditer(&pattern, &clean, 0, clean.len()) {
            let ty = txt(group(&clean, &m, 2));
            let flags = group(&clean, &m, 1);
            let volatile = flags.split(|c| crate::scan::py_isspace(*c)).any(|w| w == &cs("volatile")[..]);
            found = (ty == "f32" || ty == "float" || WORD_TYPES.contains(&ty.as_str())) && group(&clean, &m, 3).is_empty() && m[8].is_none() && !volatile;
        }
    }
    found
}

/// A number as GAS or spimdisasm writes an immediate (`0x21`, `-0x1C2C`, `16`).
fn immediate(text: &str) -> Option<i64> {
    let text = text.trim();
    let (neg, body) = match text.strip_prefix('-') { Some(rest) => (true, rest), None => (false, text) };
    let value = match body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => body.parse::<i64>().ok()?,
    };
    Some(if neg { -value } else { value })
}

/// `raw_float_loads(symbol, asm)`: true when `symbol` is an automatic name (`D_0020E3D4`) and the target loads its
/// address only with `lwc1` through a raw `lui $at, 0xHI` / `lwc1 $f, LO($at)` pair, the numbers left unrelocated.
/// An N64 overlay linked without its KSEG0 bit (its literal pool at 0x0020E3D4 rather than 0x8020E3D4) is
/// disassembled that way: a 957-instruction state function read 47 pool floats so, `float_loads` saw none of them,
/// and its `*(f32 *)0x20E3D4` reads stayed casts that the compiler reloads at every use while the game's literals were
/// shared, hoisted out of a loop and kept in saved registers. Any other use of the address through `$at` (a store, a
/// word load, an `addiu`) makes it a variable, never a literal.
pub fn raw_float_loads(symbol: &[char], asm: &[char]) -> bool {
    let name = txt(symbol);
    let Some(hexd) = name.strip_prefix("D_") else { return false };
    if hexd.len() != 8 || !hexd.chars().all(|c| c.is_ascii_hexdigit()) {
        return false;
    }
    let Ok(wanted) = i64::from_str_radix(hexd, 16) else { return false };
    let asm = txt(asm);
    let (mut high, mut loads): (Option<i64>, usize) = (None, 0);
    for line in asm.lines() {
        let mut code = String::new();
        let mut rest = line;
        while let Some(at) = rest.find("/*") {
            code.push_str(&rest[..at]);
            code.push(' ');
            rest = match rest[at..].find("*/") { Some(end) => &rest[at + end + 2..], None => "" };
        }
        code.push_str(rest);
        let code = code.trim();
        let Some((op, operands)) = code.split_once(char::is_whitespace) else { continue };
        let parts: Vec<&str> = operands.split(',').map(str::trim).collect();
        if op == "lui" && parts.len() == 2 && parts[0] == "$at" {
            high = immediate(parts[1]).map(|v| (v & 0xFFFF) << 16);
            continue;
        }
        let Some(base) = high else { continue };
        let Some(last) = parts.last() else { continue };
        let offset = if let Some(inner) = last.strip_suffix("($at)") {
            immediate(inner)
        } else if op == "addiu" && parts.len() == 3 && parts[1] == "$at" {
            immediate(parts[2])
        } else {
            None
        };
        let Some(offset) = offset else { continue };
        if (base + offset) & 0xFFFF_FFFF != wanted {
            continue;
        }
        if op != "lwc1" {
            return false;
        }
        loads += 1;
    }
    loads > 0
}

pub fn float_loads(symbol: &[char], asm: &[char]) -> bool {
    let mut loads = 0;
    let s = esc(symbol);
    let pattern = re(&format!(r"%(?:hi|lo|gp_rel)\(\s*{s}\s*(?:[+-][^)]*)?\)"));
    let comment = re(r"/\*.*?\*/");
    let hi = re(r"lui\s+\$at\s*,\s*%hi\(");
    let at = re(&format!(r"lwc1\s+\$\w+\s*,\s*%lo\(\s*{s}\s*\)\s*\(\s*\$at\s*\)"));
    let gp = re(&format!(r"lwc1\s+\$\w+\s*,\s*%gp_rel\(\s*{s}\s*\)\s*\(\s*\$gp\s*\)"));
    for line in splitlines(asm) {
        if pattern.search(line, 0).is_none() {
            continue;
        }
        let code = strip(&super::wave3_m_util::sub(&comment, &cs(" "), line, 0)).to_vec();
        if hi.match_at(&code, 0).is_some() {
            continue;
        }
        if at.match_at(&code, 0).is_some() || gp.match_at(&code, 0).is_some() {
            loads += 1;
            continue;
        }
        return false;
    }
    loads > 0
}

fn ends_amp(before: &[char]) -> bool {
    before.last() == Some(&'&') && !(before.len() >= 2 && before[before.len() - 2..] == ['&', '&'])
}

pub fn reads(part: &View, symbol: &[char]) -> Option<Spans> {
    let mut spans = vec![];
    let body = &part.clean;
    let region = slice(body, part.opening, part.end);
    let after_re = re(r"(?:\+\+|--|\[|\(|\.|->|(?:[-+*/%&|^]|<<|>>)?=(?!=))");
    for m in re(&format!(r"(?<![\w.]){}\b", esc(symbol))).find_all(region) {
        let (start, end) = (part.opening + m[0].unwrap(), part.opening + m[1].unwrap());
        let before = rstrip(slice(body, 0, start));
        let after = lstrip(slice_from(body, end));
        if ends_amp(before) {
            return None;
        }
        if ends_with_any(before, &["->", ".", "++", "--"]) {
            return None;
        }
        if after_re.match_at(after, 0).is_some() {
            return None;
        }
        spans.push((start, end));
    }
    if spans.is_empty() { None } else { Some(spans) }
}

/// The reads of an automatic symbol's address in two more spellings a search leaves: a member of an anonymous record at a raw
/// base, `((struct { char pad[0x2008]; volatile f32 value; } *) 0x100000)->value`, and through a helper that only casts,
/// `*as_float(0x102008)`. `None` when one of them is written or its address taken: the word is a variable.
pub(crate) fn placed_reads(part: &View, symbol: &[char], types: &str) -> Option<Spans> {
    let address = i64::from_str_radix(txt(symbol).strip_prefix("D_")?, 16).ok()?;
    let body = &part.clean;
    let number = |t: &[char]| {
        let t = txt(t).to_lowercase();
        t.strip_prefix("0x").map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok())
    };
    let mut spans = vec![];
    let record = format!(
        r"\(\(struct \{{ (?:char|u8|s8) \w+\[(?P<n>0[xX][0-9A-Fa-f]+|\d+)\]; (?:volatile )?(?:{types}) (?P<m>\w+); \}} \*\) ?(?P<b>0[xX][0-9A-Fa-f]+)\)->(?P<f>\w+)\b"
    );
    for m in finditer(&re(&record), body, part.opening, part.end) {
        if let (Some(pad), Some(base)) = (number(group(body, &m, 1)), number(group(body, &m, 3))) {
            if pad + base == address && group(body, &m, 2) == group(body, &m, 4) {
                spans.push((m[0]?, m[1]?));
            }
        }
    }
    let helper = format!(
        r"\b(?:{types})\s*\*\s*(?P<h>{IDENT})\(\s*(?:int|s32|u32|unsigned|unsigned int)\s+(?P<a>\w+)\s*\)\s*\{{\s*return\s+\((?:{types}) \*\)\s*\(?(?P<u>\w+)\)?\s*;\s*\}}"
    );
    for m in finditer(&re(&helper), body, 0, part.opening) {
        if group(body, &m, 2) != group(body, &m, 3) {
            continue;
        }
        let call = format!(r"\*\s*{}\(\s*(?P<n>0[xX][0-9A-Fa-f]+)\s*\)", esc(group(body, &m, 1)));
        for c in finditer(&re(&call), body, part.opening, part.end) {
            if number(group(body, &c, 1)) == Some(address) {
                spans.push((c[0]?, c[1]?));
            }
        }
    }
    let (written, taken) = (re(r"\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))"), re(r"(?:(?<!&)&|\+\+|--)\s*$"));
    let whole = |&(start, end): &(usize, usize)| written.match_at(slice_from(body, end), 0).is_none() && taken.search(slice(body, 0, start), 0).is_none();
    spans.iter().all(whole).then_some(spans)
}

fn address_reads(part: &View, symbol: &[char]) -> Option<Spans> {
    let auto = fullmatch(&[&cs(r"D_([0-9A-Fa-f]{8})")], 0, symbol)?;
    let hexd: Text = group(symbol, &auto, 1).iter().copied().skip_while(|c| *c == '0').collect();
    let mut spans = vec![];
    let body = &part.clean;
    // (`*((f32 *) 0x20E3D4)` too, as the permuter prints a saved C)
    let pattern = rx(&[&cs(&format!(r"\*\s*\(?\s*\(\s*(?:const\s+)?(?:f32|float)\s*\*\s*\)\s*\(?\s*0[xX]0*{}\b[uU]?\s*\)?", txt(&hexd)))], IGNORECASE);
    let after_re = re(r"(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))");
    for m in finditer(&pattern, body, part.opening, part.end) {
        let (start, mut end) = (m[0].unwrap(), m[1].unwrap());
        let mut text = body[start..end].to_vec();
        let count = |t: &[char], c: char| t.iter().filter(|x| **x == c).count();
        if count(&text, '(') != count(&text, ')') {
            if text.last() == Some(&')') {
                end -= 1;
                text.pop();
            }
            if count(&text, '(') != count(&text, ')') {
                continue;
            }
        }
        let before = rstrip(slice(body, 0, start));
        let after = lstrip(slice_from(body, end));
        if ends_amp(before) {
            return None;
        }
        if after_re.match_at(after, 0).is_some() || ends_with_any(before, &["++", "--"]) {
            return None;
        }
        spans.push((start, end));
    }
    spans.extend(placed_reads(part, symbol, "f32|float")?);
    if spans.is_empty() { None } else { Some(spans) }
}

fn holder(part: &View, spans: &[(usize, usize)], text: &[char]) -> Option<Vec<Edit>> {
    let body = &part.clean;
    let after_re = re(r"(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))");
    for &(start, end) in spans {
        let before = slice(body, 0, start);
        let assign = re(&format!(r"(?:^|[;{{}}])\s*({IDENT})\s*=\s*$")).search(before, 0);
        let stop = re(r"\s*;").match_at(slice_from(body, end), 0);
        // `f(g + (t = D_POOL))`: the assignment inside an expression holds it just as a statement does
        let inner = re(&format!(r"\(\s*({IDENT})\s*=\s*$")).search(before, 0);
        let close = re(r"\s*\)").match_at(slice_from(body, end), 0);
        let (assign, stop, nested) = match (assign, stop, inner, close) {
            (Some(a), Some(s), _, _) => (a, s, false),
            (_, _, Some(a), Some(s)) => (a, s, true),
            _ => continue,
        };
        let local = group(before, &assign, 1).to_vec();
        let opened = if nested { assign[0].unwrap() } else { assign[2].unwrap() };
        let written = assign[2].unwrap();
        let statement = (opened, end + stop[1].unwrap());
        let region = slice(body, part.opening, part.end);
        let l = esc(&local);
        let Some(declaration) = re_m(&format!(r"^[ \t]*(?:f32|float)[ \t]+{l}[ \t]*;[ \t]*\n")).search(region, 0) else { continue };
        let (dstart, dend) = (part.opening + declaration[0].unwrap(), part.opening + declaration[1].unwrap());
        let mut reads = vec![];
        for m in re(&format!(r"(?<![\w.>]){l}\b")).find_all(region) {
            let at = part.opening + m[0].unwrap();
            if at == written {
                continue;
            }
            if dstart <= at && at < dend {
                continue;
            }
            let after = lstrip(slice_from(body, at + local.len()));
            let prior = rstrip(slice(body, 0, at));
            if after_re.match_at(after, 0).is_some() || ends_with_any(prior, &["&", "++", "--"]) {
                return None;
            }
            reads.push((at, at + local.len(), text.to_vec()));
        }
        if reads.is_empty() {
            continue;
        }
        let src = &part.source;
        let line = src[..statement.0.min(src.len())].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
        let tail: isize = src.iter().skip(statement.1).position(|c| *c == '\n').map_or(-1, |p| (statement.1 + p) as isize);
        // `source[a:tail]` with tail == -1 stops one short of the end, as Python's slice does
        let stop_at = if tail < 0 { src.len().saturating_sub(1) } else { tail as usize };
        let whole = strip(slice(src, line, statement.0)).is_empty() && strip(slice(src, statement.1, stop_at)).is_empty();
        let cut = if whole { (line, (tail + 1) as usize) } else { statement };
        let mut out = reads;
        out.push(if nested { (statement.0, statement.1, text.to_vec()) } else { (cut.0, cut.1, vec![]) });
        out.push((dstart, dend, vec![]));
        return Some(out);
    }
    None
}

/// `variants(source, name, header='', asm='', words=None)`; `words` is the caller's dict as ordered pairs.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], words: &[(Text, i128)]) -> Vec<(String, Text)> {
    if words.is_empty() || asm.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let mut outside = blank(slice(source, 0, part.opening));
    outside.push(' ');
    outside.extend(blank(slice_from(source, part.end)));
    let (mut edits, mut holders): (Vec<Vec<Edit>>, Vec<Vec<Edit>>) = (vec![], vec![]);
    let mut sorted: Vec<&(Text, i128)> = words.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    sorted.truncate(SCAN);
    // a raw pool word that is 0.0 may be a variable: only beside another word of the pool that is plainly a constant
    let pool = sorted.iter().any(|(s, w)| literal(*w).is_some() && raw_float_loads(s, asm));
    for (symbol, word) in sorted {
        if fullmatch(&[&cs(IDENT)], 0, symbol).is_none() || symbol == name {
            continue;
        }
        let zero = || (*word == 0 && pool && raw_float_loads(symbol, asm)).then(|| "0.0f".to_string());
        let Some(text) = literal(*word).or_else(zero) else { continue };
        let text = cs(&text);
        if !float_loads(symbol, asm) && !raw_float_loads(symbol, asm) {
            continue;
        }
        let cast = address_reads(&part, symbol);
        let spans = if declared_float(symbol, &[header, source]) { reads(&part, symbol) } else { None };
        let Some(mut spans) = spans else {
            if let Some(cast) = cast {
                edits.push(cast.iter().map(|&(s, e)| (s, e, text.clone())).collect());
                if let Some(held) = holder(&part, &cast, &text) {
                    holders.push(held);
                }
            }
            continue;
        };
        spans.extend(cast.unwrap_or_default());
        if let Some(held) = holder(&part, &spans, &text) {
            holders.push(held);
        }
        let uses = re(&format!(r"(?<![\w.]){}\b", esc(symbol))).find_all(&outside).len();
        let declarations = re_m(&format!(r"^[ \t]*(?:(?:extern|static|const)[ \t]+)*{IDENT}[ \t]+{}[ \t]*;", esc(symbol))).find_all(&outside).len();
        if uses > declarations {
            continue;
        }
        edits.push(spans.iter().map(|&(s, e)| (s, e, text.clone())).collect());
    }
    let mut out: Vec<(String, Text)> = vec![];
    let mut all: Vec<Text> = edits.iter().take(LIMIT).map(|one| edit(source, one)).collect();
    all.extend(holders.iter().take(LIMIT).map(|one| edit(source, one)));
    if edits.len() > 1 {
        let flat: Vec<Edit> = edits.iter().flatten().cloned().collect();
        all.push(edit(source, &flat));
    }
    // the function's raw double constants in the same child: one of the two kinds alone reads like a step back
    for widened in [false, true] {
        let doubles = super::double_literal_global::raw_edits(&part, asm, words, widened);
        if !edits.is_empty() && !doubles.is_empty() {
            let flat: Vec<Edit> = edits.iter().flatten().cloned().chain(doubles).collect();
            all.push(edit(source, &flat));
        }
    }
    for t in all {
        let item = (FAMILY.to_string(), t);
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_literal_global.variants" => {
            let words: Vec<(Text, i128)> = if a[4] == "none" {
                vec![]
            } else {
                items(a[4]).iter().map(|p| { let kv = items(p); (text(kv[0]), kv[1].parse().unwrap()) }).collect()
            };
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &words);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel f\n    /* 1E5B768 8026BB88 3C010021 */  lui        $at, 0x21\n    /* 1E5B76C 8026BB8C C420E3D4 */  lwc1       $fv0, -0x1C2C($at)\n    /* 1E5B770 8026BB90 3C010021 */  lui        $at, 0x21\n    /* 1E5B774 8026BB94 AC20E3D8 */  sw         $zero, -0x1C28($at)\n";

    #[test]
    fn raw_pool_pairs_count_as_float_loads() {
        assert!(raw_float_loads(&cs("D_0020E3D4"), &cs(ASM)));
        assert!(!raw_float_loads(&cs("D_0020E3D8"), &cs(ASM)), "a store makes the word a variable");
        assert!(!raw_float_loads(&cs("D_0020E3DC"), &cs(ASM)), "an address the code never reads");
        assert!(!raw_float_loads(&cs("flt_x"), &cs(ASM)), "only automatic names carry their address");
    }

    #[test]
    fn a_local_set_inside_an_expression_is_the_literal_too() {
        let asm = cs("lui $at, %hi(D_800C0EE0)\nlwc1 $f20, %lo(D_800C0EE0)($at)\n");
        let source = cs("extern f32 D_800C0EE0;\nvoid f(f32 g, f32 v) {\n    f32 t;\n\n    use((f64) (g + (t = D_800C0EE0)));\n    use((f64) (v + t));\n}\n");
        let out = variants(&source, &cs("f"), &[], &asm, &[(cs("D_800C0EE0"), 0x3F800000_i128)]);
        let texts: Vec<String> = out.iter().map(|(_, t)| txt(t)).collect();
        assert!(texts.iter().any(|t| t.contains("(g + 1.0f));") && t.contains("(v + 1.0f));") && !t.contains("f32 t;")), "{texts:?}");
    }

    #[test]
    fn absolute_reads_become_literals_from_raw_pairs() {
        let source = cs("void f(f32 *p) {\n    p[0] = *(f32 *)0x20E3D4 * p[1];\n    p[2] = *(f32 *)0x20E3D4;\n}\n");
        let words = vec![(cs("D_0020E3D4"), 0x3D4CCCCD_i128)];
        let out = variants(&source, &cs("f"), &[], &cs(ASM), &words);
        let texts: Vec<String> = out.iter().map(|(_, t)| txt(t)).collect();
        assert!(texts.iter().any(|t| t.contains("p[0] = 0.05f") && t.contains("p[2] = 0.05f;")), "{texts:?}");
        let printed = cs("void f(f32 *p) {\n    p[0] = (*((f32 *) 0x20E3D4)) * p[1];\n    p[2] = *((f32 *) 0x20E3D4);\n}\n");
        let texts: Vec<String> = variants(&printed, &cs("f"), &[], &cs(ASM), &words).iter().map(|(_, t)| txt(t)).collect();
        assert!(texts.iter().any(|t| t.contains("p[0] = (0.05f) * p[1];") && t.contains("p[2] = 0.05f;")), "{texts:?}");
        let none = variants(&source, &cs("f"), &[], &cs(ASM.replace("lwc1       $fv0", "lw         $v0").as_str()), &words);
        assert!(none.is_empty(), "a word loaded into an integer register is not a float literal");
    }

    #[test]
    fn a_record_at_a_raw_base_and_a_casting_helper_are_reads_too() {
        let asm = "lui $at, 0x10\nlwc1 $f22, 0x2008($at)\nlui $at, 0x10\nlwc1 $f2, 0x200C($at)\nlui $at, 0x10\nldc1 $f4, 0x2018($at)\n";
        let source = "inline static f32 *as_float(int a) { return (f32 *) a; }\nvoid f(f32 *p) {\n    p[0] = ((struct { char pad[0x2008]; volatile f32 value; } *)0x100000)->value;\n    p[1] = *as_float(0x10200C) + *((f64 *) 0x102018);\n}\n";
        let words = [(cs("D_00102008"), 0x7F7FFFFF_i128), (cs("D_0010200C"), 0x428C0000), (cs("D_00102018"), 0x4072C00000000000)];
        let texts = |source: &str| variants(&cs(source), &cs("f"), &[], &cs(asm), &words).iter().map(|(_, t)| txt(t)).collect::<Vec<_>>();
        let out = texts(source);
        assert!(out.iter().any(|t| t.contains("p[0] = 3.4028235e+38f;") && t.contains("p[1] = 70.0f + 300.0;")), "{out:?}");
        let written = texts(&source.replace("p[0] = ((struct", "p[0] = 1.0f;\n    ((struct").replace("->value;", "->value = 2.0f;"));
        assert!(!written.iter().any(|t| t.contains("3.4028235e+38f")), "{written:?}");
    }

    #[test]
    fn a_raw_zero_counts_only_beside_a_constant() {
        let asm = "lui $at, 0x10\nlwc1 $f22, 0x2008($at)\nlui $at, 0x10\nlwc1 $f2, 0x200C($at)\n";
        let source = "void f(f32 *p) {\n    p[0] = *(f32 *) 0x102008 + *(f32 *) 0x10200C;\n}\n";
        let texts = |second: i128| variants(&cs(source), &cs("f"), &[], &cs(asm), &[(cs("D_00102008"), 0), (cs("D_0010200C"), second)]).iter().map(|(_, t)| txt(t)).collect::<Vec<_>>();
        let both = texts(0x3F800000);
        assert!(both.iter().any(|t| t.contains("p[0] = 0.0f+ 1.0f;")), "{both:?}");
        assert!(texts(0).is_empty());
    }
}
