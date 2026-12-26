//! double_literal_global.py: a double global the function only reads, written as the double literal its eight bytes hold.
//!
//! IDO `-mips1` loads an f64 as two `lwc1` through one `lui $at`, `%lo(S)` and `%lo(S + 0x4)` (the listing may name the
//! second word, and the `lui`, `D_<S+4>`). With the pool's constants `extern f64`, ugen forgets the halfword it has just
//! stored (a 127-instruction N64 cone builder: 250, the literal for one symbol with the fold below: 0). Each symbol has
//! a child of its own; the combination leaves out one whose `lui` names `S + 4`, which a linker may refuse as two
//! addresses. A temporary reused for another value, `t = (f32) (E); s = t;` with the literal in `E`, is also offered
//! folded to `s = (f32) (E);` (`reused_float_temp_store_inline`), since the literal and the fold are each worse alone.
//! A local that only holds the global (`f64 t; t = D_X;`) is also offered gone, the literal at each of its reads: the
//! declared local keeps an 8-byte frame home at -O2 (a 116-instruction N64 rotation matrix builder: frame 0x58 against
//! 0x50, 10 -> 8, then exact; the literal written to `t` alone ties).
//! A double passed to a call in `$a2`/`$a3` (`lui $at; lw $a2, %lo(D)($at); lw $a3, %lo(D+4)($at)`) m2c writes as two
//! words, `f(6, 3, D_8033FD48, D_8033FD4C, 0)`, both `extern s32`: the literal is put where the pair stood and both
//! externs go, and the callee's prototype, when it lists parameters, takes `()` so the double is passed as one.
//! A shared `lui $at` needs the literal; two externs have two.
//! A constant a draft declared `extern f64 D[];` and reads only as `D[0]` is taken the same way, the literal for the
//! whole read (SN GCC 2.8.1, a 219-instruction double-math leaf with six such pool constants).
//! With every literal in place, a constant stored to a byte global (`G = 1;`) is also offered below each of the plain
//! stores that follow it. GCC 2.7.2's scheduler makes a store of a byte wait for a load from a fixed address (it may
//! overlap; a wider store to a record is taken not to), and a literal is loaded from constant memory, which nothing
//! overlaps: a draft tuned with the `extern f64` has its byte stores in an order only that dependence gave (a
//! 73-instruction N64 function, KMC GCC 2.7.2: 100, the literals alone 290, with the store moved 0).
//! Complete. `words` values are taken as `i128` (the callers pass non-negative ints; anything outside 0..2**64 has no literal).
use super::csource::{blank, splitlines, strip};
use super::float_literal_global::{py_repr, reads};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, span, Edit};
use super::wave3_m_util::{fullmatch, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "double_literal_global";
const LIMIT: usize = 8; // symbols with a child of their own; the combination takes every qualifying symbol
const SCAN: usize = 256; // symbols looked at per function

fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn txt(t: &[char]) -> String { t.iter().collect() }

/// The temporary of `reused_float_temp_store_inline`'s rule, the same pattern.
const REUSED_TEMP: &str = r#"(?<![\w.>])(?P<t>[A-Za-z_]\w*)\s*=(?!=)\s*(?P<e>\(\s*(?:f32|float)\s*\)(?:(?!\b(?P=t)\b)[^;{}\"'])+?)\s*;\s*(?P<s>(?!(?P=t)\b)[A-Za-z_]\w*)\s*=\s*(?P=t)\s*;(?=(?:(?!\b(?P=t)\b)[\s\S])*(?<![\w.>*&])(?P=t)\s*=(?!=))(?![\s\S]*\}[^{}]*\b(?P=t)\b)"#;

/// `child` with every reused temporary whose value holds one of `literals` written straight into its destination.
fn folded(child: &[char], literals: &[&[char]]) -> Option<Text> {
    let clean = blank(child);
    let pattern = re(REUSED_TEMP);
    let edits: Vec<Edit> = finditer(&pattern, &clean, 0, clean.len())
        .into_iter()
        .filter_map(|m| {
            let (start, end) = (m[0]?, m[1]?);
            let value = slice(child, m[4]?, m[5]?);
            if !literals.iter().any(|l| value.windows(l.len()).any(|w| w == *l)) {
                return None;
            }
            let text = format!("{} = {};", txt(slice(child, m[6]?, m[7]?)), txt(value));
            Some((start, end, cs(&text)))
        })
        .collect();
    (!edits.is_empty()).then(|| edit(child, &edits))
}

/// The automatic name of the word four bytes into `symbol`.
fn second_word(symbol: &[char]) -> Option<String> {
    let name = txt(symbol);
    let address = u32::from_str_radix(name.strip_prefix("D_").filter(|a| a.len() == 8)?, 16).ok()?;
    Some(format!("D_{:08X}", address.checked_add(4)?))
}

/// Whether the target's `lui` for `symbol` names its second word instead.
fn lui_names_second(symbol: &[char], asm: &[char]) -> bool {
    let Some(second) = second_word(symbol) else { return false };
    let hi = |name: &str| re(&format!(r"%hi\(\s*{name}\s*\)")).search(asm, 0).is_some();
    hi(&second) && !hi(&esc(symbol))
}

/// `literal(value)`: the C literal whose f64 has exactly the bits `value`, or `None` when it is not a plausible literal.
pub fn literal(value: i128) -> Option<String> {
    if !(0..=0xFFFF_FFFF_FFFF_FFFFi128).contains(&value) { return None; }
    let bits = value as u64;
    let exponent = ((bits >> 52) & 0x7FF) as i64;
    if exponent == 0 || exponent == 0x7FF || !(1023 - 64 <= exponent && exponent < 1023 + 64) { return None; }
    let number = f64::from_bits(bits);
    if !number.is_finite() { return None; }
    let mut text = py_repr(number);
    // a small one keeps its exponent (`1.6059044372074283e-10`, a sine's coefficient); a large one is no source constant
    if text.contains("inf") || text.contains("nan") || (text.contains('e') && !text.contains("e-")) { return None; }
    if !text.contains('.') && !text.contains('e') { text.push_str(".0"); }
    Some(if text.starts_with('-') { format!("({text})") } else { text })
}

/// `extern f64 D[];`: a pool constant a draft declared as an array and reads as `D[0]`.
fn declared_double_array(symbol: &[char], texts: &[&[char]]) -> bool {
    let mut found = false;
    let pattern = re_m(&format!(r"^[ \t]*((?:(?:extern|static|const|volatile)[ \t]+)*)({IDENT})[ \t]+{}[ \t]*\[[ \t]*\][ \t]*;", esc(symbol)));
    for text in texts {
        let clean = blank(text);
        for m in finditer(&pattern, &clean, 0, clean.len()) {
            let ty = txt(group(&clean, &m, 2));
            let volatile = group(&clean, &m, 1).split(|c| crate::scan::py_isspace(*c)).any(|w| w == cs("volatile").as_slice());
            found = (ty == "f64" || ty == "double") && !volatile;
        }
    }
    found
}

/// Every mention of `symbol` in the body as the read `symbol[0]`, each span with its subscript; `None` when one is
/// anything else (another element, a store, its address).
fn first_element_reads(part: &View, symbol: &[char]) -> Option<Vec<(usize, usize)>> {
    let body = &part.clean;
    let region = slice(body, part.opening, part.end);
    let mention = re(&format!(r"(?<![\w.>&]){}\b", esc(symbol)));
    let element = re(r"\s*\[\s*0\s*\](?!\s*(?:\+\+|--|\[|\.|->|(?:[-+*/%&|^]|<<|>>)?=(?!=)))");
    let every = re(&format!(r"\b{}\b", esc(symbol))).find_all(region).len();
    let mut spans = vec![];
    for m in mention.find_all(region) {
        let (start, end) = (part.opening + m[0].unwrap(), part.opening + m[1].unwrap());
        if strip(slice(body, 0, start)).last() == Some(&'&') { return None; }
        let tail = element.match_at(slice_from(body, end), 0)?;
        spans.push((start, end + tail[1].unwrap()));
    }
    if spans.is_empty() || spans.len() != every { None } else { Some(spans) }
}

fn declared_double(symbol: &[char], texts: &[&[char]]) -> bool {
    let mut found = false;
    let pattern = re_m(&format!(r"^[ \t]*((?:(?:extern|static|const|volatile)[ \t]+)*)({IDENT})[ \t]*(\**)[ \t]*{}[ \t]*(\[[^\]]*\])?[ \t]*(?:=[^;]*)?;", esc(symbol)));
    for text in texts {
        let clean = blank(text);
        for m in finditer(&pattern, &clean, 0, clean.len()) {
            let ty = txt(group(&clean, &m, 2));
            let volatile = group(&clean, &m, 1).split(|c| crate::scan::py_isspace(*c)).any(|w| w == cs("volatile").as_slice());
            found = (ty == "f64" || ty == "double") && group(&clean, &m, 3).is_empty() && m[8].is_none() && !volatile;
        }
    }
    found
}

fn double_loads(symbol: &[char], asm: &[char]) -> bool {
    let mut loads = 0;
    let s = esc(symbol);
    let pattern = re(&format!(r"%(?:hi|lo|gp_rel)\(\s*{s}\s*(?:[+-][^)]*)?\)"));
    let comment = re(r"/\*.*?\*/");
    let codes: Vec<Text> = splitlines(asm).into_iter()
        .map(|line| strip(&sub(&comment, &cs(" "), line, 0)).to_vec())
        .filter(|c| !c.is_empty() && c.last() != Some(&':') && !c.starts_with(&cs(".")) && !c.starts_with(&cs("glabel")))
        .collect();
    let pair = re(&format!(r"lw\s+\$\w+\s*,\s*%lo\(\s*{s}\s*\)\s*\(\s*\$at\s*\)"));
    let second = re(r"lw\s+\$\w+\s*,\s*%lo\([^)]*\)\s*\(\s*\$at\s*\)");
    let hi_at = re(r"lui\s+\$at\s*,\s*%hi\(");
    let ldc1 = re(&format!(r"ldc1\s+\$\w+\s*,\s*%lo\(\s*{s}\s*\)\s*\(\s*\$at\s*\)"));
    let hi_sym = re(&format!(r"lui\s+\$at\s*,\s*%hi\(\s*{s}\s*\)"));
    // -mips1's pair of float loads: the first word, and the second by offset or by its own name.
    let low = re(&format!(r"lwc1\s+\$\w+\s*,\s*%lo\(\s*{s}\s*\)\s*\(\s*\$at\s*\)"));
    let offset = format!(r"{s}\s*\+\s*(?:0x)?4");
    let other = second_word(symbol).map_or(offset.clone(), |name| format!("(?:{offset}|{name})"));
    let high = re(&format!(r"lwc1\s+\$\w+\s*,\s*%lo\(\s*{other}\s*\)\s*\(\s*\$at\s*\)"));
    let paired = codes.iter().any(|c| high.match_at(c, 0).is_some());
    for (at, code) in codes.iter().enumerate() {
        if pattern.search(code, 0).is_none() { continue; }
        if paired && low.match_at(code, 0).is_some() { loads += 1; continue; }
        if paired && high.match_at(code, 0).is_some() { continue; }
        if hi_at.match_at(code, 0).is_some() { continue; }
        if ldc1.match_at(code, 0).is_some() { loads += 1; continue; }
        if low.match_at(code, 0).is_some() && at + 1 < codes.len() && high.match_at(&codes[at + 1], 0).is_some() { loads += 1; continue; }
        if high.match_at(code, 0).is_some() && at > 0 && low.match_at(&codes[at - 1], 0).is_some() { continue; }
        if pair.match_at(code, 0).is_some() && at > 0 && hi_sym.match_at(&codes[at - 1], 0).is_some()
            && at + 1 < codes.len() && second.match_at(&codes[at + 1], 0).is_some() { loads += 1; continue; }
        return false;
    }
    loads > 0
}

/// The child with `t` gone where `t = SYMBOL;` (the symbol's one read, at `read`) is all `t` is ever given: its
/// declaration and that assignment dropped, `text` at every use.
fn holder_dropped(source: &[char], part: &View, read: (usize, usize), text: &[char]) -> Option<Text> {
    let region = slice(&part.clean, part.opening, part.end);
    let at = |m: &Vec<Option<usize>>, i: usize| m[i].map(|p| part.opening + p);
    let assign = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*=[ \t]*"));
    let line_start = (0..read.0).rev().find(|&i| part.clean[i] == '\n').map_or(0, |i| i + 1);
    let found = assign.match_at(&part.clean, line_start)?;
    if found[1]? != read.0 || part.clean.get(read.1) != Some(&';') { return None; }
    let holder = slice(&part.clean, found[2]?, found[3]?).to_vec();
    let name = esc(&holder);
    let declared = re_m(&format!(r"^[ \t]*(?:f64|double)[ \t]+{name}[ \t]*;[ \t]*\n"));
    let declaration = declared.search(region, 0)?;
    let (from, to) = (at(&declaration, 0)?, at(&declaration, 1)?);
    let written = re(&format!(r"(?<![\w.>]){name}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--|(?&))\s*{name}\b"));
    if written.find_all(region).len() != 1 { return None; }
    let mut end = read.1 + 1;
    while part.clean.get(end).is_some_and(|c| *c == ' ' || *c == '\t' || *c == '\r') { end += 1; }
    if part.clean.get(end) == Some(&'\n') { end += 1; }
    let mut edits: Vec<Edit> = vec![(from, to, vec![]), (line_start, end, vec![])];
    for m in re(&format!(r"(?<![\w.>]){name}\b")).find_all(region) {
        let (start, stop) = (at(&m, 0)?, at(&m, 1)?);
        if (from..to).contains(&start) || (line_start..end).contains(&start) { continue; }
        if start < end { return None; }
        edits.push((start, stop, text.to_vec()));
    }
    edits.sort_by_key(|e| e.0);
    Some(edit(source, &edits))
}

/// The target loads the automatic name's address only with `ldc1`, through a `lui $at, 0x10` and an offset left as
/// plain numbers (a module linked without its KSEG0 bit): `float_literal_global::raw_float_loads` for a double.
fn raw_double_loads(symbol: &[char], asm: &[char]) -> bool {
    let Some(wanted) = txt(symbol).strip_prefix("D_").and_then(|h| i64::from_str_radix(h, 16).ok()) else { return false };
    let number = |t: &str| {
        let (sign, t) = t.strip_prefix('-').map_or((1, t), |rest| (-1, rest));
        t.strip_prefix("0x").map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok()).map(|v: i64| sign * v)
    };
    let (upper, through) = (re(r"lui\s+\$at\s*,\s*(\S+)$"), re(r"(\w+)\s.*,\s*(-?\w+)\(\$at\)$"));
    let comment = re(r"/\*.*?\*/");
    let (mut high, mut loads) = (None, 0);
    for line in splitlines(asm) {
        let code = strip(&sub(&comment, &cs(" "), line, 0)).to_vec();
        if let Some(m) = upper.match_at(&code, 0) {
            high = number(&txt(group(&code, &m, 1))).map(|v| (v & 0xFFFF) << 16);
        } else if let (Some(base), Some(m)) = (high, through.match_at(&code, 0)) {
            if number(&txt(group(&code, &m, 2))).is_some_and(|low| (base + low) & 0xFFFF_FFFF == wanted) {
                if txt(group(&code, &m, 1)) != "ldc1" { return false; }
                loads += 1;
            }
        }
    }
    loads > 0
}

