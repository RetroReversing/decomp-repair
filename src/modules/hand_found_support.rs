//! hand_found_support.py: what the hand-found families share (target instructions, `M2C_FIELD` accesses, straight-line
//! statements). Public functions answer through `dispatch`; the functions that take a Python `View` take `(source, name)`
//! here (the Python-side stand-ins are in tests/modgen/hand_found_support.py). `ni`: Python's `int` would raise or the
//! value exceeds 128 bits.
use super::arm_block_support::{brace_pairs, local_declaration, statements};
use super::csource::{splitlines, sub};
use super::integer_repair_support::{split_args, view, View, IDENT, NUMBER};
use super::line_scan::with_local;
use super::pattern_repairs::{close_paren, finditer, group, re, slice, span};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn strip(t: &[char]) -> &[char] {
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1);
    let t = &t[..b];
    let a = t.iter().take_while(|&&c| py_isspace(c)).count();
    &t[a..]
}

fn fm(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

/// `LOADS`.
pub const LOADS: [&str; 8] = ["lw", "lh", "lhu", "lb", "lbu", "lwc1", "lwl", "lwr"];
/// `STORES`.
pub const STORES: [&str; 6] = ["sw", "sh", "sb", "swc1", "swl", "swr"];

/// `number(text)`: an assembly or C integer (`0x80`, `-0x4`, `12`, C suffixes). `Err`: Python raises or the value is huge.
pub fn number(text: &[char]) -> R<i128> {
    let t = strip(text);
    let mut n = t.len();
    while n > 0 && matches!(t[n - 1], 'u' | 'U' | 'l' | 'L') {
        n -= 1;
    }
    let t = &t[..n];
    let negative = t.first() == Some(&'-');
    let k = t.iter().take_while(|&&c| c == '+' || c == '-').count();
    let t = &t[k..];
    let hex = t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X');
    let digits = if hex { &t[2..] } else { t };
    if digits.is_empty() || digits.len() > 30 || !digits.iter().all(|c| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }) {
        return Err(());
    }
    let s: String = digits.iter().collect();
    let v = i128::from_str_radix(&s, if hex { 16 } else { 10 }).map_err(|_| ())?;
    Ok(if negative { -v } else { v })
}

/// `operands(text)`: the comma-separated operands of an instruction, commas inside parentheses kept.
pub fn operands(text: &[char]) -> Vec<Text> {
    let (mut found, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (at, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if c == ',' && depth == 0 {
            found.push(strip(&text[start..at]).to_vec());
            start = at + 1;
        }
    }
    if !strip(&text[start..]).is_empty() {
        found.push(strip(&text[start..]).to_vec());
    }
    found
}

/// `instructions(asm)`: `[(mnemonic, [operands])]` of an assembly listing.
pub fn instructions(asm: &[char]) -> Vec<(Text, Vec<Text>)> {
    let comment = re(r"/\*.*?\*/");
    let word = re(r"(\S+)\s*(.*)");
    let mut found = vec![];
    for line in splitlines(asm) {
        let t = sub(&comment, line, &[' ']);
        let text = strip(&t);
        let skip = text.is_empty()
            || text.last() == Some(&':')
            || text.first() == Some(&'.')
            || ["glabel", "endlabel", "dlabel", "jlabel", "enddlabel"].iter().any(|p| text.starts_with(&cs(p)[..]));
        if skip {
            continue;
        }
        let hit = word.match_at(text, 0).unwrap();
        found.push((group(text, &hit, 1).to_vec(), operands(group(text, &hit, 2))));
    }
    found
}

/// `copy_source(op, args)`: (destination, source) register of a register copy.
pub fn copy_source(op: &[char], args: &[Text]) -> Option<(Text, Text)> {
    let is = |s: &str| op == &cs(s)[..];
    let zero = cs("$zero");
    if (is("move") || is("mov.s")) && args.len() == 2 {
        return Some((args[0].clone(), args[1].clone()));
    }
    if (is("addu") || is("or") || is("daddu")) && args.len() == 3 {
        if args[2] == zero {
            return Some((args[0].clone(), args[1].clone()));
        }
        if args[1] == zero {
            return Some((args[0].clone(), args[2].clone()));
        }
    }
    None
}

/// `memory(operand)`: (offset, base register) of `0x80($s0)`; `Ok(None)` for anything else.
pub fn memory(operand: &[char]) -> R<Option<(i128, Text)>> {
    let t = strip(operand);
    let Some(hit) = fm(&format!(r"(-?{NUMBER})?\((\$\w+)\)"), t) else { return Ok(None) };
    let offset = if hit[2].is_some() { number(group(t, &hit, 1))? } else { 0 };
    Ok(Some((offset, group(t, &hit, 2).to_vec())))
}

/// `field_size(type_text)`: bytes of a field type as m2c writes it, `None` when it is not one this reads.
pub fn field_size(type_text: &[char]) -> Option<i128> {
    let mut text: Text = vec![];
    for (i, w) in type_text.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).enumerate() {
        if i > 0 {
            text.push(' ');
        }
        text.extend_from_slice(w);
    }
    if text.windows(4).any(|w| w == &cs("(**)")[..]) {
        return Some(4);
    }
    let hit = fm(r"(.+?)\s*\*", &text)?;
    let inner = strip(group(&text, &hit, 1));
    if inner.last() == Some(&'*') {
        return Some(4);
    }
    let s: String = inner.iter().collect();
    Some(match s.as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 1,
        "s16" | "u16" | "short" | "unsigned short" => 2,
        "s32" | "u32" | "int" | "unsigned int" | "unsigned" | "f32" | "float" => 4,
        "s64" | "u64" | "f64" | "double" => 8,
        _ => return None,
    })
}

