//! indexed_symbol_records.py: address-named tables indexed by `i * STRIDE`, written back as the record array the game declared.
//! `variants(source, name, header='', asm='')` answers `None` (`"ni"`) where Python raises: `int(text, 0)` on a decimal
//! with a leading zero (`010`) in a literal or in a `%lo(D_X + 010)` operand, or a value beyond 128 bits.
//! One caveat: when one address has several different target loads (or only different stores), Python's choice of width
//! depends on set iteration order (hash seed); here the first of the sorted ops is used.
use super::cs;
use super::csource::{blank, find, sub};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, re, re_m};
use super::wave3_m_util::strip;
use crate::pyre::{Regex, DOTALL};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
const FAMILY: &str = "indexed_symbol_records";
const TAG: &str = "IndexedRow";
pub const SYMBOL: &str = "D_[0-9A-Fa-f]{8}";

fn size(kind: &str) -> Option<i128> {
    Some(match kind {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" => 2,
        "s32" | "u32" | "int" | "f32" | "float" => 4,
        _ => return None,
    })
}
fn width(op: &str) -> &'static str {
    match op {
        "sb" => "u8",
        "sh" => "s16",
        "sw" => "s32",
        "lb" => "s8",
        "lbu" => "u8",
        "lh" => "s16",
        "lhu" => "u16",
        "lw" => "s32",
        _ => "f32",
    }
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn pr(s: &str) -> Regex {
    re(&s.replace("$ID", IDENT).replace("$SYM", SYMBOL))
}
fn pr_m(s: &str) -> Regex {
    re_m(&s.replace("$ID", IDENT).replace("$SYM", SYMBOL))
}
fn full(s: &str) -> Regex {
    re(&format!("(?:{})\\Z", s.replace("$ID", IDENT).replace("$SYM", SYMBOL)))
}
fn g(t: &[char], m: &Caps, k: usize) -> Option<Text> {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(t[a..b].to_vec()),
        _ => None,
    }
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}
fn count(r: &Regex, t: &[char]) -> usize {
    r.find_all(t).len()
}

/// `int(text.rstrip('uU'), 0)` for `NUMBER` text.
fn value(text: &[char]) -> Result<i128, ()> {
    let mut t = text;
    while let Some(&c) = t.last() {
        if c == 'u' || c == 'U' {
            t = &t[..t.len() - 1];
        } else {
            break;
        }
    }
    int0(&st(t))
}
fn int0(s: &str) -> Result<i128, ()> {
    if s.len() > 2 && (s.starts_with("0x") || s.starts_with("0X")) {
        return i128::from_str_radix(&s[2..], 16).map_err(|_| ());
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return Err(());
    }
    s.parse::<i128>().map_err(|_| ())
}

pub fn wrapped(text: &[char]) -> bool {
    text.first() == Some(&'(') && close(text, 0, '(', ')') == Some(text.len())
}

/// `_split(text, operator)`: split at the top-level `operator` (`+` or `*`).
pub fn split(text: &[char], operator: &str) -> Vec<Text> {
    let (mut parts, mut depth, mut last) = (vec![], 0i64, 0usize);
    for f in re(r"[()\[\]]|\+\+|\+|\*").find_all(text) {
        let (a, b) = (f[0].unwrap(), f[1].unwrap());
        let token = st(&text[a..b]);
        if token == "(" || token == "[" {
            depth += 1;
        } else if token == ")" || token == "]" {
            depth -= 1;
        } else if token == operator && depth == 0 {
            parts.push(strip(&text[last..a]).to_vec());
            last = b;
        }
    }
    parts.push(strip(&text[last..]).to_vec());
    parts
}

pub type Temps = Vec<(Text, Vec<(usize, Text)>)>;
pub type Terms = (Vec<Text>, i128, Vec<(Text, i128)>);