/// The reads of `symbol` through its address, `*(f64 *)0x100790` or `*((f64 *) 0x100790)`; None when it is written.
fn address_reads(part: &View, symbol: &[char]) -> Option<Vec<(usize, usize)>> {
    let digits = txt(symbol).strip_prefix("D_")?.trim_start_matches('0').to_string();
    let body = &part.clean;
    let cast = r"\(\s*(?:const\s+)?(?:f64|double)\s*\*\s*\)\s*0[xX]0*";
    let pattern = re(&format!(r"\*\s*(?:{cast}(?i:{digits})\b|\(\s*{cast}(?i:{digits})\s*\))"));
    let (written, taken) = (re(r"\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))"), re(r"(?:(?<!&)&|\+\+|--)\s*$"));
    let mut spans = vec![];
    for m in finditer(&pattern, body, part.opening, part.end) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        if written.match_at(slice_from(body, end), 0).is_some() || taken.search(slice(body, 0, start), 0).is_some() { return None; }
        spans.push((start, end));
    }
    spans.extend(super::float_literal_global::placed_reads(part, symbol, "f64|double")?);
    if spans.is_empty() { None } else { Some(spans) }
}

/// The decimal one unit in the last place away, for a word that is a widened float less one unit (its low 29 bits
/// all ones). GCC prints a double as decimal text and SN's assembler reads some of them back one unit off, so
/// the word the ROM holds comes from the float's own decimal: `3DE61246 1FFFFFFF` from `1.6059044372074283e-10`, the
/// decimal of `3DE61246 20000000`, while its own gives the latter (a sine of an N64 game, SN GCC 2.8.1).
/// One unit *more* than a float (a lone low bit) is read back right: the same sine's `BE5AE645 60000001`
/// matches with its own decimal.
fn widened_neighbour(word: i128) -> Option<String> {
    (word & 0x1FFF_FFFF == 0x1FFF_FFFF).then(|| literal(word + 1)).flatten()
}