/// `Field`: one `M2C_FIELD(base, T *, offset)` access; `start`/`end` span the whole access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub start: usize,
    pub end: usize,
    pub base: Text,
    pub kind: Text,
    pub offset: i128,
    pub size: Option<i128>,
}

impl Field {
    /// `Field.overlaps(other)`.
    pub fn overlaps(&self, other: &Field) -> bool {
        match (self.size, other.size) {
            (Some(a), Some(b)) => !(self.offset + a <= other.offset || other.offset + b <= self.offset),
            _ => true,
        }
    }
}

/// `fields(clean, lo=0, hi=None)`: every `M2C_FIELD(IDENT, T, number)` in `clean[lo:hi]`, in order.
pub fn fields(clean: &[char], lo: usize, hi: Option<usize>) -> R<Vec<Field>> {
    let hi = hi.unwrap_or(clean.len());
    let mut found = vec![];
    if lo > clean.len() {
        return Ok(found);
    }
    for hit in finditer(&re(r"(?<![\w.>])M2C_FIELD\s*\("), clean, lo, hi) {
        let (hs, he) = span(&hit, 0);
        let opening = he - 1;
        let Some(closing) = close_paren(clean, opening) else { continue };
        if closing > hi {
            continue;
        }
        let inner = slice(clean, opening + 1, closing - 1);
        let parts = split_args(inner);
        if parts.len() != 3 {
            continue;
        }
        let piece = |k: usize| strip(&inner[parts[k].0..parts[k].1]);
        let (base, kind, offset) = (piece(0), piece(1), piece(2));
        if fm(IDENT, base).is_none() || fm(NUMBER, offset).is_none() {
            continue;
        }
        found.push(Field { start: hs, end: closing, base: base.to_vec(), kind: kind.to_vec(), offset: number(offset)?, size: field_size(kind) });
    }
    Ok(found)
}

/// `blocks(part)`: the `(lo, hi)` interiors of the function body and of every brace pair inside it.
pub fn blocks(part: &View) -> Option<Vec<(usize, usize)>> {
    let pairs = brace_pairs(&part.clean, part.opening as isize, part.end as isize)?.unwrap_or_default();
    let mut sorted = pairs;
    sorted.sort();
    let mut out = vec![(part.opening + 1, part.end - 1)];
    out.extend(sorted.into_iter().filter(|&(a, _)| a != part.opening).map(|(a, b)| (a + 1, b)));
    Some(out)
}