/// `_terms(text, temps, at, seen)`.
pub fn terms(text: &[char], temps: &Temps, at: usize, seen: &[Text]) -> Result<Option<Terms>, ()> {
    let text = strip(text);
    let parts = split(text, "+");
    if parts.len() > 1 {
        let (mut symbols, mut constant, mut indices) = (vec![], 0i128, vec![]);
        for part in &parts {
            let Some(inner) = terms(part, temps, at, seen)? else { return Ok(None) };
            symbols.extend(inner.0);
            constant += inner.1;
            indices.extend(inner.2);
        }
        return Ok(Some((symbols, constant, indices)));
    }
    if let Some(c) = re(r"^\(\s*(?:char|s8|u8)\s*\*\s*\)\s*").match_at(text, 0) {
        return terms(&text[c[1].unwrap()..], temps, at, seen);
    }
    if wrapped(text) {
        return terms(&text[1..text.len() - 1], temps, at, seen);
    }
    if full(r"(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?").match_at(text, 0).is_some() {
        return Ok(Some((vec![], value(text)?, vec![])));
    }
    let sym = full(r"(?&)?\s*($SYM)");
    if let Some(m) = sym.match_at(text, 0) {
        return Ok(Some((vec![g(text, &m, 1).unwrap()], 0, vec![])));
    }
    let product = split(text, "*");
    if product.len() == 2 && full(r"(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?").match_at(&product[1], 0).is_some() {
        let index = if wrapped(&product[0]) { strip(&product[0][1..product[0].len() - 1]).to_vec() } else { product[0].clone() };
        return Ok(Some((vec![], 0, vec![(index, value(&product[1])?)])));
    }
    if let Some((_, list)) = temps.iter().find(|(k, _)| k[..] == *text) {
        if !seen.iter().any(|s| s[..] == *text) {
            if let Some((_, earlier)) = list.iter().filter(|(w, _)| *w < at).last() {
                let mut next_seen = seen.to_vec();
                next_seen.push(text.to_vec());
                return terms(earlier, temps, at, &next_seen);
            }
        }
    }
    Ok(None)
}

/// `_target_widths(asm)`: address -> the ops that touch it.
fn target_widths(asm: &[char]) -> Result<Vec<(i128, BTreeSet<String>)>, ()> {
    let r = pr(r"\b(?P<op>sb|sh|sw|lb|lbu|lh|lhu|lw|swc1|lwc1)\s+\$\w+\s*,\s*%lo\(\s*(?P<sym>$SYM)\s*(?:\+\s*(?P<add>0[xX][0-9A-Fa-f]+|\d+))?\s*\)");
    let mut out: Vec<(i128, BTreeSet<String>)> = vec![];
    for m in r.find_all(asm) {
        let n = |k: &str| super::wave10_p_util::gno(asm, &m, &r, k);
        let sym = n("sym").unwrap();
        let mut address = i128::from_str_radix(&st(&sym[2..]), 16).map_err(|_| ())?;
        if let Some(add) = n("add") {
            address += int0(&st(&add))?;
        }
        let op = st(&n("op").unwrap());
        match out.iter_mut().find(|(a, _)| *a == address) {
            Some(slot) => {
                slot.1.insert(op);
            }
            None => out.push((address, BTreeSet::from([op]))),
        }
    }
    Ok(out)
}

/// `_type(address, cast, widths)`.
fn type_of(address: i128, cast: &Option<Text>, widths: &[(i128, BTreeSet<String>)]) -> Option<String> {
    let cast_s = cast.as_ref().map(|c| st(c));
    let known = cast_s.as_deref().filter(|c| size(c).is_some());
    let Some((_, ops)) = widths.iter().find(|(a, _)| *a == address).filter(|(_, o)| !o.is_empty()) else {
        return known.map(|c| c.to_string());
    };
    let mut sorted: Vec<&String> = ops.iter().collect();
    sorted.sort_by_key(|op| !op.starts_with('l'));
    let kind = width(sorted[0]);
    if let Some(c) = known {
        if size(c) == size(kind) && ops.iter().all(|op| op.starts_with('s')) {
            return Some(c.to_string());
        }
    }
    Some(kind.to_string())
}

