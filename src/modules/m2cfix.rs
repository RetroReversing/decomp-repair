//! m2cfix.py: m2c's usual mistakes undone before a draft goes to the judge, and m2c's macros expanded for the permuter.
//!
//! Texts are `&[char]`; indexes are code points. `Err(Ni)` means "Python raises or reads this in its own way (an
//! `int(...)` too large or with a leading zero in base 0, an absurd `argN`): keep the Python".
//!
//! Three Python functions call siblings; they take those as closure parameters, and the ABI's `dispatch` passes each sibling's
//! own port (`byte_field_macros::expand`, the first variant of `hardware_operation_repairs::variants(body, name, "mips", asm)`,
//! `m2c_integer_derefs::typed_dereferences`):
//! - `expand_macros` calls `byte_field_macros.expand(source, header)` first: parameter `expand_byte_fields`.
//! - `refine_draft` uses `[0][1]` of a non-empty `hardware_operation_repairs` answer: parameter `hardware` returns `Some(that text)`
//!   for a non-empty answer, `None` for an empty one; and `m2c_integer_derefs.typed_dereferences(body, name)` last: parameter
//!   `typed_dereferences` (`None`: the sibling reads its input its own way, so the whole call is handed back).
use super::csource::{blank, decimal_value, find, grp, sl, starts_at, strip, sub, sub_with};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE, DOTALL};
use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

/// The input is outside what this port reproduces (Python raises, or reads it its own way): keep the Python.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ni;
pub type R<T> = Result<T, Ni>;

macro_rules! lazy {
    ($p:expr, $f:expr) => {{
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| rx(&[&cs($p)], $f))
    }};
}

const NUMBER: &str = r"(?:0x[0-9A-Fa-f]+|\d+)";
const NOT_A_WRITE: [&str; 11] = ["sw", "sb", "sh", "sd", "swc1", "beq", "bne", "beqz", "bnez", "jr", "j"];

/// `_CTYPES.get(name, "int")`.
fn ctype_of(m2c: &[char]) -> &'static str {
    for (k, v) in [("s8", "signed char"), ("u8", "unsigned char"), ("s16", "short"), ("u16", "unsigned short"), ("s32", "int"),
                   ("u32", "unsigned int"), ("f32", "float"), ("f64", "double")] {
        if m2c == cs(k).as_slice() { return v; }
    }
    "int"
}