/// `simple(text)`: a statement that is one `;`-ended expression with no block, label or jump.
pub fn simple(text: &[char]) -> bool {
    let t = strip(text);
    t.last() == Some(&';')
        && !t.contains(&'{')
        && !t.contains(&'}')
        && re(r"(?:return|goto|break|continue|case|default|if|else|while|for|do|switch)\b").match_at(t, 0).is_none()
        && re(&format!(r"{IDENT}\s*:(?!:)")).match_at(t, 0).is_none()
}

/// `calls_in(text, allow)`: names called in `text`, the names in `allow` not counted.
pub fn calls_in(text: &[char], allow: &[Text]) -> Vec<Text> {
    re(&format!(r"(?<![\w.>])({IDENT})\s*\(")).find_all(text).iter().map(|m| group(text, m, 1).to_vec()).filter(|n| !allow.contains(n)).collect()
}

/// `store_target(text)`: (lvalue, value) of `LVALUE = VALUE;` (a plain `=`).
pub fn store_target(text: &[char]) -> Option<(Text, Text)> {
    let hit = fm(r"\s*([^=;]+?)\s*=(?!=)\s*([^;]*?)\s*;\s*", text)?;
    let lvalue = group(text, &hit, 1);
    if re(r"[-+*/%&|^<>!]$").search(lvalue, 0).is_some() {
        return None;
    }
    Some((lvalue.to_vec(), group(text, &hit, 2).to_vec()))
}

/// `writes(text, name)`: `text` assigns to, steps or takes the address of local `name`.
pub fn writes(text: &[char], name: &[char]) -> bool {
    let n = esc(name);
    re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?&)\s*{n}\b|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"
    ))
    .search(text, 0)
    .is_some()
}

/// `mentions_of(text, name)`.
pub fn mentions_of(text: &[char], name: &[char]) -> Vec<usize> {
    re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(text).iter().map(|m| m[0].unwrap()).collect()
}

/// `fresh(name, taken, suffix)`.
pub fn fresh(name: &[char], taken: &[Text], suffix: &[char]) -> Text {
    let mut new = name.to_vec();
    new.push('_');
    new.extend_from_slice(suffix);
    while taken.contains(&new) {
        new.push('_');
    }
    new
}

/// `declare(source, part, declarations)`: an edit adding each declaration; `None`: Python raises (`ni`).
pub fn declare(source: &[char], part: &View, declarations: &[Text]) -> Option<(usize, usize, Text)> {
    let first_decl = declarations.first()?;
    let (start, end, text, indent): (usize, usize, Text, Text) = match with_local(source, part, first_decl) {
        None => {
            let body = slice(source, part.opening + 1, part.end - 1);
            let m = re(r"\s*?([ \t]*)\S").match_at(body, 0);
            let indent = match m {
                Some(m) => group(body, &m, 1).to_vec(),
                None => cs("    "),
            };
            let mut t = vec!['\n'];
            t.extend_from_slice(&indent);
            t.extend_from_slice(first_decl);
            (part.opening + 1, part.opening + 1, t, indent)
        }
        Some((a, b, t)) => {
            let m = re(r"\n([ \t]*)").match_at(&t, 0)?;
            let indent = group(&t, &m, 1).to_vec();
            (a, b, t, indent)
        }
    };
    let mut text = text;
    for d in &declarations[1..] {
        text.push('\n');
        text.extend_from_slice(&indent);
        text.extend_from_slice(d);
    }
    Some((start, end, text))
}

/// `declaring(kind, name)`: `T name;` with a pointer type written the way m2c does.
pub fn declaring(kind: &[char], name: &[char]) -> Text {
    let mut out = strip(kind).to_vec();
    if out.last() != Some(&'*') {
        out.push(' ');
    }
    out.extend_from_slice(name);
    out.push(';');
    out
}

/// `local_type(part, name)`.
pub fn local_type(part: &View, name: &[char]) -> Option<Text> {
    let (ty, stars) = local_declaration(&part.clean, part.opening, name)?;
    let mut out = ty;
    if !stars.is_empty() {
        out.push(' ');
    }
    out.extend(stars);
    Some(strip(&out).to_vec())
}