/// `_offset_temps(text, blank)`: the counter's carried byte offsets written as `(i * S)`.
pub fn offset_temps(text: &[char], blank_text: &[char]) -> (Text, Vec<(Text, Text, Text)>) {
    let mut found: Vec<(Text, Text, Text)> = vec![];
    let step_re = pr_m(r"\b($ID)[ \t]*\+=[ \t]*1;\s*($ID)[ \t]*=[ \t]*\1[ \t]*\*[ \t]*(\d+);");
    for step in step_re.find_all(blank_text) {
        let (counter, temp, scale) = (g(blank_text, &step, 1).unwrap(), g(blank_text, &step, 2).unwrap(), g(blank_text, &step, 3).unwrap());
        let (cs_, ts, ss) = (st(&counter), st(&temp), st(&scale));
        let writes = pr_m(&format!(r"^[ \t]*{ts}[ \t]*=[ \t]*([^=;]+);[ \t]*\n")).find_all(blank_text);
        if writes.len() != 2
            || pr(&format!(r"&[ \t]*{ts}\b|\b{ts}[ \t]*(?:\+\+|--|[-+*/|&^]=)")).search(blank_text, 0).is_some()
        {
            continue;
        }
        let w0 = g(blank_text, &writes[0], 1).unwrap();
        let Some(first) = full(&format!(r"(\d+)[ \t]*\*[ \t]*{ss}")).match_at(strip(&w0), 0) else { continue };
        if !(writes[0][1].unwrap() <= step[0].unwrap()) {
            continue;
        }
        let first_text = g(strip(&w0), &first, 1).unwrap();
        let before = &blank_text[..writes[0][0].unwrap()];
        let started: Vec<Text> = pr(&format!(r"\b{cs_}[ \t]*=[ \t]*([^=;]+);")).find_all(before).iter().map(|m| g(before, m, 1).unwrap()).collect();
        match started.last() {
            Some(l) if strip(l) == &first_text[..] => {}
            _ => continue,
        }
        found.push((counter, temp, scale));
    }
    let mut text = text.to_vec();
    for (counter, temp, scale) in &found {
        let ts = st(temp);
        text = sub(&pr_m(&format!(r"^[ \t]*{ts}[ \t]*=[^=;]+;[ \t]*\n")), &text, &[]);
        text = sub(&pr_m(&format!(r"^[ \t]*$ID[ \t]+{ts}[ \t]*;[ \t]*\n")), &text, &[]);
        text = sub(&pr(&format!(r"\b{ts}\b")), &text, &cs(&format!("({} * {})", st(counter), st(scale))));
    }
    (text, found)
}

/// `_other_tables(text, found, stride)`.
fn other_tables(text: Text, found: &[(Text, Text, Text)], stride: i128) -> Result<Text, ()> {
    let mut text = text;
    for (counter, _, scale) in found {
        let offset = format!(r"\([ \t]*{}[ \t]*\*[ \t]*{}[ \t]*\)", st(counter), st(scale));
        let shape = pr(&format!(r"\*[ \t]*\([ \t]*(?:{offset}[ \t]*\+[ \t]*&?($SYM)|(?&)?($SYM)[ \t]*\+[ \t]*{offset})[ \t]*\)"));
        let hits = shape.find_all(&text);
        for m in hits.iter().rev() {
            let symbol = g(&text, m, 1).or_else(|| g(&text, m, 2)).unwrap();
            let declared = pr(&format!(r"\bextern[ \t]+($ID)[ \t]+{}\b", st(&symbol))).search(&text, 0);
            if let Some(d) = declared {
                let kind = st(&g(&text, &d, 1).unwrap());
                let scale_v: i128 = st(scale).parse().map_err(|_| ())?;
                if size(&kind) == Some(scale_v) && scale_v != stride {
                    text = join(&[&text[..m[0].unwrap()], &cs(&format!("{}[{}]", st(&symbol), st(counter))), &text[m[1].unwrap()..]]);
                }
            }
        }
    }
    Ok(text)
}

/// The last part is the pointee of a read through a pointer to a pointer (`*(s32 **)(...)` gives `s32`): the member is a
/// word, and the read is written back with that cast.
type Access = (usize, usize, Text, i128, Option<String>, Vec<(Text, i128)>, Option<Text>);

