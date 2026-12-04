//! symbol_record_loop.py: fields of a global record array written through their own symbols and a hand-stepped byte
//! offset, as `table[i].field`.
use super::csource::{blank, find, strip, sub};
use super::identical_arm_collapse_repairs;
use super::pattern_repairs::{close, finditer, re, re_m};
use super::scaffold_strip::unfence;
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Hit = Vec<Option<usize>>;
const FAMILY: &str = "symbol_record_loop";
const DIFFERENCE: &str = "symbol_difference";
const LOWS: [i128; 4] = [0, 16, 8, 4];
const BYTES: &str = r"(?:char|u8|s8|unsigned\s+char|signed\s+char)";
const NAMED: &str = r"(?:D|func)_[0-9A-Fa-f]{8}";
const IDENT: &str = r"[A-Za-z_]\w*";

/// A Python exception (`int(text, 0)` refusing a literal, a missing function): the whole call is `ni`.
type R<T> = Result<T, ()>;

fn size_of(kind: &str) -> Option<i128> {
    Some(match kind {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" | "float" => 4,
        _ => return None,
    })
}

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn gt(t: &[char], m: &Hit, k: usize) -> Option<Text> {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(t[a..b].to_vec()),
        _ => None,
    }
}

/// `int(text, 0)`; `Err` where Python raises (leading zeros, non-ASCII digits).
fn int0(text: &[char]) -> R<i128> {
    if text.len() > 1 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X') {
        let mut v: i128 = 0;
        for c in &text[2..] {
            v = v.checked_mul(16).and_then(|x| x.checked_add(c.to_digit(16)? as i128)).ok_or(())?;
        }
        return Ok(v);
    }
    if !text.iter().all(|c| c.is_ascii_digit()) {
        return Err(());
    }
    if text.len() > 1 && text[0] == '0' {
        return if text.iter().all(|&c| c == '0') { Ok(0) } else { Err(()) };
    }
    txt(text).parse::<i128>().map_err(|_| ())
}

fn hex16(text: &[char]) -> R<i128> {
    i128::from_str_radix(&txt(text), 16).map_err(|_| ())
}