/// `0.0` for a raw pool pair whose word is zero: it may be a variable, so only beside another raw double that is plainly a
/// constant (a pow() whose pool holds 0.0 three times, never stored to).
fn raw_zero(symbol: &[char], word: i128, asm: &[char], words: &[(Text, i128)]) -> Option<String> {
    let constant = |(s, w): &(Text, i128)| literal(*w).is_some() && raw_double_loads(s, asm);
    (word == 0 && raw_double_loads(symbol, asm) && words.iter().any(constant)).then(|| "0.0".to_string())
}

/// Every raw double read of the function as its literal, for `float_literal_global`'s child with both kinds.
/// `widened`: with `widened_neighbour`'s decimal where a word has one.
pub(crate) fn raw_edits(part: &View, asm: &[char], words: &[(Text, i128)], widened: bool) -> Vec<Edit> {
    let mut out: Vec<Edit> = vec![];
    for (symbol, word) in words {
        let near = if widened { widened_neighbour(*word) } else { None };
        let Some(text) = near.or_else(|| literal(*word)).or_else(|| raw_zero(symbol, *word, asm, words)) else { continue };
        if raw_double_loads(symbol, asm) {
            out.extend(address_reads(part, symbol).unwrap_or_default().into_iter().map(|(s, e)| (s, e, cs(&text))));
        }
    }
    out
}