/// `_accesses(body, temps, widths)`.
fn accesses(body: &[char], temps: &Temps, widths: &[(i128, BTreeSet<String>)]) -> Result<Vec<Access>, ()> {
    let mut found = vec![];
    let access = pr(r"\*\s*(?:\(\s*(?P<type>$ID)\s*\*\s*(?P<ptr>\*\s*)?\)\s*)?(?=\()|\*\s*\(\s*(?=\(\s*$ID\s*\*)");
    let nested_re = super::wave10_p_util::fm(&format!(r"\s*\(\s*({IDENT})\s*\*\s*\)\s*(\(.*\))\s*"), DOTALL);
    let sym_word = pr(r"\b$SYM\b");
    let words = re(r"\w+");
    for m in access.find_all(body) {
        let mend = m[1].unwrap();
        let from = if body[mend - 1] == '(' { mend - 1 } else { mend };
        let Some(opening) = body[from.min(body.len())..].iter().position(|&c| c == '(').map(|p| p + from) else { continue };
        let Some(stop) = close(body, opening, '(', ')') else { continue };
        let mut inner = body[opening + 1..stop - 1].to_vec();
        let mut cast = super::wave10_p_util::gno(body, &m, &access, "type");
        let pointer = super::wave10_p_util::gno(body, &m, &access, "ptr").is_some();
        // a pointer member is only read back through its cast: a store through one is left as it is
        if pointer && re(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)").match_at(&body[stop.min(body.len())..], 0).is_some() {
            continue;
        }
        if cast.is_none() {
            if let Some(n) = nested_re.match_at(&inner, 0) {
                let wrapped_text = g(&inner, &n, 2).unwrap();
                if wrapped(&wrapped_text) {
                    cast = g(&inner, &n, 1);
                    inner = wrapped_text[1..wrapped_text.len() - 1].to_vec();
                }
            }
        }
        let temp_named = words.find_all(&inner).iter().any(|w| temps.iter().any(|(k, _)| k[..] == inner[w[0].unwrap()..w[1].unwrap()]));
        if sym_word.search(&inner, 0).is_none() && !temp_named {
            continue;
        }
        let Some(t) = terms(&inner, temps, m[0].unwrap(), &[])? else { continue };
        if t.0.len() != 1 || t.2.is_empty() {
            continue;
        }
        let symbol = t.0[0].clone();
        let address = i128::from_str_radix(&st(&symbol[2..]), 16).map_err(|_| ())? + t.1;
        let mut kind = type_of(address, &cast, widths);
        if kind.is_none() && t.2.len() == 2 {
            kind = match t.2.iter().map(|x| x.1).min().unwrap() {
                2 => Some("s16".to_string()),
                4 => Some("s32".to_string()),
                _ => None,
            };
        }
        if pointer {
            kind = Some("s32".to_string());
        }
        found.push((m[0].unwrap(), stop, symbol, address, kind, t.2, if pointer { cast } else { None }));
    }
    Ok(found)
}

/// A table with a name of its own, read the byte way at the rows' offset (`*(s32 *)((u8 *)iconTable + i * 0x10)`, or at
/// the local that carries `i * 0x10`), beside the address-named tables that become records: one row of it per record,
/// `iconTable[i][0]` with the extern as `s32 iconTable[][4]`. Left flat, its offset stays a second product (or keeps the
/// offset local alive) and the compiler no longer shares one scaled index: (start, end, the read, the table, its type).
fn named_rows(body: &[char], temps: &Temps, stride: i128) -> Result<Vec<(usize, usize, String, String, String)>, ()> {
    let read = pr(r"\*\s*\(\s*($ID)\s*\*\s*\)\s*\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*($ID)\s*\+\s*([^()]+?)\s*\)");
    let mut out = vec![];
    for m in read.find_all(body) {
        let (kind, table, offset) = (st(&g(body, &m, 1).unwrap()), g(body, &m, 2).unwrap(), g(body, &m, 3).unwrap());
        let Some(each) = size(&kind) else { continue };
        if full("$SYM").match_at(&table, 0).is_some() || stride % each != 0 {
            continue;
        }
        let Some(t) = terms(&offset, temps, m[0].unwrap(), &[])? else { continue };
        if !t.0.is_empty() || t.1 != 0 || t.2.len() != 1 || t.2[0].1 != stride {
            continue;
        }
        out.push((m[0].unwrap(), m[1].unwrap(), format!("{}[{}][0]", st(&table), st(&t.2[0].0)), st(&table), kind));
    }
    Ok(out)
}

type Member = (Option<String>, i128, String);

/// `_member_lines(members, total, indent)`.
fn member_lines(members: &[(i128, Member)], total: i128, indent: &str) -> Option<Vec<String>> {
    let mut sorted: Vec<&(i128, Member)> = members.iter().collect();
    sorted.sort_by_key(|(o, _)| *o);
    let (mut lines, mut at) = (vec![], 0i128);
    for (offset, (_, sz, text)) in sorted {
        if *offset < at {
            return None;
        }
        if *offset > at {
            lines.push(format!("{indent}char pad{at:X}[0x{:X}];", offset - at));
        }
        lines.push(format!("{indent}{text}"));
        at = offset + sz;
    }
    if at > total {
        return None;
    }
    if total > at {
        lines.push(format!("{indent}char pad{at:X}[0x{:X}];", total - at));
    }
    Some(lines)
}