fn byte_arrays(clean: &[char]) -> Vec<Text> {
    let r = re(&format!(r"\bextern\s+{BYTES}\s+({NAMED})\s*\[\s*\]\s*;"));
    let mut out: Vec<Text> = vec![];
    for m in finditer(&r, clean, 0, clean.len()) {
        let s = gt(clean, &m, 1).unwrap();
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// `_body_span`: (clean, start of the function, `{`, past the `}`).
fn body_span(source: &[char], name: &[char]) -> Option<(Text, usize, usize, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}')?;
    if end == 0 {
        return None;
    }
    Some((clean, span.0, opening, end))
}

fn find_from(clean: &[char], ch: char, from: usize) -> Option<usize> {
    (from..clean.len()).find(|&i| clean[i] == ch)
}

/// `_loop_at`: (head, open, close) of the innermost braced loop around `at`.
fn loop_at(clean: &[char], at: usize, start: usize, end: usize) -> Option<(usize, usize, usize)> {
    let mut best: Option<(usize, usize, usize)> = None;
    let region = &clean[start..end];
    for m in finditer(&re(r"\b(for|while|do)\b"), region, 0, region.len()) {
        let head = start + m[0].unwrap();
        let kw = gt(region, &m, 1).unwrap();
        let body;
        if kw == ['d', 'o'] {
            let Some(b) = find_from(clean, '{', head) else { continue };
            if !strip(&clean[head + 2..b]).is_empty() {
                continue;
            }
            body = b;
        } else {
            let Some(paren) = find_from(clean, '(', head) else { continue };
            let Some(stop) = close(clean, paren, '(', ')') else { continue };
            if stop == 0 {
                continue;
            }
            let mut b = stop;
            while b < end && py_isspace(clean[b]) {
                b += 1;
            }
            if b >= end || clean[b] != '{' {
                continue;
            }
            body = b;
        }
        let Some(tail) = close(clean, body, '{', '}') else { continue };
        if tail != 0 && body < at && at < tail && best.map_or(true, |b| body > b.1) {
            best = Some((head, body, tail));
        }
    }
    best
}

const STEP: &str = r"(?:\+\+\s*([A-Za-z_]\w*)|([A-Za-z_]\w*)\s*(?:\+\+|\+=\s*1[uU]?(?!\w)))";

/// `_counter`: started at 0 before the body and stepped by one in the header or the body.
fn counter(clean: &[char], head: usize, body: usize, tail: usize, opening: usize) -> Option<Text> {
    let mut found: Vec<Text> = vec![];
    if clean[head..(head + 3).min(clean.len())] == ['f', 'o', 'r'] {
        let paren = find_from(clean, '(', head).map_or(-1, |p| p as isize);
        let inner = &clean[(paren + 1) as usize..body];
        let upto = inner.iter().rposition(|&c| c == ')').map_or(inner, |p| &inner[..p]);
        let parts: Vec<&[char]> = upto.split(|&c| c == ';').collect();
        if parts.len() == 3 {
            let r = re(&format!(r"\s*{STEP}\s*\Z"));
            if let Some(m) = r.match_at(parts[2], 0) {
                found.push(gt(parts[2], &m, 1).or_else(|| gt(parts[2], &m, 2)).unwrap());
            }
        }
    }
    let region = &clean[body..tail];
    let r = re_m(&format!(r"^[ \t]*{STEP}\s*;"));
    for m in finditer(&r, region, 0, region.len()) {
        found.push(gt(region, &m, 1).or_else(|| gt(region, &m, 2)).unwrap());
    }
    for name in found {
        let r = re(&format!(r"(?<![\w.>]){}\s*=\s*0[uU]?\s*[;,)]", txt(&name)));
        if r.search(&clean[opening..body], 0).is_some() {
            return Some(name);
        }
    }
    None
}

struct Offset {
    size: i128,
    counter: Text,
    reads: Vec<(usize, usize, Text, String)>,
    edits: Vec<(usize, usize, Text)>,
    fields: Vec<(i128, (Text, String))>,
}

fn offsets(source: &[char], name: &[char]) -> R<Vec<Offset>> {
    let mut out = vec![];
    let Some((clean, _, opening, end)) = body_span(source, name) else { return Ok(out) };
    let arrays = byte_arrays(&clean);
    let region = &clean[opening..end];
    let step_re = re(&format!(r"(?<![\w.>])({IDENT})\s*\+=\s*(0[xX][0-9A-Fa-f]+|\d+)\s*;"));
    for step in finditer(&step_re, region, 0, region.len()) {
        let off = gt(region, &step, 1).unwrap();
        let size = int0(&gt(region, &step, 2).unwrap())?;
        let at = opening + step[0].unwrap();
        let Some((head, body, tail)) = loop_at(&clean, at, opening, end) else { continue };
        if size < 2 {
            continue;
        }
        let o = txt(&off);
        let access = re(&format!(
            r"\*\s*\(\s*\(\s*(\w+)\s*\*\s*\)\s*\(\s*({NAMED})\s*\+\s*{o}\s*\)\s*\)|\*\s*\(\s*(\w+)\s*\*\s*\)\s*\(\s*({NAMED})\s*\+\s*{o}\s*\)"
        ));
        let mut reads: Vec<(usize, usize, Text, String)> = vec![];
        for m in finditer(&access, region, 0, region.len()) {
            let sym = gt(region, &m, 2).or_else(|| gt(region, &m, 4)).unwrap();
            let kind = gt(region, &m, 1).or_else(|| gt(region, &m, 3)).unwrap();
            reads.push((opening + m[0].unwrap(), opening + m[1].unwrap(), sym, txt(&kind)));
        }
        if reads.is_empty()
            || reads.iter().any(|(a, _, sym, kind)| !(body < *a && *a < tail) || !arrays.contains(sym) || size_of(kind).is_none())
        {
            continue;
        }
        let uses = finditer(&re(&format!(r"(?<![\w.>]){o}\b")), region, 0, region.len());
        let decl = finditer(&re_m(&format!(r"^[ \t]*[A-Za-z_]\w*[ \t]+{o}[ \t]*;[ \t]*\n?")), region, 0, region.len());
        let pre = &clean[opening..body];
        let init = finditer(&re_m(&format!(r"(?<![\w.>]){o}[ \t]*=[ \t]*0[ \t]*;[ \t]*\n?")), pre, 0, pre.len());
        if init.len() != 1 || decl.len() != 1 || uses.len() != reads.len() + 3 {
            continue;
        }
        let Some(cnt) = counter(&clean, head, body, tail, opening) else { continue };
        if cnt == off {
            continue;
        }
        let mut fields: Vec<(i128, Vec<(Text, String)>)> = vec![];
        for (_, _, sym, kind) in &reads {
            let tail_hex = &sym[sym.iter().rposition(|&c| c == '_').unwrap() + 1..];
            let addr = hex16(tail_hex)?;
            let entry = (sym.clone(), kind.clone());
            match fields.iter_mut().find(|(a, _)| *a == addr) {
                Some(slot) => {
                    if !slot.1.contains(&entry) {
                        slot.1.push(entry)
                    }
                }
                None => fields.push((addr, vec![entry])),
            }
        }
        if fields.iter().any(|(_, found)| {
            let mut kinds: Vec<&String> = found.iter().map(|(_, k)| k).collect();
            kinds.sort();
            kinds.dedup();
            kinds.len() != 1
        }) {
            continue;
        }
        let edits = vec![
            (at, opening + step[1].unwrap(), vec![]),
            (opening + init[0][0].unwrap(), opening + init[0][1].unwrap(), vec![]),
            (opening + decl[0][0].unwrap(), opening + decl[0][1].unwrap(), vec![]),
        ];
        out.push(Offset {
            size,
            counter: cnt,
            reads,
            edits,
            fields: fields.into_iter().map(|(a, mut f)| (a, f.remove(0))).collect(),
        });
    }
    Ok(out)
}

fn apply_desc(source: &[char], edits: &mut Vec<(usize, usize, Text)>) -> Text {
    edits.sort();
    edits.reverse();
    let mut text = source.to_vec();
    for (a, b, new) in edits.iter() {
        let mut t = text[..*a].to_vec();
        t.extend_from_slice(new);
        t.extend_from_slice(&text[*b..]);
        text = t;
    }
    text
}

fn hex_pad8(v: i128) -> String {
    if v < 0 { format!("-{:07X}", -v) } else { format!("{:08X}", v) }
}

/// `_records`: the function with every stepped offset written as a record array, or `None`.
fn records(source: &[char], name: &[char], low: i128) -> R<Option<Text>> {
    let found = offsets(source, name)?;
    if found.is_empty() {
        return Ok(None);
    }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut typedefs: Vec<(String, String)> = vec![];
    let mut moved = false;
    for item in &found {
        let lowest = item.fields.iter().map(|(a, _)| *a).min().unwrap();
        let back = if item.fields.len() > 1 { low } else { 0 };
        let base = lowest - back;
        let mut layout: Vec<(i128, String)> = item.fields.iter().map(|(a, (_, k))| (a - base, k.clone())).collect();
        layout.sort();
        let size = item.size;
        let sz = |t: &str| size_of(t).unwrap();
        if layout.iter().any(|(o, t)| o % sz(t) != 0 || o + sz(t) > size) || size % layout.iter().map(|(_, t)| sz(t)).max().unwrap() != 0 {
            return Ok(None);
        }
        let first_sym = &item.fields.iter().find(|(a, _)| *a == lowest).unwrap().1 .0;
        let prefix = txt(&first_sym[..first_sym.iter().position(|&c| c == '_').unwrap()]);
        let symbol = format!("{prefix}_{}", hex_pad8(base));
        let record = format!("Rec_{symbol}");
        if re(&format!(r"\b{record}\b")).search(source, 0).is_some() {
            return Ok(None);
        }
        let mut members: Vec<String> = vec![];
        let mut cursor: i128 = 0;
        for (o, t) in &layout {
            if *o < cursor {
                return Ok(None);
            }
            if *o > cursor {
                members.push(format!("char pad_{:X}[{}];", cursor, o - cursor));
            }
            members.push(format!("{t} x_{o:X};"));
            cursor = o + sz(t);
        }
        if cursor < size {
            members.push(format!("char pad_{:X}[{}];", cursor, size - cursor));
        }
        moved = moved || back > 0;
        typedefs.push((symbol.clone(), format!("typedef struct {{ {} }} {record};\nextern {record} {symbol}[];\n", members.join(" "))));
        edits.extend(item.edits.iter().cloned());
        for (a, b, sym, _) in &item.reads {
            let addr = hex16(&sym[sym.iter().rposition(|&c| c == '_').unwrap() + 1..])?;
            edits.push((*a, *b, cs(&format!("{symbol}[{}].x_{:X}", txt(&item.counter), addr - base))));
        }
    }
    if low != 0 && !moved {
        return Ok(None);
    }
    let mut text = apply_desc(source, &mut edits);
    for (symbol, typedef) in typedefs {
        let declared = re_m(&format!(r"^[ \t]*extern\s+{BYTES}\s+{symbol}\s*\[\s*\]\s*;[ \t]*\n"));
        let clean = blank(&text);
        let uses = finditer(&re(&format!(r"\b{symbol}\b")), &clean, 0, clean.len()).len();
        let m = declared.search(&clean, 0);
        let own = finditer(&re(&format!(r"\b{symbol}\s*\[\s*{IDENT}\s*\]\s*\.")), &clean, 0, clean.len()).len();
        if let Some(m) = &m {
            if uses == 1 + own {
                let mut t = text[..m[0].unwrap()].to_vec();
                t.extend(typedef.chars());
                t.extend_from_slice(&text[m[1].unwrap()..]);
                text = t;
                continue;
            }
        }
        if m.is_some() || re(&format!(r"\bextern\b[^;\n]*\b{symbol}\b")).search(&clean, 0).is_some() {
            return Ok(None);
        }
        let span = find(&text, name).ok_or(())?;
        let mut t = text[..span.0].to_vec();
        t.extend(typedef.chars());
        t.extend_from_slice(&text[span.0..]);
        text = t;
    }
    Ok(Some(text))
}

/// `_difference`: `(T) (f + N) - (T) f` over a byte array `f` written with the symbol at `f + N`.
fn difference(source: &[char], name: &[char]) -> R<Option<Text>> {
    let Some((clean, start, opening, end)) = body_span(source, name) else { return Ok(None) };
    let arrays = byte_arrays(&clean);
    let cast = r"\(\s*\w+(?:\s*\*)?\s*\)";
    let pattern = re(&format!(
        r"\(\s*({cast})\s*\(\s*({NAMED})\s*\+\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*\)\s*-\s*\(\s*({cast})\s*\2\s*\)"
    ));
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut added: Vec<String> = vec![];
    for m in finditer(&pattern, &clean, opening, end) {
        let sym = gt(&clean, &m, 2).unwrap();
        if !arrays.contains(&sym) {
            continue;
        }
        let us = sym.iter().position(|&c| c == '_').unwrap();
        let prefix = txt(&sym[..us]);
        let address = hex16(&sym[us + 1..])?;
        let n = int0(&gt(&clean, &m, 3).unwrap())?;
        let other = format!("{prefix}_{}", hex_pad8(address + n));
        let (c1, c2) = (txt(&gt(&clean, &m, 1).unwrap()), txt(&gt(&clean, &m, 4).unwrap()));
        edits.push((m[0].unwrap(), m[1].unwrap(), cs(&format!("({c1} {other}) - ({c2} {})", txt(&sym)))));
        if !arrays.contains(&cs(&other)) && !added.contains(&other) {
            added.push(other);
        }
    }
    if edits.is_empty() {
        return Ok(None);
    }
    let mut text = source.to_vec();
    for (a, b, new) in edits.iter().rev() {
        let mut t = text[..*a].to_vec();
        t.extend_from_slice(new);
        t.extend_from_slice(&text[*b..]);
        text = t;
    }
    if !added.is_empty() {
        let mut t = text[..start].to_vec();
        for other in &added {
            t.extend(format!("extern char {other}[];\n").chars());
        }
        t.extend_from_slice(&text[start..]);
        text = t;
    }
    Ok(Some(text))
}

/// `_inline_difference`: a local set once to a difference of two symbols and read once, written at its use.
fn inline_difference(source: &[char], name: &[char]) -> Option<Text> {
    let (clean, _, opening, end) = body_span(source, name)?;
    let value = format!(r"\(\s*\(\s*\w+\s*\)\s*{NAMED}\s*\)\s*-\s*\(\s*\(\s*\w+\s*\)\s*{NAMED}\s*\)");
    let r = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({value})\s*;[ \t]*\n"));
    let head = &clean[..end];
    for m in finditer(&r, head, 0, head.len()) {
        if m[0].unwrap() < opening {
            continue;
        }
        let local = gt(head, &m, 1).unwrap();
        let l = txt(&local);
        let region = &clean[opening..end];
        let uses = finditer(&re(&format!(r"(?<![\w.>]){l}\b")), region, 0, region.len());
        let decl = re_m(&format!(r"^[ \t]*[A-Za-z_]\w*[ \t]+{l}[ \t]*;[ \t]*\n")).search(region, 0);
        let Some(decl) = decl else { continue };
        if uses.len() != 3 {
            continue;
        }
        let use_ = opening + uses[2][0].unwrap();
        let mut edits: Vec<(usize, usize, Text)> = vec![
            (use_, use_ + local.len(), source[m[4].unwrap()..m[5].unwrap()].to_vec()),
            (m[0].unwrap(), m[1].unwrap(), vec![]),
            (opening + decl[0].unwrap(), opening + decl[1].unwrap(), vec![]),
        ];
        return Some(apply_desc(source, &mut edits));
    }
    None
}

/// `_tidied`: fences opened, empty `if (1) { }` dropped and identical arms written once.
fn tidied(source: &[char], name: &[char]) -> Text {
    let text = unfence(source, name).filter(|t| !t.is_empty()).unwrap_or_else(|| source.to_vec());
    let r = re_m(r"^[ \t]*if\s*\(\s*1\s*\)\s*\{\s*\}[ \t]*\n");
    let text = sub(&r, &text, &[]);
    let collapsed = identical_arm_collapse_repairs::variants(&text, name, true);
    match collapsed.last() {
        Some((_, t)) => t.clone(),
        None => text,
    }
}

fn with_difference(text: &[char], name: &[char]) -> R<Option<Text>> {
    let Some(other) = difference(text, name)?.filter(|t| !t.is_empty()) else { return Ok(None) };
    Ok(Some(inline_difference(&other, name).filter(|t| !t.is_empty()).unwrap_or(other)))
}

fn offer(out: &mut Vec<(String, Text)>, seen: &mut Vec<Text>, family: &str, text: Option<Text>) {
    if let Some(t) = text {
        if !t.is_empty() && !seen.contains(&t) {
            seen.push(t.clone());
            out.push((family.to_string(), t));
        }
    }
}

fn run(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = body_span(source, name) else { return Ok(vec![]) };
    if byte_arrays(&part.0).is_empty() {
        return Ok(vec![]);
    }
    let mut out = vec![];
    let mut seen = vec![source.to_vec()];
    let tidy = tidied(source, name);
    let both = with_difference(&tidy, name)?;
    for low in LOWS {
        let r = match &both {
            Some(b) if !b.is_empty() => records(b, name, low)?,
            _ => None,
        };
        offer(&mut out, &mut seen, FAMILY, r);
    }
    for low in LOWS {
        offer(&mut out, &mut seen, FAMILY, records(&tidy, name, low)?);
        offer(&mut out, &mut seen, FAMILY, records(source, name, low)?);
    }
    offer(&mut out, &mut seen, DIFFERENCE, with_difference(source, name)?);
    offer(&mut out, &mut seen, DIFFERENCE, both);
    Ok(out)
}

/// `variants(source, name, header='')`; `None` is `ni` (Python raises).
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_record_loop.variants" => {
            let ffi = a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"));
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            let header = a.get(2).map(|x| text(x)).unwrap_or_default();
            let v = variants(&text(a[0]), &text(a[1]), &header)?;
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