fn catv(parts: &[&[char]]) -> Vec<char> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `str.replace(old, new)` (all occurrences, left to right, non-empty `old`).
pub fn replace_all(t: &[char], old: &[char], new: &[char]) -> Vec<char> {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `int(tok, base)` for the number spellings the module matches (`0x..` hex or decimal digits, Unicode digits too).
/// `base0`: `int(tok, 0)`, where a decimal with a leading zero (`007`) raises in Python.
fn parse_num(tok: &[char], base0: bool) -> R<i128> {
    if tok.len() > 2 && tok[0] == '0' && tok[1] == 'x' {
        let mut v: i128 = 0;
        for &c in &tok[2..] {
            v = v.checked_mul(16).and_then(|x| x.checked_add(c.to_digit(16)? as i128)).ok_or(Ni)?;
        }
        return Ok(v);
    }
    let mut v: i128 = 0;
    for &c in tok {
        if !crate::unicode::isdecimal(c) { return Err(Ni); }
        v = v.checked_mul(10).and_then(|x| x.checked_add(decimal_value(c) as i128)).ok_or(Ni)?;
    }
    if base0 && tok.len() > 1 && decimal_value(tok[0]) == 0 && v != 0 { return Err(Ni); }
    Ok(v)
}

/// `_definition(body, name)`: captures of `name`'s definition line (group 1 up to its name, group 2 its parameters).
pub fn definition(body: &[char], name: &[char]) -> Option<Vec<Option<usize>>> {
    let re = rx(&[&cs(r"^([^\n;{]*\b"), &escape(name), &cs(r")\(([^)]*)\)\s*\{")], MULTILINE);
    re.search(body, 0)
}

/// `_split_top_level(text)`: `text` cut at the commas that aren't inside brackets.
pub fn split_top_level(text: &[char]) -> Vec<Vec<char>> {
    let (mut parts, mut depth, mut cur) = (vec![], 0i64, vec![]);
    for &ch in text {
        if ch == ',' && depth == 0 {
            parts.push(std::mem::take(&mut cur));
            continue;
        }
        depth += "([{".contains(ch) as i64 - ")]}".contains(ch) as i64;
        cur.push(ch);
    }
    parts.push(cur);
    parts
}

/// `_closing(text, start)`: the index just past the bracket that closes the one before `start`.
pub fn closing(text: &[char], start: usize) -> usize {
    let (mut depth, mut i) = (1i64, start);
    while i < text.len() && depth != 0 {
        depth += (text[i] == '(') as i64 - (text[i] == ')') as i64;
        i += 1;
    }
    i
}

fn given_args(inner: &[char]) -> usize {
    if strip(inner).is_empty() { 0 } else { split_top_level(inner).len() }
}

fn nonempty_lines(asm: &[char]) -> Vec<Vec<char>> {
    super::csource::splitlines(asm).into_iter().map(|ln| strip(&sub(lazy!(r"/\*.*?\*/\s*", 0), ln, &[])).to_vec()).collect()
}

fn skip_line(l: &[char]) -> bool {
    l.is_empty() || ["glabel", "endlabel", ".", "#"].iter().any(|p| starts_at(l, 0, p))
}

fn first_word(l: &[char]) -> Vec<char> {
    l.iter().copied().take_while(|c| !crate::scan::py_isspace(*c)).collect()
}

/// `expand_macros(source, header='')`: m2c's macros written out as plain C. `expand_byte_fields` is
/// `byte_field_macros.expand` (see the module doc).
pub fn expand_macros(source: &[char], header: &[char], expand_byte_fields: &dyn Fn(&[char], &[char]) -> Vec<char>) -> R<Vec<char>> {
    let mut source = expand_byte_fields(source, header);
    source = field_macros(&source, header)?;
    let key = cs("M2C_FIELD(");
    loop {
        let r = super::csource::rfind_str(&source, &key, source.len());
        if r < 0 { break; }
        let i = r as usize;
        let start = i + key.len();
        let end = closing(&source, start);
        let args: Vec<Vec<char>> = split_top_level(sl(&source, start, end.saturating_sub(1))).iter().map(|a| strip(a).to_vec()).collect();
        if args.len() != 3 { break; }
        let (base, ctype, offset) = (&args[0], &args[1], &args[2]);
        let new = catv(&[&source[..i], &cs("(*("), ctype, &cs(")((char *)("), base, &cs(") + "), offset, &cs("))"), &source[end.min(source.len())..]]);
        source = new;
    }
    source = sub(lazy!(r"#ifndef M2C_DEFINES.*?#endif\n?", DOTALL), &source, &[]);
    for (macro_, plain) in [("M2C_UNK8", "s8"), ("M2C_UNK16", "s16"), ("M2C_UNK32", "s32"), ("M2C_UNK", "s32")] {
        source = replace_all(&source, &cs(macro_), &cs(plain));
    }
    Ok(sub(lazy!(r"M2C_ERROR\([^)]*\)", 0), &source, &cs("0")))
}

/// `_field_macros(source, header)`: expand only a declared byte-field `F` macro, never an unrelated function named `F`.
pub fn field_macros(source: &[char], header: &[char]) -> R<Vec<char>> {
    if lazy!(r"^\s*#\s*undef\s+F\b", MULTILINE).search(&catv(&[header, &cs("\n"), source]), 0).is_some() {
        return Ok(source.to_vec());
    }
    let pat = lazy!(r"^\s*#\s*define\s+F\(\s*(\w+)\s*,\s*(\w+)\s*,\s*(\w+)\s*\)\s+([^\n]+)", MULTILINE);
    let mut text: &[char] = source;
    let mut defs = pat.find_all(source);
    if defs.is_empty() {
        text = header;
        defs = pat.find_all(header);
    }
    if defs.len() != 1 { return Ok(source.to_vec()); }
    let d = &defs[0];
    let names: Vec<&[char]> = (1..=3).map(|k| grp(text, d, k).unwrap()).collect();
    let mut params: Vec<(&[char], char)> = vec![];
    for (n, role) in names.iter().zip(['P', 'T', 'O']) {
        if let Some(e) = params.iter_mut().find(|(k, _)| k == n) { e.1 = role; } else { params.push((n, role)); }
    }
    if params.len() != 3 { return Ok(source.to_vec()); }
    let body = sub_with(lazy!(r"\b\w+\b", 0), grp(text, d, 4).unwrap(), |t, m| {
        let w = &t[m[0].unwrap()..m[1].unwrap()];
        match params.iter().find(|(k, _)| *k == w) { Some((_, r)) => vec![*r], None => w.to_vec() }
    });
    let body = sub(lazy!(r"\s+", 0), &body, &[]);
    let Some(byte_type) = ["u8", "char", "unsigned char"].into_iter().find(|byte| {
        let nospace: String = byte.replace(' ', "");
        body == cs(&format!("(*(T*)(({nospace}*)(P)+(O)))"))
    }) else { return Ok(source.to_vec()) };
    let mut source = source.to_vec();
    let arg_ok = lazy!(r"(?:const\s+)?(?:[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*)(?:\s*\*)*\Z", 0);
    for _ in 0..256 {
        let mut clean = blank(&source);
        clean = sub_with(lazy!(r"^[ \t]*#[^\n]*", MULTILINE), &clean, |_, m| vec![' '; m[1].unwrap() - m[0].unwrap()]);
        let hits = lazy!(r"\bF\s*\(", 0).find_all(&clean);
        let Some(hit) = hits.last() else { break };
        let (hs, start) = (hit[0].unwrap(), hit[1].unwrap());
        let end = closing(&clean, start);
        if end > clean.len() || clean.get(end - 1) != Some(&')') { break; }
        let args: Vec<Vec<char>> = split_top_level(sl(&source, start, end - 1)).iter().map(|a| strip(a).to_vec()).collect();
        if args.len() != 3 || arg_ok.match_at(&args[1], 0).is_none() { break; }
        let new = catv(&[&source[..hs], &cs("(*("), &args[1], &cs(" *)(("), &cs(byte_type), &cs(" *)("), &args[0], &cs(") + ("), &args[2], &cs(")))"), &source[end..]]);
        source = new;
    }
    Ok(source)
}

/// `argument_registers_written(asm)`: the argument registers (0-3) the code sets before its first call, delay slot
/// included; `None` when the function makes no call.
pub fn argument_registers_written(asm: &[char]) -> Option<BTreeSet<u8>> {
    let lines: Vec<Vec<char>> = nonempty_lines(asm).into_iter().filter(|l| !skip_line(l)).collect();
    let re = lazy!(r"(\w+)\s+\$a([0-3])\b", 0);
    let mut written = BTreeSet::new();
    let writes = |line: &[char], written: &mut BTreeSet<u8>| {
        if let Some(m) = re.match_at(line, 0) {
            let op = grp(line, &m, 1).unwrap();
            if !NOT_A_WRITE.iter().any(|k| cs(k) == op) {
                written.insert(grp(line, &m, 2).unwrap()[0] as u8 - b'0');
            }
        }
    };
    for (i, line) in lines.iter().enumerate() {
        let op = first_word(line);
        if op == cs("jal") || op == cs("jalr") {
            if i + 1 < lines.len() { writes(&lines[i + 1], &mut written); }
            return Some(written);
        }
        writes(line, &mut written);
    }
    None
}

/// `_declare_arguments(body, name, written)`: the parameters filled up to the highest argument read or passed on, as
/// `s32 argN`; `Ok(None)` when the header can't be read.
pub fn declare_arguments(body: &[char], name: &[char], written: Option<&BTreeSet<u8>>) -> R<Option<Vec<char>>> {
    let Some(m) = definition(body, name) else { return Ok(None) };
    let (g2s, g2e) = (m[4].unwrap(), m[5].unwrap());
    let m_end = m[1].unwrap();
    let mut have: Vec<(usize, Vec<char>)> = vec![];
    for p in body[g2s..g2e].split(|&c| c == ',') {
        let p = strip(p);
        if p.is_empty() || p == cs("void").as_slice() { continue; }
        let Some(k) = lazy!(r"arg(\d+)$", 0).search(p, 0) else { return Ok(None) };
        let n = parse_num(grp(p, &k, 1).unwrap(), false)?;
        if n > 10_000 { return Err(Ni); }
        let n = n as usize;
        if let Some(e) = have.iter_mut().find(|(i, _)| *i == n) { e.1 = p.to_vec(); } else { have.push((n, p.to_vec())); }
    }
    let mut count = have.iter().map(|(i, _)| i + 1).max().unwrap_or(0);
    if let Some(w) = written {
        if let Some(&lo) = w.iter().next() { count = count.max(lo as usize); }
    }
    let call_re = rx(&[&cs(r"\b"), &escape(name), &cs(r"\(")], 0);
    let rest = &body[m_end..];
    for call in call_re.find_all(rest) {
        let a = m_end + call[1].unwrap();
        let inner = sl(body, a, closing(body, a).saturating_sub(1));
        count = count.max(4.min(given_args(inner)));
    }
    let params: Vec<Vec<char>> = (0..count).map(|i| have.iter().find(|(k, _)| *k == i).map(|(_, p)| p.clone()).unwrap_or_else(|| cs(&format!("s32 arg{i}")))).collect();
    let joined: Vec<char> = if params.is_empty() { cs("void") } else {
        let mut o = vec![];
        for (k, p) in params.iter().enumerate() { if k > 0 { o.extend(cs(", ")); } o.extend_from_slice(p); }
        o
    };
    let body2 = catv(&[&body[..g2s], &joined, &body[g2e..]]);
    complete_own_calls(&body2, name, count).map(Some)
}

/// `_complete_own_calls(body, name, count)`: calls the function makes to itself with fewer arguments than it takes pass
/// the rest on untouched (`argN`).
pub fn complete_own_calls(body: &[char], name: &[char], count: usize) -> R<Vec<char>> {
    let Some(m) = definition(body, name) else { return Err(Ni) };
    let m_end = m[1].unwrap();
    let (mut out, mut position) = (body[..m_end].to_vec(), m_end);
    let call_re = rx(&[&cs(r"\b"), &escape(name), &cs(r"\(")], 0);
    for call in call_re.find_all(&body[m_end..]) {
        let start = m_end + call[1].unwrap();
        let end = closing(body, start);
        let mut inner = sl(body, start, end.saturating_sub(1)).to_vec();
        let given = given_args(&inner);
        if given < count {
            let extra: Vec<String> = (given..count).map(|i| format!("arg{i}")).collect();
            let sep = if strip(&inner).is_empty() { "" } else { ", " };
            inner.extend(cs(&format!("{sep}{}", extra.join(", "))));
        }
        out.extend_from_slice(sl(body, position, start));
        out.extend(inner);
        position = end.saturating_sub(1);
    }
    out.extend_from_slice(sl(body, position, body.len()));
    Ok(out)
}

/// `_byte_field_loads(source, name, asm)`: a target `lbu` reloads the first byte of a stored word: `(u8) M2C_FIELD(argN,
/// s32 *, off)` becomes `M2C_FIELD(argN, u8 *, off)` where the assembly proves it.
pub fn byte_field_loads(source: &[char], name: &[char], asm: &[char]) -> R<Vec<char>> {
    let Some((start, end)) = find(source, name) else { return Ok(source.to_vec()) };
    if lazy!(r"^\s*#\s*define\s+M2C_FIELD\b", MULTILINE).search(source, 0).is_some() { return Ok(source.to_vec()); }
    let mut loads: BTreeSet<(i128, i128)> = BTreeSet::new();
    let mut available: BTreeSet<i128> = (0..4).collect();
    let load_re = rx(&[&cs(r"lbu\s+\$\w+,\s*("), &cs(NUMBER), &cs(r")\(\$a([0-3])\)\Z")], 0);
    for line in nonempty_lines(asm) {
        if skip_line(&line) { continue; }
        let op = first_word(&line);
        if op.first() == Some(&'b') || ["j", "jr", "jal", "jalr"].iter().any(|k| cs(k) == op) { break; }
        if let Some(m) = load_re.match_at(&line, 0) {
            let reg = (grp(&line, &m, 2).unwrap()[0] as u8 - b'0') as i128;
            if available.contains(&reg) { loads.insert((reg, parse_num(grp(&line, &m, 1).unwrap(), false)?)); }
        }
        if let Some(w) = lazy!(r"(\w+)\s+\$a([0-3])\b", 0).match_at(&line, 0) {
            if !NOT_A_WRITE.iter().any(|k| cs(k) == grp(&line, &w, 1).unwrap()) {
                available.remove(&((grp(&line, &w, 2).unwrap()[0] as u8 - b'0') as i128));
            }
        }
    }
    let clean = blank(source);
    let pattern = rx(&[&cs(r"\(u8\)\s*M2C_FIELD\(arg([0-3]),\s*(?:s32|u32)\s*\*,\s*("), &cs(NUMBER), &cs(r")\)")], 0);
    let window = &clean[start..end];
    let hits: Vec<(usize, usize, Vec<char>, Vec<char>)> = pattern.find_all(window).iter().map(|m| {
        (start + m[0].unwrap(), start + m[1].unwrap(), grp(window, m, 1).unwrap().to_vec(), grp(window, m, 2).unwrap().to_vec())
    }).collect();
    let sig = definition(&clean, name);
    let mut source = source.to_vec();
    for hit in hits.iter().rev() {
        let (hs, he, reg, off) = hit;
        let arg: Vec<char> = catv(&[&cs("arg"), reg]);
        let prefix = &clean[start..*hs];
        let key = ((reg[0] as u8 - b'0') as i128, parse_num(off, false)?);
        if !loads.contains(&key) { continue; }
        let Some(sg) = &sig else { continue };
        let params = &clean[sg[4].unwrap()..sg[5].unwrap()];
        if rx(&[&cs(r"\*\s*"), &arg, &cs(r"\b")], 0).search(params, 0).is_none() { continue; }
        let mut same = 0;
        for o in &hits {
            if o.2 == *reg && parse_num(&o.3, false)? == key.1 { same += 1; }
        }
        if same != 1 { continue; }
        let a = escape(&arg);
        let writes = rx(&[&cs(r"\b"), &a, &cs(r"\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^\-])?=(?!=))|(?:\+\+|--)\s*\b"), &a, &cs(r"\b|&\s*\(*\s*"), &a, &cs(r"\b")], 0);
        if writes.search(prefix, 0).is_some() { continue; }
        let allowed = ["", "M2C_FIELD", "if", "switch", "while", "for"];
        let allowed: Vec<Vec<char>> = allowed.iter().map(|s| cs(s)).chain(std::iter::once(name.to_vec())).collect();
        let mut bad = false;
        for call in lazy!(r"\b(\w+)\s*\(", 0).find_all(prefix) {
            let w = grp(prefix, &call, 1).unwrap();
            if !allowed.iter().skip(1).any(|k| k == w) { bad = true; break; }
        }
        if bad { continue; }
        source = catv(&[&source[..*hs], &cs("M2C_FIELD("), &arg, &cs(", u8 *, "), off, &cs(")"), &source[*he..]]);
    }
    Ok(source)
}

/// `_pass_arguments_through(body, name, written)`: the function's own `arg0..` put in front of its first call, when that
/// call has fewer arguments than the registers set for it need. `written` must be non-empty.
pub fn pass_arguments_through(body: &[char], name: &[char], written: &BTreeSet<u8>) -> R<Vec<char>> {
    let Some(&first) = written.iter().next() else { return Err(Ni) };
    let Some(m) = definition(body, name) else { return Ok(body.to_vec()) };
    if first == 0 { return Ok(body.to_vec()); }
    let m_start = m[0].unwrap();
    let brace = body[m_start..].iter().position(|&c| c == '{').ok_or(Ni)? + m_start;
    let (head, tail) = (&body[..brace], &body[brace..]);
    let call_re = rx(&[&cs(r"\b(?!"), &escape(name), &cs(r"\b)func_\w+\(")], 0);
    let Some(call) = call_re.search(tail, 0) else { return Ok(body.to_vec()) };
    let cend = call[1].unwrap();
    let end = closing(tail, cend);
    let inner = sl(tail, cend, end.saturating_sub(1));
    let given = given_args(inner);
    if given >= *written.iter().max().unwrap() as usize + 1 { return Ok(body.to_vec()); }
    let through: Vec<String> = (0..first).map(|i| format!("arg{i}")).collect();
    let sep = if strip(inner).is_empty() { "" } else { ", " };
    Ok(catv(&[head, &tail[..cend], &cs(&through.join(", ")), &cs(sep), &tail[cend..]]))
}

/// `overlay_call_aliases(source, asm)`: explicit target call labels, never an overlay resolved from its shared VRAM.
pub fn overlay_call_aliases(source: &[char], asm: &[char]) -> Vec<char> {
    let label = r"\bfunc_[0-9A-Fa-f]+_(?:ovl_\d+|overlay_\d+)\b";
    let tre = lazy!(r"\bjal\s+(func_[0-9A-Fa-f]+_(?:ovl_\d+|overlay_\d+))\b", 0);
    let targets: BTreeSet<Vec<char>> = tre.find_all(asm).iter().map(|m| grp(asm, m, 1).unwrap().to_vec()).collect();
    let lre = lazy!(r"\bfunc_[0-9A-Fa-f]+_(?:ovl_\d+|overlay_\d+)\b", 0);
    let _ = label;
    let olds: BTreeSet<Vec<char>> = lre.find_all(source).iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let key = |t: &[char]| -> Vec<char> { t.split(|&c| c == '_').nth(1).unwrap_or(&[]).iter().map(|c| c.to_ascii_lowercase()).collect() };
    let mut aliases: HashMap<Vec<char>, Vec<char>> = HashMap::new();
    for old in &olds {
        let ms: Vec<&Vec<char>> = targets.iter().filter(|t| key(t) == key(old)).collect();
        if ms.len() == 1 { aliases.insert(old.clone(), ms[0].clone()); }
    }
    let clean = blank(source);
    let mut source = source.to_vec();
    for hit in lre.find_all(&clean).iter().rev() {
        let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
        if let Some(rep) = aliases.get(&clean[a..b]) {
            source = catv(&[&source[..a], rep, &source[b..]]);
        }
    }
    source
}

/// `_float_scalar_parameter(parameters)`: whether a prototype's parameter list passes a `float`/`f32`/double by value.
pub fn float_scalar_parameter(parameters: &[char]) -> bool {
    let re = lazy!(r"(?:const\s+)?(?:f32|f64|float|double)(?:\s+\w+)?\Z", 0);
    parameters.split(|&c| c == ',').any(|part| re.match_at(strip(part), 0).is_some())
}

/// A bare address passed as a complete argument keeps its address when
/// spelled as decay of a byte-array label. Do not treat a parenthesized
/// addend, subscripting, or a type/size operator as a call argument.
fn bare_address_argument(clean: &[char], start: usize, end: usize) -> Option<usize> {
    let amp = clean[..start].iter().rposition(|c| !c.is_whitespace())?;
    if clean[amp] != '&'
        || !matches!(clean[end..].iter().find(|c| !c.is_whitespace()), Some(',' | ')'))
        || !matches!(clean[..amp].iter().rev().find(|c| !c.is_whitespace()), Some('(' | ','))
    {
        return None;
    }
    let mut depth = 0usize;
    for i in (0..amp).rev() {
        match clean[i] {
            ')' | ']' => depth += 1,
            '(' if depth == 0 => {
                let lead = super::pattern_repairs::rstrip(&clean[..i]);
                let function = lazy!(r"[A-Za-z_]\w*\Z", 0).search(lead, 0)?;
                let name: String = lead[function[0].unwrap()..].iter().collect();
                if matches!(name.as_str(), "if" | "while" | "for" | "switch" | "return" | "sizeof" | "_Alignof"
                    | "__alignof__" | "typeof" | "__typeof__" | "_Generic" | "M2C_FIELD")
                {
                    return None;
                }
                return Some(amp);
            }
            '(' | '[' if depth != 0 => depth -= 1,
            '{' | '}' | ';' if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

/// Only the old bare-argument spelling is eligible. Every use must agree
/// before changing a scalar's declaration for the whole translation unit.
fn byte_label_arguments(source: &[char]) -> Vec<char> {
    let clean = blank(source);
    let decl = lazy!(r"^extern[ \t]+(M2C_UNK|char)[ \t]+(D_\w+)(\[\])?[ \t]*;", MULTILINE);
    let mut edits = Vec::new();
    for hit in decl.find_all(&clean) {
        let label = grp(&clean, &hit, 2).unwrap();
        let already_array = grp(&clean, &hit, 1).unwrap() == cs("char").as_slice() && hit[6].is_some();
        let scalar = grp(&clean, &hit, 1).unwrap() == cs("M2C_UNK").as_slice() && hit[6].is_none();
        if !already_array && !scalar {
            continue;
        }
        let references = rx(&[&cs(r"\b"), &escape(label), &cs(r"\b")], 0);
        let start = hit[0].unwrap();
        let end = hit[1].unwrap();
        let uses: Vec<_> = references.find_all(&clean).into_iter()
            .filter(|m| m[0].unwrap() < start || m[0].unwrap() >= end)
            .map(|m| bare_address_argument(&clean, m[0].unwrap(), m[1].unwrap()))
            .collect();
        if scalar {
            if uses.is_empty() || uses.iter().any(Option::is_none) {
                continue;
            }
            edits.push((start, end, catv(&[&cs("extern char "), label, &cs("[];")])));
        }
        edits.extend(uses.into_iter().flatten().map(|at| (at, at + 1, vec![])));
    }
    super::integer_repair_support::edit(source, &edits)
}

/// `refine_draft(draft, name, asm)`: `draft` (m2c's C for `name`) with the usual mistakes undone, for MIPS GCC games;
/// `Ok(None)` when the function's header can't be read. `hardware` and `typed_dereferences`: see the module doc.
pub fn refine_draft(draft: &[char], name: &[char], asm: &[char],
                    hardware: &dyn Fn(&[char], &[char], &[char]) -> Option<Vec<char>>,
                    typed_dereferences: &dyn Fn(&[char], &[char]) -> Option<Vec<char>>) -> R<Option<Vec<char>>> {
    let mut body = byte_field_loads(&overlay_call_aliases(draft, asm), name, asm)?;
    if let Some(h) = hardware(&body, name, asm) { body = h; }
    let mut globals_: Vec<(Vec<char>, &'static str)> = vec![];
    let indexed: BTreeSet<Vec<char>> = lazy!(r"&(D_[0-9A-F]{8}) \+ ", 0).find_all(&body).iter().map(|m| grp(&body, m, 1).unwrap().to_vec()).collect();
    let own = rx(&[&cs(r"M2C_FIELD\(&(D_[0-9A-F]{8}), (\w+) \*, ("), &cs(NUMBER), &cs(r")\)")], 0);
    let mut err = false;
    body = sub_with(&own, &body, |t, m| {
        let g1 = grp(t, m, 1).unwrap();
        if indexed.contains(g1) { return t[m[0].unwrap()..m[1].unwrap()].to_vec(); }
        let base = g1[2..].iter().fold(0i128, |a, c| a * 16 + c.to_digit(16).unwrap() as i128);
        let off = match parse_num(grp(t, m, 3).unwrap(), true) { Ok(v) => v, Err(_) => { err = true; 0 } };
        let label = cs(&format!("D_{:08X}", base + off));
        let ty = ctype_of(grp(t, m, 2).unwrap());
        if let Some(e) = globals_.iter_mut().find(|(l, _)| *l == label) { e.1 = ty; } else { globals_.push((label.clone(), ty)); }
        label
    });
    if err { return Err(Ni); }
    for (label, _) in &globals_ {
        body = sub(&rx(&[&cs(r"^extern [\w ]+? \**"), &escape(label), &cs(r"(?:\[\d*\])?;[ \t]*\n")], MULTILINE), &body, &[]);
    }
    let mut decls: Vec<char> = vec![];
    for (label, ty) in &globals_ { decls.extend(cs(&format!("extern {ty} "))); decls.extend_from_slice(label); decls.extend(cs(";\n")); }
    decls.extend_from_slice(&body);
    body = decls;
    body = byte_label_arguments(&body);
    let byte_arrays: BTreeSet<Vec<char>> = lazy!(r"^extern[ \t]+char[ \t]+(D_\w+)\[\][ \t]*;", MULTILINE)
        .find_all(&body).iter().map(|m| grp(&body, m, 1).unwrap().to_vec()).collect();
    let field = rx(&[&cs(r"M2C_FIELD\(&(D_\w+), ([^,]+?) ?\*, ("), &cs(NUMBER), &cs(r")\)")], 0);
    body = sub_with(&field, &body, |text, matched| {
        let label = grp(text, matched, 1).unwrap();
        if !byte_arrays.contains(label) {
            return text[matched[0].unwrap()..matched[1].unwrap()].to_vec();
        }
        catv(&[&cs("*("), grp(text, matched, 2).unwrap(), &cs(" *)("), label, &cs(" + "),
            grp(text, matched, 3).unwrap(), &cs(")")])
    });
    let unproto = |t: &[char], m: &[Option<usize>]| -> Vec<char> {
        if float_scalar_parameter(grp(t, m, 2).unwrap()) { t[m[0].unwrap()..m[1].unwrap()].to_vec() } else { catv(&[grp(t, m, 1).unwrap(), &cs("();")]) }
    };
    let esc = escape(name);
    let p1 = rx(&[&cs(r"^((?:\w+ ?\*?) ?(?!"), &esc, &cs(r"\b)func_\w+)\(([^)]*)\);.*$")], MULTILINE);
    body = sub_with(&p1, &body, unproto);
    let p2 = rx(&[&cs(r"^((?:\w+ ?\*?) ?(?!"), &esc, &cs(r"\b)\w+)\((?!void\))([^)]*)\);[ \t]*/\* extern \*/[ \t]*$")], MULTILINE);
    body = sub_with(&p2, &body, unproto);
    let p3 = rx(&[&cs(r"(M2C_FIELD\([^;]*?, )s8( \*, "), &cs(NUMBER), &cs(r"\) = (?:0x[89A-Fa-f][0-9A-Fa-f]|1[3-9]\d|2\d\d)U?;)")], 0);
    body = sub_with(&p3, &body, |t, m| catv(&[grp(t, m, 1).unwrap(), &cs("u8"), grp(t, m, 2).unwrap()]));
    let p4 = lazy!(r"(M2C_FIELD\([^;]*?\)) = (?:\(\w+\) )?\(\1 ([&|^+-]) ([^;]+?)\);", 0);
    body = sub_with(p4, &body, |t, m| catv(&[grp(t, m, 1).unwrap(), &cs(" "), grp(t, m, 2).unwrap(), &cs("= "), grp(t, m, 3).unwrap(), &cs(";")]));
    let decl_re = lazy!(r"^\s*((?:s|u)(?:8|16|32|64)|f32|f64) \*(var_\w+);", MULTILINE);
    let original = body.clone();
    for decl in decl_re.find_all(&original) {
        let whole = original[decl[0].unwrap()..decl[1].unwrap()].to_vec();
        let (ctype, var) = (grp(&original, &decl, 1).unwrap().to_vec(), grp(&original, &decl, 2).unwrap().to_vec());
        let steps_re = rx(&[&cs(r"\b"), &escape(&var), &cs(r" [+-]= ("), &cs(NUMBER), &cs(r");")], 0);
        let steps: Vec<Vec<char>> = steps_re.find_all(&body).iter().map(|m| grp(&body, m, 1).unwrap().to_vec()).collect();
        let digits: Vec<char> = ctype.iter().copied().filter(|c| c.is_ascii_digit()).collect();
        let size: i128 = match digits.iter().collect::<String>().as_str() { "8" => 1, "16" => 2, "32" => 4, "64" => 8, _ => 4 };
        let mut all = true;
        for s in &steps { if parse_num(s, true)? % size != 0 { all = false; break; } }
        if !steps.is_empty() && all {
            body = replace_first(&body, &whole, &cs("\0DECL\0"));
            let re = rx(&[&cs(r"\*"), &escape(&var), &cs(r"\b(?!\s*[+-]=)")], 0);
            let rep = catv(&[&cs("*("), &ctype, &cs(" *)"), &var]);
            body = sub(&re, &body, &rep);
            let new_decl = replace_all(&whole, &catv(&[&ctype, &cs(" *")]), &cs("char *"));
            body = replace_first(&body, &cs("\0DECL\0"), &new_decl);
        }
    }
    for (_, child) in super::byte_cursor_retype::variants(&body, name).ok_or(Ni)? {
        body = child;
    }
    body = sub_with(lazy!(r"\bM2C_UNK(8|16|32)?\b", 0), &body, |t, m| match grp(t, m, 1) {
        Some(g) if g == cs("8").as_slice() => cs("s8"),
        Some(g) if g == cs("16").as_slice() => cs("s16"),
        _ => cs("s32"),
    });
    let written = argument_registers_written(asm);
    let Some(mut body) = declare_arguments(&body, name, written.as_ref())? else { return Ok(None) };
    if let Some(w) = &written {
        if !w.is_empty() { body = pass_arguments_through(&body, name, w)?; }
    }
    typed_dereferences(&body, name).map(Some).ok_or(Ni)
}

/// `text.replace(old, new, 1)`.
fn replace_first(t: &[char], old: &[char], new: &[char]) -> Vec<char> {
    if old.is_empty() { return catv(&[new, t]); }
    for i in 0..t.len() {
        if t[i..].starts_with(old) { return catv(&[&t[..i], new, &t[i + old.len()..]]); }
    }
    t.to_vec()
}

/// `static_helpers(source)`: `source` with its `inline` functions made `static inline`.
pub fn static_helpers(source: &[char]) -> Vec<char> {
    let clean = blank(source);
    let mut inserts = vec![];
    for m in lazy!(r"(?m)^[ \t]*inline\b[^;{}(]*", 0).find_all(&clean) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        if lazy!(r"\bstatic\b", 0).search(&clean[a..b], 0).is_none() {
            let off = (a..b).find(|&i| clean[i..].starts_with(&cs("inline"))).unwrap();
            inserts.push(off);
        }
    }
    let mut source = source.to_vec();
    for off in inserts.into_iter().rev() {
        source = catv(&[&source[..off], &cs("static "), &source[off..]]);
    }
    source
}

/// `stack_array(draft, name, canonical=False)`: a byte buffer inferred only from m2c's explicit address-of-index loop
/// and literal bound; `Ok(None)` when no shape matches.
pub fn stack_array(draft: &[char], name: &[char], canonical: bool) -> R<Option<Vec<char>>> {
    let Some((sp0, sp1)) = find(draft, name) else { return Ok(None) };
    let clean = blank(draft);
    let Some(opening) = clean[sp0..sp1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp0) else { return Ok(None) };
    let body = &clean[opening..sp1.min(clean.len())];
    if body.contains(&'#') || lazy!(r"\bvolatile\b", 0).search(body, 0).is_some() { return Ok(None); }
    let decl = lazy!(r"\b(u8|s8|char|unsigned\s+char)\s+(\w+)\s*;", 0);
    for m in decl.find_all(body) {
        let (typ, var) = (grp(body, &m, 1).unwrap(), grp(body, &m, 2).unwrap());
        let (m_start, m_end, var_start) = (m[0].unwrap(), m[1].unwrap(), m[4].unwrap());
        let ve = escape(var);
        let access_re = rx(&[&cs(r"(?&)\s*\(\s*&\s*"), &ve, &cs(r"\s*\)\s*\[\s*(\w+)\s*\]")], 0);
        let Some(access) = access_re.search(body, 0) else { continue };
        let index = grp(body, &access, 1).unwrap();
        let ie = escape(index);
        let (a_start, a_end) = (access[0].unwrap(), access[1].unwrap());
        let bound_re = rx(&[&cs(r"\bwhile\s*\(\s*"), &ie, &cs(r"\s*<\s*(0x[0-9a-fA-F]+|\d+)\s*\)")], 0);
        let Some(bound) = bound_re.search(&body[a_end..], 0) else { continue };
        let before = &body[..a_start];
        let inc_re = rx(&[&cs(r"\b"), &ie, &cs(r"\s*(?:\+=\s*1|\+\+)\s*;")], 0);
        if inc_re.search(before, 0).is_none() { continue; }
        let btxt = grp(&body[a_end..], &bound, 1).unwrap();
        let length = parse_num(btxt, false)?;
        let zero_re = rx(&[&cs(r"\b"), &ie, &cs(r"\s*=\s*0\s*;")], 0);
        if !(2..=4096).contains(&length) || zero_re.search(before, 0).is_none() { continue; }
        let uses = rx(&[&cs(r"\b"), &ve, &cs(r"\b")], 0).find_all(body);
        let amp = lazy!(r"(?&)\s*$", 0);
        if uses.iter().any(|h| h[0].unwrap() != var_start && amp.search(&body[..h[0].unwrap()], 0).is_none()) { continue; }
        let changed = &draft[opening..sp1];
        let ins = catv(&[typ, &cs(" "), var, &cs(&format!("[{length}];"))]);
        let mut changed = catv(&[&changed[..m_start], &ins, &changed[m_end..]]);
        let full = rx(&[&cs(r"(?&)\s*\(\s*&\s*"), &ve, &cs(r"\s*\)\s*\[\s*"), &ie, &cs(r"\s*\]")], 0);
        changed = sub(&full, &changed, &catv(&[&cs("&"), var, &cs("["), index, &cs("]")]));
        let amp_var = rx(&[&cs(r"(?&)\s*\b"), &ve, &cs(r"\b(?!\s*\[)")], 0);
        changed = sub(&amp_var, &changed, var);
        if canonical {
            let fill_re = rx(&[&cs(r"\bdo\s*\{\s*"), &ie, &cs(r"\s*(?:\+=\s*1|\+\+)\s*;\s*\*\s*(\w+)\s*=\s*([^;{}]+);\s*\1\s*=\s*&"), &ve,
                               &cs(r"\s*\[\s*"), &ie, &cs(r"\s*\]\s*;\s*\}")], 0);
            let Some(fill) = fill_re.search(&changed, 0) else { return Ok(None) };
            let ptr = grp(&changed, &fill, 1).unwrap().to_vec();
            let fill2 = grp(&changed, &fill, 2).unwrap().to_vec();
            let pe = escape(&ptr);
            if rx(&[&cs(r"\b(?:"), &ie, &cs("|"), &pe, &cs(r")\b")], 0).search(&fill2, 0).is_some() { return Ok(None); }
            if rx(&[&cs(r"\b"), &pe, &cs(r"\b")], 0).find_all(&blank(&changed)).len() != 4 { return Ok(None); }
            let (fs, fe) = (fill[0].unwrap(), fill[1].unwrap());
            let repl = catv(&[&cs("do { "), var, &cs("["), index, &cs("] = "), &fill2, &cs("; "), index, &cs("++; }")]);
            changed = catv(&[&changed[..fs], &repl, &changed[fe..]]);
            changed = sub(&rx(&[&cs(r"\b(?:u8|s8|char|unsigned\s+char)\s*\*\s*"), &pe, &cs(r"\s*;")], 0), &changed, &[]);
            changed = sub(&rx(&[&cs(r"\b"), &pe, &cs(r"\s*=\s*"), &ve, &cs(r"\s*;")], 0), &changed, &[]);
        }
        return Ok(Some(catv(&[&draft[..opening], &changed, &draft[sp1..]])));
    }
    Ok(None)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let ni = || "ni".to_string();
    let ro = |r: R<Vec<char>>| match r { Ok(v) => s(&v), Err(_) => "ni".to_string() };
    let rn = |r: R<Option<Vec<char>>>| match r { Ok(v) => opt(v, |x| s(&x)), Err(_) => "ni".to_string() };
    // the three siblings the Python calls, each the crate's own port (`byte_field_macros.expand`, the first variant of
    // `hardware_operation_repairs.variants(body, name, "mips", asm)`, `m2c_integer_derefs.typed_dereferences`)
    let hardware = |body: &[char], name: &[char], asm: &[char]| -> Option<Vec<char>> {
        super::hardware_operation_repairs::variants(body, name, &cs("mips"), asm).into_iter().next().map(|(_, t)| t)
    };
    let typed = |b: &[char], n: &[char]| -> Option<Vec<char>> { super::m2c_integer_derefs::typed_dereferences(b, n) };
    let expand_byte_fields = |src: &[char], header: &[char]| -> Vec<char> { super::byte_field_macros::expand(src, header) };
    Some(match name {
        "m2cfix._split_top_level" => list(&split_top_level(&text(a[0])), |x| s(x)),
        "m2cfix._closing" => { let st = int(a[1]); if st < 0 { ni() } else { i(closing(&text(a[0]), st as usize)) } }
        "m2cfix._field_macros" => ro(field_macros(&text(a[0]), &text(a[1]))),
        "m2cfix.expand_macros" => ro(expand_macros(&text(a[0]), &text(a[1]), &expand_byte_fields)),
        "m2cfix.argument_registers_written" => opt(argument_registers_written(&text(a[0])), |w| list(&w.into_iter().collect::<Vec<_>>(), |x| x.to_string())),
        "m2cfix._declare_arguments" => {
            let w: Option<BTreeSet<u8>> = if a[2] == "none" { None } else { Some(items(a[2]).into_iter().map(|x| x.parse().unwrap()).collect()) };
            rn(declare_arguments(&text(a[0]), &text(a[1]), w.as_ref()))
        }
        "m2cfix._complete_own_calls" => ro(complete_own_calls(&text(a[0]), &text(a[1]), int(a[2]) as usize)),
        "m2cfix._byte_field_loads" => ro(byte_field_loads(&text(a[0]), &text(a[1]), &text(a[2]))),
        "m2cfix._pass_arguments_through" => {
            let w: BTreeSet<u8> = items(a[2]).into_iter().map(|x| x.parse().unwrap()).collect();
            ro(pass_arguments_through(&text(a[0]), &text(a[1]), &w))
        }
        "m2cfix.overlay_call_aliases" => s(&overlay_call_aliases(&text(a[0]), &text(a[1]))),
        "m2cfix._float_scalar_parameter" => b(float_scalar_parameter(&text(a[0]))),
        "m2cfix.refine_draft" => rn(refine_draft(&text(a[0]), &text(a[1]), &text(a[2]), &hardware, &typed)),
        "m2cfix.static_helpers" => s(&static_helpers(&text(a[0]))),
        "m2cfix.stack_array" => rn(stack_array(&text(a[0]), &text(a[1]), boolean(a[2]))),
        _ => return None,
    })
}

#[cfg(test)]
mod address_scale_tests {
    use super::*;

    fn refined(body: &str) -> String {
        let asm = cs("glabel func_80002000\njr $ra\nnop\nendlabel func_80002000\n");
        let out = refine_draft(
            &cs(body), &cs("func_80002000"), &asm,
            &|_, _, _| None, &|source, _| Some(source.to_vec()),
        ).unwrap().unwrap();
        out.iter().collect()
    }

    #[test]
    fn keeps_word_pointer_scale_for_both_operand_orders() {
        for expression in ["(arg0 * 92) + &D_80001000", "&D_80001000 + (arg0 * 92)", "(arg0 * 92) + (&D_80001000)"] {
            let draft = format!("extern M2C_UNK D_80001000;\nvoid func_80002000(s32 arg0) {{\n    use((s32)({expression}));\n}}\n");
            let out = refined(&draft);
            assert!(out.contains("extern s32 D_80001000;"), "{out}");
            assert!(out.contains(expression), "{out}");
        }
    }

    #[test]
    fn a_bare_call_use_does_not_override_a_scaled_use_in_the_same_function() {
        let draft = "extern M2C_UNK D_80001000;\nvoid func_80002000(s32 arg0) {\n    use(&D_80001000);\n    use(arg0 + (&D_80001000));\n}\n";
        let out = refined(draft);
        assert!(out.contains("extern s32 D_80001000;"));
        assert!(out.contains("use(&D_80001000);"));
        assert!(out.contains("arg0 + (&D_80001000)"));
    }

    #[test]
    fn only_bare_arguments_use_byte_array_spelling() {
        let draft = "extern M2C_UNK D_80001000;\nextern char D_80002000[];\nvoid func_80002000(s32 arg0) {\n    use(&D_80001000);\n    use(arg0 + (&D_80002000));\n}\n";
        let out = refined(draft);
        assert!(out.contains("extern char D_80001000[];"), "{out}");
        assert!(out.contains("use(D_80001000);"), "{out}");
        assert!(out.contains("arg0 + (&D_80002000)"), "{out}");
    }
}