fn run(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    if pr(&format!(r"\b{TAG}\b")).search(&join(&[source, header]), 0).is_some() {
        return Ok(vec![]);
    }
    let mut head = source[..span.0].to_vec();
    let tail = source[span.1..].to_vec();
    let body0 = blank(&source[span.0..span.1]);
    let original0 = source[span.0..span.1].to_vec();
    let (original, carried) = offset_temps(&original0, &body0);
    let body = blank(&original);
    let mut temps: Temps = vec![];
    for m in pr_m(r"^[ \t]*($ID)\s*=\s*([^=;][^;]*);").find_all(&body) {
        let k = g(&body, &m, 1).unwrap();
        let v = strip(&g(&body, &m, 2).unwrap()).to_vec();
        match temps.iter_mut().find(|(n, _)| *n == k) {
            Some(slot) => slot.1.push((m[0].unwrap(), v)),
            None => temps.push((k, vec![(m[0].unwrap(), v)])),
        }
    }
    let widths = target_widths(asm)?;
    let accs = accesses(&body, &temps, &widths)?;
    if accs.is_empty() {
        return Ok(vec![]);
    }
    let stride = accs.iter().flat_map(|a| a.5.iter().map(|x| x.1)).max().ok_or(())?;
    let (others, accs): (Vec<Access>, Vec<Access>) = accs.into_iter().partition(|a| a.5.iter().all(|x| x.1 != stride));
    if accs.len() < 3 || accs.iter().any(|a| a.4.is_none()) {
        return Ok(vec![]);
    }
    let sz = |a: &Access| size(a.4.as_ref().unwrap()).unwrap();
    let align = accs.iter().map(sz).max().unwrap();
    let base = accs.iter().map(|a| a.3).min().unwrap().div_euclid(align) * align;
    if stride % align != 0 || accs.iter().any(|a| (a.3 - base).rem_euclid(sz(a)) != 0) {
        return Ok(vec![]);
    }
    if others.iter().any(|a| base <= a.3 && a.3 < base + stride) {
        return Ok(vec![]);
    }
    let rows = format!("D_{base:08X}");
    let (mut direct, mut nested): (Vec<(i128, String)>, Vec<(i128, String)>) = (vec![], vec![]);
    let mut inner_scale: Option<i128> = None;
    for a in &accs {
        let (address, kind, indices) = (a.3, a.4.clone().unwrap(), &a.5);
        let outer: Vec<_> = indices.iter().filter(|i| i.1 == stride).collect();
        let rest: Vec<_> = indices.iter().filter(|i| i.1 != stride).collect();
        let offset = address - base;
        if outer.len() != 1 || rest.len() > 1 || offset + size(&kind).unwrap() > stride {
            return Ok(vec![]);
        }
        let slot = |table: &mut Vec<(i128, String)>| -> bool {
            match table.iter().find(|(o, _)| *o == offset) {
                Some((_, k)) => *k == kind,
                None => {
                    table.push((offset, kind.clone()));
                    true
                }
            }
        };
        if !rest.is_empty() {
            if inner_scale.is_some() && inner_scale != Some(rest[0].1) {
                return Ok(vec![]);
            }
            inner_scale = Some(rest[0].1);
            if !slot(&mut nested) {
                return Ok(vec![]);
            }
        } else if !slot(&mut direct) {
            return Ok(vec![]);
        }
    }
    let mut members: Vec<(i128, Member)> =
        direct.iter().map(|(o, k)| (*o, (Some(k.clone()), size(k).unwrap(), format!("{k} m{o:X};")))).collect();
    let (mut start, mut plain): (Option<i128>, bool) = (None, false);
    if !nested.is_empty() {
        let s = nested.iter().map(|n| n.0).min().unwrap();
        start = Some(s);
        let isc = inner_scale.unwrap();
        if nested.iter().map(|(o, k)| o + size(k).unwrap()).max().unwrap() - s > isc {
            return Ok(vec![]);
        }
        let end = direct.iter().map(|d| d.0).filter(|&o| o > s).chain([stride]).min().unwrap();
        if isc == 0 {
            return Err(());
        }
        let cnt = (end - s).div_euclid(isc);
        let fields: Vec<(i128, Member)> = nested.iter().map(|(o, k)| (o - s, (Some(k.clone()), size(k).unwrap(), format!("{k} m{:X};", o - s)))).collect();
        let lines = member_lines(&fields, isc, "        ");
        let Some(lines) = lines else { return Ok(vec![]) };
        if cnt == 0 || members.iter().any(|(o, _)| *o == s) {
            return Ok(vec![]);
        }
        plain = fields.len() == 1 && fields[0].0 == 0 && fields[0].1 .1 == isc;
        let text = if plain {
            format!("{} m{s:X}[{cnt}];", fields[0].1 .0.clone().unwrap())
        } else {
            format!("struct {{\n{}\n    }} m{s:X}[{cnt}];", lines.join("\n"))
        };
        members.push((s, (None, cnt * isc, text)));
    }
    let Some(lines) = member_lines(&members, stride, "    ") else { return Ok(vec![]) };
    let record = format!("typedef struct {{\n{}\n}} {TAG};\nextern {TAG} {rows}[];\n\n", lines.join("\n"));

    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for a in &accs {
        let indices = &a.5;
        let index = indices.iter().find(|i| i.1 == stride).unwrap().0.clone();
        let offset = a.3 - base;
        let rest: Vec<_> = indices.iter().filter(|i| i.1 != stride).collect();
        let mut member = format!("m{offset:X}");
        if let Some(r) = rest.first() {
            let s = start.ok_or(())?;
            member = format!("m{s:X}[{}]", st(&r.0));
            if !plain {
                member.push_str(&format!(".m{:X}", offset - s));
            }
        }
        let read = format!("{rows}[{}].{member}", st(&index));
        edits.push((a.0, a.1, cs(&match &a.6 {
            Some(pointee) => format!("(({} *){read})", st(pointee)),
            None => read,
        })));
    }
    let named = named_rows(&body, &temps, stride)?;
    let mut tables: Vec<&String> = named.iter().map(|r| &r.3).collect();
    tables.sort();
    tables.dedup();
    for table in tables {
        // the table is this function's alone, declared flat with the type every read of it has, and read no other way
        let reads: Vec<_> = named.iter().filter(|r| r.3 == *table).collect();
        let kind = &reads[0].4;
        let word = pr(&format!(r"\b{table}\b"));
        let declaration = pr_m(&format!(r"^([ \t]*extern[ \t]+{kind}[ \t]+{table}[ \t]*\[[ \t]*\])[ \t]*;"));
        let Some(d) = declaration.search(&head, 0) else { continue };
        if reads.iter().any(|r| r.4 != *kind)
            || word.search(header, 0).is_some()
            || count(&word, &blank(&tail)) != 0
            || count(&word, &blank(&head)) != 1
            || count(&word, &body) != reads.len()
        {
            continue;
        }
        let at = d[3].unwrap();
        head = join(&[&head[..at], &cs(&format!("[{}]", stride / size(kind).ok_or(())?)), &head[at..]]);
        edits.extend(reads.iter().map(|r| (r.0, r.1, cs(&r.2))));
    }
    let mut symbols: Vec<String> = accs.iter().map(|a| st(&a.2)).collect();
    symbols.push(rows.clone());
    symbols.sort();
    symbols.dedup();
    let taken: Vec<(usize, usize)> = edits.iter().map(|e| (e.0, e.1)).collect();
    let names = if temps.is_empty() { "(?!)".to_string() } else { temps.iter().map(|(t, _)| esc(t)).collect::<Vec<_>>().join("|") };
    let term = format!(r"(?:\b(?:{names})\b|\([^()]*\)\s*\*\s*\w+|\b\w+\s*\*\s*\w+)");
    let rows_esc = esc(&cs(&rows));
    let symbol = format!(r"(?:\([ \t]*(?:char|s8|u8)[ \t]*\*[ \t]*\)[ \t]*)?(?&)?[ \t]*{rows_esc}\b");
    let sum_re = re(&format!(r"(?<=[(,])\s*(?:(?:{term})\s*\+\s*{symbol}|{symbol}\s*\+\s*{term})\s*(?=[,)])"));
    for m in sum_re.find_all(&body) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        if taken.iter().any(|&(a, b)| a <= ms && ms < b) {
            continue;
        }
        if let Some(t) = terms(&body[ms..me], &temps, ms, &[])? {
            if t.0 == [cs(&rows)] && t.1 == 0 && t.2.len() == 1 && t.2[0].1 == stride {
                edits.push((ms, me, cs(&format!("&{rows}[{}]", st(&t.2[0].0)))));
            }
        }
    }
    edits.sort();
    if edits.windows(2).any(|w| w[0].1 > w[1].0) {
        return Ok(vec![]);
    }
    let mut text = original.clone();
    for (a, b, r) in edits.iter().rev() {
        text = join(&[&text[..*a], r, &text[*b..]]);
    }
    for (temp, _) in &temps {
        let ts = st(temp);
        let uses = count(&pr(&format!(r"\b{ts}\b")), &blank(&text));
        let assign = pr_m(&format!(r"^[ \t]*{ts}\s*=[^=;][^;]*;[ \t]*\n"));
        let assigned = count(&assign, &text);
        let decl = pr_m(&format!(r"^[ \t]*$ID[ \t]+\*?[ \t]*{ts}\s*;[ \t]*\n"));
        if assigned > 0 && decl.search(&text, 0).is_some() && uses == assigned + 1 {
            text = sub(&assign, &text, &[]);
            text = sub(&decl, &text, &[]);
        }
    }
    for each in &symbols {
        let declaration = pr_m(&format!(r"^[ \t]*extern[ \t]+[\w \t]+?[ \t*]{each}\s*(?:\[[^\]\n]*\])?\s*;[^\n]*\n"));
        let word = pr(&format!(r"\b{each}\b"));
        if word.search(header, 0).is_some() {
            return Ok(vec![]);
        }
        head = sub(&declaration, &head, &[]);
        if word.search(&head, 0).is_some() {
            return Ok(vec![]);
        }
        let left = sub(&re(&format!(r"&?{rows_esc}\[")), &blank(&text), &[]);
        if word.search(&left, 0).is_some() {
            return Ok(vec![]);
        }
    }
    let mut out = join(&[&head, &cs(&record), &text, &tail]);
    if !carried.is_empty() {
        out = other_tables(out, &carried, stride)?;
    }
    Ok(vec![(FAMILY.to_string(), out)])
}

