//! offset_cursor_indexed_loop.py: a do/while that walks a global table by a byte-offset cursor, written as the counter indexing it.
//! Domain: a numeric literal with a nonzero leading zero (Python's `int(text, 0)` raises) or one beyond 2^100 in a shift
//! answers `ni` (keep the Python); other literals are exact up to 2^100 (larger ones saturate, which only matters for a
//! comparison between two such absurd literals).
use super::csource::{blank, find, rfind_char, strip};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY_DO: &str = "offset_cursor_indexed_do";
const FAMILY_FOR: &str = "offset_cursor_indexed_for";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][\da-fA-F]+|\d+)";
const TYPE: &str = r"(?:(?:unsigned|signed|const|volatile)\s+)*(?:double|short|float|char|s16|u16|s32|u32|int|f32|s64|u64|f64|s8|u8)";
const BYTE: &str = r"(?:u8|s8|char)";
const MAX_SETUP: usize = 4;
const BIG: i128 = 1 << 100;

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn width(t: &str) -> usize {
    match t {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" | "float" => 4,
        _ => 8,
    }
}

/// `int(text, 0)` for a `NUM` match: `Err` when Python raises.
fn parse_int(t: &[char]) -> Result<i128, ()> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        let mut v: i128 = 0;
        for c in h.chars() {
            v = (v.saturating_mul(16)).saturating_add(c.to_digit(16).ok_or(())? as i128).min(BIG);
        }
        return Ok(v);
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return Err(());
    }
    let mut v: i128 = 0;
    for c in s.chars() {
        v = (v.saturating_mul(10)).saturating_add(c.to_digit(10).ok_or(())? as i128).min(BIG);
    }
    Ok(v)
}

/// `_number`: the value of `A`, `A * B` or `A << B` with literal parts (and parentheses).
fn number(text: &[char]) -> Result<Option<i128>, ()> {
    let text = strip(text);
    if text.first() == Some(&'(') && text.last() == Some(&')') {
        return number(&text[1..text.len() - 1]);
    }
    for op in ["<<", "*"] {
        let o = cs(op);
        if let Some(p) = (0..text.len()).find(|&i| text[i..].starts_with(&o)) {
            let (a, b) = (number(&text[..p])?, number(&text[p + o.len()..])?);
            let (Some(a), Some(b)) = (a, b) else { return Ok(None) };
            return Ok(Some(if op == "<<" {
                if b > 1000 { return Err(()); }
                if b >= 100 { BIG } else { a.saturating_mul(1i128 << b).min(BIG) }
            } else {
                a.saturating_mul(b).min(BIG)
            }));
        }
    }
    if rx(&[&cs(NUM), &cs(r"\Z")], 0).match_at(text, 0).is_some() {
        return parse_int(text).map(Some);
    }
    Ok(None)
}

fn read_re(cursor: &[char]) -> Regex {
    let one = |_n: u8| r"((?&)\s*)?(ID)".replace("ID", ID);
    let p = format!(
        r"\*\s*\(\s*({TYPE})\s*\*\s*\)\s*\(\s*(?:{{C}}\s*\+\s*{}|{}\s*\+\s*{{C}}|\(\s*{BYTE}\s*\*\s*\)\s*{}\s*\+\s*{{C}})\s*\)|M2C_FIELD\s*\(\s*(&\s*)?({ID})\s*,\s*({TYPE})\s*\*\s*,\s*{{C}}\s*\)",
        one(1), one(2), one(3)
    );
    let parts: Vec<&str> = p.split("{C}").collect();
    let mut v: Vec<Text> = vec![];
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            v.push(escape(cursor));
        }
        v.push(cs(part));
    }
    let refs: Vec<&[char]> = v.iter().map(|x| x.as_slice()).collect();
    rx(&refs, 0)
}

/// (type, table, has `&`) of a read match over `text`.
fn parts(text: &[char], m: &[Option<usize>]) -> (Text, Text, bool) {
    let g = |n: usize| m[2 * n].map(|a| &text[a..m[2 * n + 1].unwrap()]).filter(|s| !s.is_empty());
    for (amp, table) in [(2, 3), (4, 5), (6, 7), (8, 9)] {
        if let Some(t) = g(table) {
            let ty = g(1).or_else(|| g(10)).unwrap_or(&[]);
            let words: Vec<&[char]> = ty.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
            let joined = words.join(&' ');
            return (joined, t.to_vec(), g(amp).is_some());
        }
    }
    unreachable!()
}