/// `indentation(source, at)`: `None` for a negative `at` (Python counts from the end).
pub fn indentation(source: &[char], at: isize) -> Option<Text> {
    if at < 0 {
        return None;
    }
    let at = (at as usize).min(source.len());
    let start = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    Some(source[start..at].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let ni = || "ni".to_string();
    let words = |x: &str| -> Vec<Text> { items(x).iter().map(|w| text(w)).collect() };
    let pair = |p: &(Text, Text)| format!("({},{})", s(&p.0), s(&p.1));
    match name {
        "hand_found_support.number" => Some(number(&text(a[0])).map_or_else(|_| ni(), i)),
        "hand_found_support.operands" => Some(list(&operands(&text(a[0])), |t| s(t))),
        "hand_found_support.instructions" => Some(list(&instructions(&text(a[0])), |(m, ops)| format!("({},{})", s(m), list(ops, |t| s(t))))),
        "hand_found_support.copy_source" => Some(opt(copy_source(&text(a[0]), &words(a[1])), |p| pair(&p))),
        "hand_found_support.memory" => Some(match memory(&text(a[0])) {
            Err(()) => ni(),
            Ok(None) => "none".into(),
            Ok(Some((o, b))) => format!("({},{})", o, s(&b)),
        }),
        "hand_found_support.field_size" => Some(opt(field_size(&text(a[0])), i)),
        "hand_found_support.fields" => {
            let (lo, hi) = (int(a[1]), if a[2] == "none" { None } else { Some(int(a[2])) });
            if lo < 0 || hi.is_some_and(|h| h < 0) {
                return Some(ni());
            }
            Some(match fields(&text(a[0]), lo as usize, hi.map(|h| h as usize)) {
                Err(()) => ni(),
                Ok(v) => list(&v, |f| {
                    format!("({},{},{},{},{},{})", f.start, f.end, s(&f.base), s(&f.kind), f.offset, f.size.map_or("none".to_string(), |z| z.to_string()))
                }),
            })
        }
        "hand_found_support.blocks" => Some(match view(&text(a[0]), &text(a[1])) {
            None => "none".into(),
            Some(part) => match blocks(&part) {
                None => ni(),
                Some(v) => list(&v, |p| format!("({},{})", p.0, p.1)),
            },
        }),
        "hand_found_support.simple" => Some(b(simple(&text(a[0])))),
        "hand_found_support.calls_in" => Some(list(&calls_in(&text(a[0]), &words(a[1])), |t| s(t))),
        "hand_found_support.store_target" => Some(opt(store_target(&text(a[0])), |p| pair(&p))),
        "hand_found_support.writes" => Some(b(writes(&text(a[0]), &text(a[1])))),
        "hand_found_support.mentions_of" => Some(list(&mentions_of(&text(a[0]), &text(a[1])), |v| v.to_string())),
        "hand_found_support.fresh" => Some(s(&fresh(&text(a[0]), &words(a[1]), &text(a[2])))),
        "hand_found_support.declare" => Some(match view(&text(a[0]), &text(a[1])) {
            None => "none".into(),
            Some(part) => match declare(&text(a[0]), &part, &words(a[2])) {
                None => ni(),
                Some((x, y, t)) => format!("({},{},{})", x, y, s(&t)),
            },
        }),
        "hand_found_support.declaring" => Some(s(&declaring(&text(a[0]), &text(a[1])))),
        "hand_found_support.local_type" => Some(match view(&text(a[0]), &text(a[1])) {
            None => "none".into(),
            Some(part) => opt(local_type(&part, &text(a[2])), |t| s(&t)),
        }),
        "hand_found_support.indentation" => Some(indentation(&text(a[0]), int(a[1])).map_or_else(ni, |t| s(&t))),
        "hand_found_support.stmts" => Some(match view(&text(a[0]), &text(a[1])) {
            None => "none".into(),
            Some(part) => match statements(&part.clean, int(a[2]), int(a[3])) {
                None => ni(),
                Some(v) => list(&v, |p| format!("({},{})", p.0, p.1)),
            },
        }),
        _ => None,
    }
}