/// A neighbour member read through a typed array beside the byte spelling (`D_8026926C[i * 0x53 + v * 3]` for
/// `extern f32 D_8026926C[];`) written the byte way, so it folds into the same records; left flat it is strength reduced
/// on its own. `None` when there is no such read.
fn typed_subscripts(source: &[char], name: &[char]) -> Option<Text> {
    let span = find(source, name)?;
    let clean = blank(source);
    let declared = pr_m(r"^[ \t]*extern[ \t]+(char|[suf](?:8|16|32))[ \t]+(D_[0-9A-Fa-f]{8})[ \t]*\[[ \t]*\][ \t]*;");
    let mut text = source[span.0..span.1].to_vec();
    let mut changed = false;
    for m in declared.find_all(&clean[..span.0]) {
        let (kind, symbol) = (st(&g(&clean, &m, 1)?), st(&g(&clean, &m, 2)?));
        let each = size(&kind)?;
        let read = pr(&format!(r"(?<![\w.>&]){symbol}\[[ \t]*($ID)[ \t]*\*[ \t]*(0[xX][0-9A-Fa-f]+|\d+)[ \t]*(?:\+[ \t]*($ID)[ \t]*\*[ \t]*(0[xX][0-9A-Fa-f]+|\d+)[ \t]*)?\]"));
        loop {
            let hidden = blank(&text);
            let Some(hit) = read.search(&hidden, 0) else { break };
            let mut address = format!("(u8 *)&{symbol} + {} * 0x{:X}", st(&g(&text, &hit, 1)?), value(&g(&text, &hit, 2)?).ok()?.checked_mul(each)?);
            if let Some(index) = g(&text, &hit, 3) {
                address.push_str(&format!(" + {} * 0x{:X}", st(&index), value(&g(&text, &hit, 4)?).ok()?.checked_mul(each)?));
            }
            let written = cs(&format!("*({kind} *)({address})"));
            text = join(&[&text[..hit[0]?], &written, &text[hit[1]?..]]);
            changed = true;
        }
        // a byte table subscripted by a local that carries the row's byte offset (`s0 = i * 0x10; D_8025EDF9[s0]`,
        // #1798059808 of the request list): the same read the byte way, when the local is set to a product
        if each != 1 { continue; }
        let carried = pr(&format!(r"(?<![\w.>&]){symbol}\[[ \t]*($ID)[ \t]*\]"));
        let mut from = 0;
        loop {
            let hidden = blank(&text);
            let Some(hit) = carried.search(&hidden, from) else { break };
            let local = st(&g(&text, &hit, 1)?);
            if pr_m(&format!(r"^[ \t]*{local}[ \t]*=[ \t]*\(?[ \t]*$ID[ \t]*\)?[ \t]*\*[ \t]*(?:0[xX][0-9A-Fa-f]+|\d+)[ \t]*;")).search(&hidden, 0).is_none() {
                from = hit[1]?;
                continue;
            }
            let written = cs(&format!("*({kind} *)((u8 *)&{symbol} + {local})"));
            text = join(&[&text[..hit[0]?], &written, &text[hit[1]?..]]);
            changed = true;
        }
    }
    changed.then(|| join(&[&source[..span.0], &text, &source[span.1..]]))
}