type Setup = (Text, Text, usize, usize);

/// The assignment statements that end `text`, last first.
fn setups(text: &[char]) -> Vec<Setup> {
    let statement = rx(&[&cs(&format!(r"({ID})\s*=\s*([^;{{}}]+?)\s*;\Z"))], 0);
    let mut found = vec![];
    let mut end = {
        let mut e = text.len();
        while e > 0 && py_isspace(text[e - 1]) { e -= 1; }
        e
    };
    while found.len() < MAX_SETUP {
        let head = &text[..end];
        if head.last() != Some(&';') {
            break;
        }
        let last = head.len() - 1;
        let start = (rfind_char(head, ';', last).max(rfind_char(head, '{', last)).max(rfind_char(head, '}', last)) + 1) as usize;
        let piece = &head[start..];
        let st = strip(piece);
        if st.is_empty() {
            break;
        }
        let Some(h) = statement.match_at(st, 0) else { break };
        let lead = piece.iter().take_while(|&&c| py_isspace(c)).count();
        found.push((st[h[2].unwrap()..h[3].unwrap()].to_vec(), st[h[4].unwrap()..h[5].unwrap()].to_vec(), start + lead, end));
        end = start;
    }
    found
}

/// `variants(source, name)`; `None` for a literal Python's `int()` rejects (keep the Python).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let end = span.1.min(clean.len());
    let whole = &clean[span.0.min(end)..end];
    let looprx = rx(
        &[&cs(&format!(
            r"\bdo\s*\{{([^{{}}]*?)(\b({ID})\s*(?:\+=\s*1|\+\+)\s*;|\+\+\s*({ID})\s*;)\s*(\b({ID})\s*=\s*\(?\s*({ID})\s*(?:\*\s*({NUM})|<<\s*({NUM}))\s*\)?\s*;)\s*\}}\s*while\s*\(\s*(?:\(\s*(?:u32|s32|int|unsigned\s+int)\s*\)\s*)?({ID})\s*<\s*({NUM})\s*[uU]?\s*\)\s*;"
        ))],
        0,
    );
    // group numbers: body 1, step 2, count 3, count2 4, set 5, cursor 6, again 7, mul 8, shift 9, test 10, bound 11
    let ct = &clean[..end];
    let (mut pos, mut adv) = (span.0, false);
    while let Some(hit) = looprx.search_from(ct, pos, adv) {
        adv = hit[0] == hit[1];
        pos = hit[1].unwrap();
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let gr = |n: usize| -> Option<&[char]> { hit[2 * n].map(|a| &ct[a..hit[2 * n + 1].unwrap()]) };
        let count = gr(3).or(gr(4)).unwrap().to_vec();
        let cursor = gr(6).unwrap().to_vec();
        if Some(&count[..]) != gr(10) || Some(&count[..]) != gr(7) || cursor == count {
            continue;
        }
        let size: i128 = if let Some(m) = gr(8) {
            parse_int(m).ok()?
        } else {
            let sh = parse_int(gr(9).unwrap()).ok()?;
            if sh > 1000 { return None; }
            if sh > 3 { 99 } else { 1 << sh }
        };
        let bound = parse_int(gr(11).unwrap()).ok()?;
        let (bs, be) = (hit[2].unwrap(), hit[3].unwrap());
        let body = &clean[bs..be];
        if ![1, 2, 4, 8].contains(&size) || rx(&[&cs(r"\b(?:continue|goto)\b|\{")], 0).search(body, 0).is_some() {
            continue;
        }
        let rr = read_re(&cursor);
        let body_text = &clean[..be];
        let mut reads = vec![];
        let (mut p2, mut a2) = (bs, false);
        while let Some(m) = rr.search_from(body_text, p2, a2) {
            a2 = m[0] == m[1];
            p2 = m[1].unwrap();
            reads.push(m);
        }
        let ec = escape(&cursor);
        let decl = rx(&[&cs(r"^[ \t]*(?:s32|u32|int|unsigned\s+int|s16|u16|s8|u8)\s+"), &ec, &cs(r"\s*;[ \t]*\n")], MULTILINE).search(whole, 0);
        let uses = rx(&[&cs(r"\b"), &ec, &cs(r"\b")], 0).find_all(whole).len() as i64 - decl.is_some() as i64;
        let read_parts: Vec<(Text, Text, bool)> = reads.iter().map(|m| parts(&clean, m)).collect();
        let widths_bad = read_parts.iter().any(|p| {
            let s: String = p.0.iter().collect();
            width(s.split(' ').last().unwrap()) as i128 != size
        });
        if reads.is_empty() || widths_bad || uses != reads.len() as i64 + 2 || rx(&[&cs(r"(?&)\s*"), &ec, &cs(r"\b")], 0).search(whole, 0).is_some() {
            continue;
        }
        let setups = setups(&clean[span.0..hs]);
        let mut by_name: Vec<(Text, Text)> = vec![];
        for (n, v, _, _) in &setups {
            if !by_name.iter().any(|(k, _)| k == n) {
                by_name.push((n.clone(), v.clone()));
            }
        }
        let lookup = |k: &Text| by_name.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        if by_name.len() != setups.len() || lookup(&count).is_none() || lookup(&cursor).is_none() {
            continue;
        }
        let Some(start) = number(&lookup(&count).unwrap()).ok()? else { continue };
        if start >= bound {
            continue;
        }
        if number(&lookup(&cursor).unwrap()).ok()? != Some(start.saturating_mul(size)) {
            continue;
        }
        let first = span.0 + setups.last().unwrap().2;
        if let Some(d) = &decl {
            if span.0 + d[1].unwrap() > first {
                continue;
            }
        }
        let mut text = source[bs..be].to_vec();
        for (m, (ty, table, amp)) in reads.iter().zip(&read_parts).rev() {
            let (a, b) = (m[0].unwrap() - bs, m[1].unwrap() - bs);
            let amps = cs(if *amp { "&" } else { "" });
            let rep = cat(&[&cs("(("), ty, &cs(" *)"), &amps, table, &cs(")["), &count, &cs("]")]);
            text = cat(&[&text[..a], &rep, &text[b..]]);
        }
        let mut before = source[..first].to_vec();
        if let Some(d) = &decl {
            before = cat(&[&source[..span.0 + d[0].unwrap()], &source[span.0 + d[1].unwrap()..first]]);
        }
        let pad_m = rx(&[&cs(r"[ \t]*$")], 0).search(&source[..hs], 0).unwrap();
        let pad = source[pad_m[0].unwrap()..pad_m[1].unwrap()].to_vec();
        let statements: Vec<(Text, Text)> =
            setups.iter().rev().filter(|s| s.0 != cursor).map(|s| (s.0.clone(), source[span.0 + s.2..span.0 + s.3].to_vec())).collect();
        let step = &source[hit[4].unwrap()..hit[5].unwrap()];
        let join = |skip: Option<&Text>| -> Text {
            let mut j = vec![];
            for (n, s) in &statements {
                if Some(n) != skip {
                    j.extend(cat(&[s, &cs("\n"), &pad]));
                }
            }
            j
        };
        let mut out: Vec<(Text, Text)> = vec![];
        let set_end = hit[11].unwrap();
        out.push((
            cs(FAMILY_DO),
            cat(&[&before, &join(None), &cs("do {"), &text, step, &source[set_end..he], &source[he..]]),
        ));
        if statements.last().unwrap().0 == count {
            let limit = &source[hit[22].unwrap()..hit[23].unwrap()];
            let trimmed = {
                let mut e = text.len();
                while e > 0 && py_isspace(text[e - 1]) { e -= 1; }
                &text[..e]
            };
            let lp = cat(&[&cs("for ("), &count, &cs(" = "), &lookup(&count).unwrap(), &cs("; "), &count, &cs(" < "), limit, &cs("; "), &count, &cs("++) {"), trimmed, &cs("\n"), &pad, &cs("}")]);
            out.push((cs(FAMILY_FOR), cat(&[&before, &join(Some(&count)), &lp, &source[he..]])));
        }
        return Some(out);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "offset_cursor_indexed_loop.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