/// The child with one constant byte store moved below each of the plain stores after it.
fn byte_store_orders(child: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let Some(part) = view(child, name) else { return vec![] };
    let mut out = vec![];
    let statement = re(r"\s*([^;{}\n]+;)");
    let plain = re(r"\A(?![^=]*\b[A-Za-z_]\w*\s*\()[^=]*[\w)\]]\s*=(?!=)(?!.*\b(?!sizeof\b)[A-Za-z_]\w*\s*\()[^=;]*;\Z");
    for m in finditer(&re(&format!(r"(?<=[;{{}}])\s*(({IDENT})\s*=\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*;)")), &part.clean, part.opening, part.end) {
        let (s, e) = span(&m, 1);
        let global = esc(group(&part.clean, &m, 2));
        let byte = re_m(&format!(r"^[ \t]*extern[ \t]+(?:volatile[ \t]+)?(?:u8|s8|char|unsigned char|signed char)[ \t]+{global}[ \t]*;"));
        if byte.search(child, 0).is_none() && byte.search(header, 0).is_none() {
            continue;
        }
        let line: Text = child[s..e].to_vec();
        let mut at = e;
        for _ in 0..LIMIT {
            let Some(next) = statement.match_at(&part.clean, at) else { break };
            let (from, to) = span(&next, 1);
            let text = &part.clean[from..to];
            if from >= part.end || plain.search(text, 0).is_none() || re(&format!(r"\b{global}\b")).search(text, 0).is_some() {
                break;
            }
            let mut below = vec![' '];
            below.extend(line.iter());
            out.push(edit(child, &[(s, e, vec![]), (to, to, below)]));
            at = to;
        }
        if out.len() >= 2 * LIMIT {
            break;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], words: &[(Text, i128)]) -> Vec<(String, Text)> {
    if words.is_empty() || asm.is_empty() { return vec![]; }
    let Some(part) = view(source, name) else { return vec![] };
    let mut outside = blank(slice(source, 0, part.opening));
    outside.push(' ');
    outside.extend(blank(slice_from(source, part.end)));
    let mut edits: Vec<(Vec<Edit>, Text, bool)> = vec![];
    let mut dropped: Vec<(Text, Text)> = vec![];
    let mut sorted: Vec<&(Text, i128)> = words.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    sorted.truncate(SCAN);
    for &(ref symbol, ref word) in &sorted {
        if fullmatch(&[&cs(IDENT)], 0, symbol).is_none() || symbol == name { continue; }
        let Some(text) = literal(*word).or_else(|| raw_zero(symbol, *word, asm, words)) else { continue };
        if raw_double_loads(symbol, asm) {
            if let Some(spans) = address_reads(&part, symbol) {
                let text = cs(&text);
                if spans.len() == 1 && dropped.len() < LIMIT {
                    if let Some(child) = holder_dropped(source, &part, spans[0], &text) { dropped.push((child, text.clone())); }
                }
                edits.push((spans.iter().map(|&(s, e)| (s, e, text.clone())).collect(), text, false));
            }
            continue;
        }
        if !double_loads(symbol, asm) { continue; }
        // a draft's `extern f64 D[];` read only as `D[0]` is the same constant: the literal stands for the whole read
        let array = !declared_double(symbol, &[header, source]) && declared_double_array(symbol, &[header, source]);
        if !array && !declared_double(symbol, &[header, source]) { continue; }
        let Some(spans) = (if array { first_element_reads(&part, symbol) } else { reads(&part, symbol) }) else { continue };
        let uses = re(&format!(r"(?<![\w.]){}\b", esc(symbol))).find_all(&outside).len();
        let declarations = re_m(&format!(r"^[ \t]*(?:(?:extern|static|const)[ \t]+)*{IDENT}[ \t]+{}[ \t]*(?:\[[ \t]*\][ \t]*)?;", esc(symbol))).find_all(&outside).len();
        if uses > declarations { continue; }
        let text = cs(&text);
        let apart = lui_names_second(symbol, asm);
        if spans.len() == 1 && dropped.len() < LIMIT {
            if let Some(child) = holder_dropped(source, &part, spans[0], &text) { dropped.push((child, text.clone())); }
        }
        edits.push((spans.iter().map(|&(s, e)| (s, e, text.clone())).collect::<Vec<Edit>>(), text, apart));
    }
    let pairs = word_pairs(source, &part, &sorted, asm);
    let mut all: Vec<(Text, Vec<&[char]>)> = edits.iter().take(LIMIT).map(|(one, text, _)| (edit(source, one), vec![text.as_slice()])).collect();
    let together: Vec<_> = edits.iter().filter(|(_, _, apart)| !apart).collect();
    let mut whole: Option<Text> = if together.len() == 1 { all.first().map(|x| x.0.clone()) } else { None };
    if together.len() > 1 {
        let flat: Vec<Edit> = together.iter().flat_map(|(one, _, _)| one.iter().cloned()).collect();
        whole = Some(edit(source, &flat));
        all.push((edit(source, &flat), together.iter().map(|(_, text, _)| text.as_slice()).collect()));
    }
    // the same with the decimals an assembler reads back one unit off
    let near: Vec<(Text, Text)> = sorted.iter().filter_map(|(_, w)| Some((cs(&literal(*w)?), cs(&widened_neighbour(*w)?)))).collect();
    if together.iter().any(|(_, text, _)| near.iter().any(|(own, _)| own == text)) {
        let other = |t: &Text| near.iter().find(|(own, _)| own == t).map_or_else(|| t.clone(), |(_, n)| n.clone());
        let flat: Vec<Edit> = together.iter().flat_map(|(one, _, _)| one.iter().map(|(s, e, t)| (*s, *e, other(t)))).collect();
        all.push((edit(source, &flat), vec![]));
    }
    all.extend(dropped.iter().map(|(child, text)| (child.clone(), vec![text.as_slice()])));
    let folds: Vec<Text> = all.iter().filter_map(|(child, literals)| folded(child, literals)).collect();
    let mut out: Vec<(String, Text)> = vec![];
    for t in all.into_iter().map(|(child, _)| child).chain(folds) {
        let item = (FAMILY.to_string(), t);
        if !out.contains(&item) { out.push(item); }
    }
    let freed = freed_stores(&out, name, header, asm);
    for item in freed {
        if !out.contains(&item) { out.push(item); }
    }
    for t in whole.iter().flat_map(|t| byte_store_orders(t, name, header)) {
        out.push((FAMILY.to_string(), t));
    }
    out.extend(pairs.into_iter().map(|t| (FAMILY.to_string(), t)));
    out
}

/// The two words of a double passed as two arguments, `f(.., D, D4, ..)`, written as its literal.
fn word_pairs(source: &[char], part: &View, sorted: &[&(Text, i128)], asm: &[char]) -> Vec<Text> {
    let clean = blank(source);
    let mut together: Vec<Edit> = vec![];
    let mut out = vec![];
    for (symbol, word) in sorted.iter().map(|p| (&p.0, p.1)) {
        let Some(second) = second_word(symbol) else { continue };
        let (Some(text), true) = (literal(word), double_loads(symbol, asm)) else { continue };
        let pair = re(&format!(r"(?<![\w.>&]){}\s*,\s*{second}(?![\w\[.])", esc(symbol)));
        let declaration = re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?(?:s32|u32|int|M2C_UNK|M2C_UNK32)[ \t]+(?:{}|{second})[ \t]*;[ \t]*\n", esc(symbol)));
        let declarations = declaration.find_all(&clean);
        let hits: Vec<(usize, usize)> = pair
            .find_all(slice(&clean, part.opening, part.end))
            .into_iter()
            .map(|m| (part.opening + m[0].unwrap(), part.opening + m[1].unwrap()))
            .collect();
        let uses = |name: &str| re(&format!(r"(?<![\w.]){name}\b")).find_all(&clean).len();
        if declarations.len() != 2 || hits.is_empty() || uses(&esc(symbol)) != hits.len() + 1 || uses(&second) != hits.len() + 1 {
            continue;
        }
        let mut edits: Vec<Edit> = declarations.iter().map(|m| (m[0].unwrap(), m[1].unwrap(), vec![])).collect();
        edits.extend(hits.iter().map(|&(s, e)| (s, e, cs(&text))));
        // A prototype listing words would convert the double: open it.
        let call = re(&format!(r"([A-Za-z_]\w*)\s*\([^;{{}}]*(?<![\w.>&]){}\s*,\s*{second}(?![\w])", esc(symbol)));
        if let Some(found) = call.search(slice(&clean, part.opening, part.end), 0) {
            let callee = slice(&clean, part.opening + found[2].unwrap(), part.opening + found[3].unwrap());
            let listed = re_m(&format!(r"^[^\n;{{}}=#]*?(?<![\w.>]){}[ \t]*\(([^(){{}};]+)\)[ \t]*;", esc(callee)));
            if let Some(m) = listed.search(slice(&clean, 0, part.opening), 0) {
                edits.push((m[2].unwrap(), m[3].unwrap(), vec![]));
            }
        }
        edits.sort_by_key(|e| e.0);
        together.extend(edits.iter().cloned());
        out.push(edit(source, &edits));
        if out.len() == LIMIT {
            break;
        }
    }
    if out.len() > 1 {
        together.sort_by_key(|e| e.0);
        together.dedup();
        out.insert(0, edit(source, &together));
    }
    out
}

/// The library's rules that move a store, applied to each child: what only the literal makes work comes as one child.
/// A literal is unchanging memory, so a store may pass its load. A KMC GCC 2.7.2 float clamp: the literal alone was no
/// better (210), `else_value_store_default` alone worse (280: the store could not pass the extern's `ldc1`), the two
/// together 0 (reorg fills the `bc1f` slot with the store), and no greedy chain took either step.
const STORE_RULES: &[&str] = &["else_value_store_default"];

fn freed_stores(children: &[(String, Text)], name: &[char], header: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let loaded = crate::rule_files::load();
    let rules: Vec<_> = STORE_RULES.iter().filter_map(|id| loaded.get(id)).collect();
    if rules.is_empty() { return vec![]; }
    let (name, header, asm) = (txt(name), txt(header), txt(asm));
    let mut out = vec![];
    for (_, child) in children.iter().take(LIMIT) {
        let source = txt(child);
        for rule in &rules {
            for (_, moved) in rule.apply(&source, &name, &asm, &header).into_iter().take(2) {
                if moved != source { out.push((FAMILY.to_string(), cs(&moved))); }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "double_literal_global.variants" => {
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

    const SOURCE: &str = "extern f64 D_800DDFA8;\nextern f64 D_800DDFB8;\nvoid f(f32 a) {\n    f32 temp; f32 s; f32 r;\n    temp = (f32) ((f64) a * D_800DDFA8); s = temp;\n    r = (f32) (D_800DDFB8 / (f64) s);\n    temp = g(r);\n    h(temp);\n}\n";
    const ASM: &str = "lui $at, %hi(D_800DDFA8)\nlwc1 $ft2f, %lo(D_800DDFA8)($at)\nlwc1 $ft2, %lo(D_800DDFA8 + 0x4)($at)\nlui $at, %hi(D_800DDFBC)\nlwc1 $ft2, %lo(D_800DDFBC)($at)\nnop\nlwc1 $ft2f, %lo(D_800DDFB8)($at)\n";

    #[test]
    fn a_byte_store_moves_down_with_the_literal() {
        let source = SOURCE.replace("extern f64 D_800DDFB8;", "extern u8 D_80020000;").replace("    r = (f32) (D_800DDFB8 / (f64) s);\n", "    D_80020000 = 1;\n    p->a = 0x20;\n    p->b = (f32) p->c; p->d = s;\n");
        let words = vec![(cs("D_800DDFA8"), 0x401921FB53C8D4F1i128)];
        let out: Vec<String> = variants(&cs(&source), &cs("f"), &cs(""), &cs(ASM), &words).iter().map(|(_, c)| txt(c)).collect();
        assert!(out.iter().any(|c| c.contains("* 6.2831853)") && c.contains("p->a = 0x20; D_80020000 = 1;\n    p->b")), "{out:#?}");
        assert!(out.iter().any(|c| c.contains("p->d = s; D_80020000 = 1;\n    temp = g(r);")), "{out:#?}");
        // a word store has no such dependence, and a call ends the run
        let word = source.replace("extern u8", "extern s32");
        assert!(variants(&cs(&word), &cs("f"), &cs(""), &cs(ASM), &words).iter().all(|(_, c)| txt(c).contains("    D_80020000 = 1;\n    p->a")));
    }

    #[test]
    fn takes_the_lwc1_pair_and_folds_the_reused_temporary() {
        let words = vec![(cs("D_800DDFA8"), 0x401921FB53C8D4F1i128), (cs("D_800DDFB8"), 0x401921FB53C8D4F1i128)];
        let out: Vec<String> = variants(&cs(SOURCE), &cs("f"), &cs(""), &cs(ASM), &words).iter().map(|(_, c)| txt(c)).collect();
        // one per symbol, and the first one folded; B8's lui names its second word, so there is no combination
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[0].contains("temp = (f32) ((f64) a * 6.2831853); s = temp;"), "{}", out[0]);
        assert!(out[1].contains("r = (f32) (6.2831853 / (f64) s);"), "{}", out[1]);
        assert!(out[2].contains("s = (f32) ((f64) a * 6.2831853);"), "{}", out[2]);
    }

    #[test]
    fn an_unsized_array_read_at_its_first_element_is_the_literal() {
        let asm = "lui $at, %hi(D_80073360)\nlwc1 $ft2f, %lo(D_80073360)($at)\nlwc1 $ft2, %lo(D_80073360 + 0x4)($at)\n";
        let words = vec![(cs("D_80073360"), 0x401921FB53C8D4F1i128)];
        let src = "extern f64 D_80073360[];\nf64 f(f64 a) {\n    if (D_80073360[0] * a < 1.0) {\n        return D_80073360[0];\n    }\n    return a;\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f"), &cs(""), &cs(asm), &words).iter().map(|(_, c)| txt(c)).collect();
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("if (6.2831853 * a < 1.0) {") && out[0].contains("return 6.2831853;"), "{}", out[0]);
        // another element, a store or the array's address: it is a real array, left alone
        for other in ["D_80073360[1]", "D_80073360[0] = a", "g(D_80073360)", "g(&D_80073360[0])"] {
            let kept = src.replace("return D_80073360[0];", &format!("{other}; return a;"));
            assert!(variants(&cs(&kept), &cs("f"), &cs(""), &cs(asm), &words).is_empty(), "{other}");
        }
    }

    #[test]
    fn drops_the_local_that_only_holds_the_global() {
        let src = "extern f64 D_800DDFA8;\nvoid f(f32 a) {\n    f64 t;\n    f32 r;\n    t = D_800DDFA8;\n    r = (f32) ((f64) a * t);\n    g(r, (f32) t);\n}\n";
        let words = vec![(cs("D_800DDFA8"), 0x401921FB53C8D4F1i128)];
        let out: Vec<String> = variants(&cs(src), &cs("f"), &cs(""), &cs(ASM), &words).iter().map(|(_, c)| txt(c)).collect();
        let want = "extern f64 D_800DDFA8;\nvoid f(f32 a) {\n    f32 r;\n    r = (f32) ((f64) a * 6.2831853);\n    g(r, (f32) 6.2831853);\n}\n";
        assert!(out.iter().any(|c| c == want), "{out:?}");
        let twice = src.replace("    g(r,", "    t = 1.0;\n    g(r,");
        assert!(variants(&cs(&twice), &cs("f"), &cs(""), &cs(ASM), &words).iter().all(|(_, c)| txt(c).contains("f64 t;")));
    }

    #[test]
    fn a_widened_float_less_one_unit_is_also_written_as_the_floats_decimal() {
        assert_eq!(literal(0x3DE6_1246_1FFF_FFFF).as_deref(), Some("1.605904437207428e-10"));
        assert_eq!(widened_neighbour(0x3DE6_1246_1FFF_FFFF).as_deref(), Some("1.6059044372074283e-10"));
        assert_eq!(widened_neighbour(0x3DE6_1246_2000_0000), None);
        assert_eq!(widened_neighbour(0x4019_21FB_53C8_D4F1), None);
        let src = "f64 f(f64 x) {\n    return x * *(f64 *) 0x102AA0 + *(f64 *) 0x102AA8;\n}\n";
        let asm = "lui $at, 0x10\nldc1 $f2, 0x2AA0($at)\nlui $at, 0x10\nldc1 $f4, 0x2AA8($at)\n";
        let words = vec![(cs("D_00102AA0"), 0x3DE6_1246_1FFF_FFFFi128), (cs("D_00102AA8"), 0x3FE0_0000_0000_0000i128)];
        let out: Vec<String> = variants(&cs(src), &cs("f"), &cs(""), &cs(asm), &words).iter().map(|(_, c)| txt(c)).collect();
        assert!(out.iter().any(|c| c.contains("x * 1.605904437207428e-10 + 0.5")), "{out:?}");
        assert!(out.iter().any(|c| c.contains("x * 1.6059044372074283e-10 + 0.5")), "{out:?}");
    }

    #[test]
    fn a_single_word_load_is_no_double() {
        let words = vec![(cs("D_800DDFA8"), 0x401921FB53C8D4F1i128)];
        let one = ASM.replace("lwc1 $ft2, %lo(D_800DDFA8 + 0x4)($at)\n", "");
        assert!(variants(&cs(SOURCE), &cs("f"), &cs(""), &cs(&one), &words).is_empty());
    }

    #[test]
    fn moves_the_store_the_literal_frees_in_the_same_child() {
        let src = "extern f64 D_800D2400;\nvoid f(f32 *p, f32 a, f32 b) {\n    f32 t;\n    t = a / b;\n    if (D_800D2400 < (f64) t) {\n        *p = 2.0f;\n    } else {\n        *p = t;\n    }\n}\n";
        let asm = "div.s $ft0, $fa0, $fa1\nlui $at, %hi(D_800D2400)\nldc1 $ft2, %lo(D_800D2400)($at)\ncvt.d.s $ft4, $ft0\nc.lt.d $ft2, $ft4\nnop\nbc1f .L1\nswc1 $ft0, 0($a0)\nlui $at, 0x4000\nmtc1 $at, $ft0\nnop\nswc1 $ft0, 0($a0)\n.L1:\njr $ra\nnop\n";
        let words = vec![(cs("D_800D2400"), 0x4000000000000000i128)];
        let out: Vec<String> = variants(&cs(src), &cs("f"), &cs(""), &cs(asm), &words).iter().map(|(_, c)| txt(c)).collect();
        assert!(out.iter().any(|c| c.contains("if (2.0 < (f64) t) {\n        *p = 2.0f;\n    } else")), "{out:?}");
        let both = "    *p = t;\n    if (2.0 < (f64) t) {\n        *p = 2.0f;\n    }\n}";
        assert!(out.iter().any(|c| c.contains(both)), "{out:?}");
    }

}

#[cfg(test)]
mod word_pair_tests {
    use super::*;

    #[test]
    fn a_double_passed_as_two_words_is_its_literal() {
        let source = cs("void g(s32, s32, s32, s32, s32);\nextern s32 D_8033FD48;\nextern s32 D_8033FD4C;\n\nvoid f(void) {\n    g(6, 3, D_8033FD48, D_8033FD4C, 0);\n}\n");
        let asm = cs("lui $at, %hi(D_8033FD48)\nlw $a2, %lo(D_8033FD48)($at)\nlw $a3, %lo(D_8033FD4C)($at)\njal g\n");
        let words = vec![(cs("D_8033FD48"), 0.995f64.to_bits() as i128)];
        let out = variants(&source, &cs("f"), &[], &asm, &words);
        let text: String = out.last().unwrap().1.iter().collect();
        assert!(text.contains("g(6, 3, 0.995, 0);"), "{text}");
        assert!(text.contains("void g();"), "{text}");
        assert!(!text.contains("extern s32"), "{text}");
    }

    #[test]
    fn a_double_read_through_its_address_becomes_the_literal() {
        let asm = "    lui        $at, 0x10\n    ldc1       $fv0, 0x790($at)\n    lui        $at, 0x21\n    ldc1       $fv1, -0x4D70($at)\n";
        let words = vec![(cs("D_00100790"), 0x3FE0000000000000_i128), (cs("D_0020B290"), 0x4008000000000000_i128)];
        let run = |body: &str, asm: &str| -> Vec<String> {
            variants(&cs(&format!("void f(f64 *p) {{\n{body}}}\n")), &cs("f"), &[], &cs(asm), &words).iter().map(|(_, t)| txt(t)).collect()
        };
        let texts = run("    p[0] = *((f64 *) 0x100790) * p[1];\n    p[2] = p[3] && *(f64 *)0x0020b290;\n", asm);
        assert!(texts.iter().any(|t| t.contains("p[0] = 0.5 * p[1];") && t.contains("p[2] = p[3] && 3.0;")), "{texts:?}");
        assert!(run("    *((f64 *) 0x100790) = p[1];\n", asm).is_empty(), "a store makes it a variable");
        assert!(run("    p[0] = *(f64 *)0x100790;\n", &asm.replace("ldc1", "sdc1")).is_empty());
    }
}