/// `variants(source, name, header='', asm='')`; `None` where Python raises (see the module doc).
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let mut out = run(source, name, header, asm).ok()?;
    if let Some(spelled) = typed_subscripts(source, name) {
        for child in run(&spelled, name, header, asm).ok()? {
            if !out.contains(&child) {
                out.push(child);
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indexed_symbol_records.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &['f'], &[], &[]).unwrap().into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn a_typed_subscript_of_a_neighbour_joins_the_records() {
        let source = "extern s32 D_80269260;\nextern s32 D_80269264;\nextern f32 D_80269268;\nextern f32 D_8026926C[];\nvoid f(s32 i, s32 v) {\n    g(*(s32 *)((u8 *)&D_80269260 + i * 0x14C));\n    g(*(s32 *)((u8 *)&D_80269264 + i * 0x14C + v * 12));\n    h(*(f32 *)((u8 *)&D_80269268 + i * 0x14C + v * 12));\n    h(D_8026926C[i * 0x53 + v * 3]);\n}\n";
        let all = children(source);
        assert!(all.iter().any(|c| c.contains("IndexedRow D_80269260[];") && !c.contains("D_8026926C")), "{all:?}");
        // without the typed read the answer is the one the module already gave
        let byte = source.replace("h(D_8026926C[i * 0x53 + v * 3]);", "h(0.0f);");
        assert_eq!(typed_subscripts(&cs(&byte), &['f']), None);
        assert!(!children(&byte).is_empty());
    }

    #[test]
    fn a_byte_table_subscripted_by_the_rows_offset_local_joins_the_records() {
        let source = "extern char D_80300004[];\nextern char D_80300008[];\nextern char D_80300009[];\nextern char D_8030000C[];\nvoid f(s32 i) {\n    s32 off;\n\n    off = i * 0x10;\n    if (D_80300009[off] & 1) {\n        g(D_80300008[off]);\n        *(s32 *)(D_8030000C + off) += 1;\n    }\n}\n";
        let all = children(source);
        assert!(all.iter().any(|c| c.contains("IndexedRow D_80300008[];") && c.contains("if (D_80300008[i].m1 & 1) {\n        g(D_80300008[i].m0);\n        D_80300008[i].m4 += 1;") && !c.contains("off")), "{all:?}");
        // a subscript that is no row offset is left to the reads the module already knew
        assert!(children(&source.replace("off = i * 0x10;", "off = h(i);")).is_empty());
        assert_eq!(typed_subscripts(&cs(&source.replace("off = i * 0x10;", "off = h(i);")), &['f']), None);
    }

    const REQUESTS: &str = "extern s32 D_80300018[];\nextern s32 D_8030001C[];\nextern s32 D_80300020[];\nextern s32 iconTable[];\nvoid f(s32 arg0) {\n    s32 off;\n    s32 *lines;\n\n    lines = *(s32 **)((u8 *)D_80300018 + arg0 * 0x10);\n    off = arg0 * 0x10;\n    if (*(s32 *)((u8 *)iconTable + off) & 8) {\n        g(lines[0]);\n    }\n    if (*(s32 *)((u8 *)D_8030001C + off) != 0 && (*(s32 *)((u8 *)D_80300020 + off) & 4)) {\n        g(lines[1]);\n    }\n}\n";

    #[test]
    fn a_pointer_member_and_a_named_table_at_the_rows_offset_join_the_records() {
        let all = children(REQUESTS);
        assert!(
            all.iter().any(|c| c.contains("    s32 m0;\n    s32 m4;\n    s32 m8;\n    char padC[0x4];\n} IndexedRow;\nextern IndexedRow D_80300018[];")
                && c.contains("extern s32 iconTable[][4];")
                && c.contains("lines = ((s32 *)D_80300018[arg0].m0);")
                && c.contains("if (iconTable[arg0][0] & 8) {")
                && c.contains("if (D_80300018[arg0].m4 != 0 && (D_80300018[arg0].m8 & 4)) {")
                && !c.contains("off")),
            "{all:?}"
        );
    }

    #[test]
    fn a_named_table_read_another_way_or_a_pointer_member_stored_is_left() {
        // the named table is also read flat: it keeps its declaration and its byte read
        let flat = REQUESTS.replace("g(lines[1]);", "g(iconTable[2]);");
        let all = children(&flat);
        assert!(all.iter().all(|c| c.contains("extern s32 iconTable[];") && c.contains("(u8 *)iconTable + off")), "{all:?}");
        // a store through the pointer-to-pointer cast: no records at all
        let stored = REQUESTS.replace("lines = *(s32 **)((u8 *)D_80300018 + arg0 * 0x10);", "*(s32 **)((u8 *)D_80300018 + arg0 * 0x10) = lines;");
        assert!(children(&stored).is_empty());
    }
}
