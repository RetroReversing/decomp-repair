//! opaque_symbol_base.py: a run of byte stores around one symbol rewritten through a base pointer cse cannot fold back.
//! `variants` answers `ni` (keep the Python) when a store's index is a decimal with leading zeros (`int('-010', 0)` raises).
use super::csource::{blank, find, strip};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "opaque_symbol_base";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?\s*(?:0[xX][0-9a-fA-F]+|\d+)";
const BYTE: &str = r"(?:u8|s8|char|unsigned\s+char|signed\s+char)";
const MINIMUM: usize = 4;
const CARRIERS: usize = 3;

fn re(s: &str, flags: u32) -> Regex {
    rx(&[&cs(s)], flags)
}

/// Every match of `re` in `t[..end]` starting the search at `pos` (`pattern.finditer(t, pos, end)`).
fn finditer(re: &Regex, t: &[char], pos: usize, end: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..end.min(t.len())];
    let (mut out, mut at, mut adv) = (vec![], pos, false);
    while let Some(c) = re.search_from(t, at, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        at = e;
        out.push(c);
    }
    out
}

fn has(re: &Regex, t: &[char]) -> bool {
    re.search(t, 0).is_some()
}

/// `int(re.sub(r'\s+', '', text), 0)`; `None` where Python raises (leading zeros) or the value is beyond i128.
fn number(text: &[char]) -> Option<i128> {
    let t: String = text.iter().filter(|&&c| !py_isspace(c)).collect();
    let (neg, body) = match t.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, t.as_str()),
    };
    let v = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).ok()?
    } else {
        if body.len() > 1 && body.starts_with('0') && body.chars().any(|c| c != '0') {
            return None;
        }
        body.parse::<i128>().ok()?
    };
    Some(if neg { -v } else { v })
}

fn shows_a_base(asm: &[char], symbol: &[char]) -> bool {
    let mut p = cs(r"addiu\s+(\$\w+),\s*\1,\s*%lo\(");
    p.extend(escape(symbol));
    p.extend(cs(r"\)"));
    let base = rx(&[&p], 0);
    for m in base.find_all(asm) {
        let register = escape(&asm[m[2].unwrap()..m[3].unwrap()]);
        let after = &asm[m[1].unwrap()..];
        let mut q = cs(r"\bsb\s+\$\w+,\s*-?(?:0x)?[0-9a-fA-F]+\(");
        q.extend(register);
        q.extend(cs(r"\)"));
        if rx(&[&q], 0).find_all(after).len() >= 3 {
            return true;
        }
    }
    false
}

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT, 0).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

struct Store {
    begin: usize,
    stop: usize,
    k: i128,
    value: Text,
}

/// `variants(source, name, asm)`: [(family, child)].
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let clean = blank(source);
    let (start, end) = match find(source, name) {
        Some(s) => s,
        None => return Some(vec![]),
    };
    let flags = re(r"\b(?:volatile|asm|__asm__)\b", 0);
    if has(&flags, &clean[start.min(clean.len())..end.min(clean.len())]) {
        return Some(vec![]);
    }
    let opening = match (start..end.min(clean.len())).find(|&i| clean[i] == '{') {
        Some(o) => o,
        None => return Some(vec![]),
    };
    let field = re(&format!(r"M2C_FIELD\s*\(\s*&\s*(?P<sym>{IDENT})\s*,\s*(?P<type>{BYTE})\s*\*\s*,\s*\(?\s*(?P<k>{NUMBER})\s*\)?\s*\)\s*=(?!=)\s*(?P<value>[^;{{}}]*);"), 0);
    let cast = re(&format!(r"\(\s*\*\s*\(\s*(?P<type>{BYTE})\s*\*\s*\)\s*\(\s*\(\s*{BYTE}\s*\*\s*\)\s*&\s*(?P<sym>{IDENT})\s*\+\s*\(?\s*(?P<k>{NUMBER})\s*\)?\s*\)\s*\)\s*=(?!=)\s*(?P<value>[^;{{}}]*);"), 0);
    let call = re(r"\w\s*\(|\+\+|--", 0);
    // (symbol group, type group, k group, value group)
    let mut groups: Vec<(Text, Vec<Store>)> = vec![];
    for (pattern, sg, kg, vg) in [(&field, 1, 3, 4), (&cast, 2, 3, 4)] {
        for m in finditer(pattern, &clean, opening, end) {
            let g = |n: usize| &clean[m[2 * n].unwrap()..m[2 * n + 1].unwrap()];
            let before = &clean[opening..m[0].unwrap()];
            let before_end = before.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1);
            let last = if before_end == 0 { None } else { Some(before[before_end - 1]) };
            if !matches!(last, Some('{') | Some(';') | Some('}')) || has(&call, g(vg)) {
                continue;
            }
            let k = number(g(kg))?;
            let store = Store { begin: m[0].unwrap(), stop: m[1].unwrap(), k, value: strip(g(vg)).to_vec() };
            let sym = g(sg).to_vec();
            match groups.iter_mut().find(|x| x.0 == sym) {
                Some(x) => x.1.push(store),
                None => groups.push((sym, vec![store])),
            }
        }
    }
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    if groups.is_empty() || groups[0].1.len() < MINIMUM {
        return Some(vec![]);
    }
    let (symbol, mut stores) = groups.swap_remove(0);
    if asm.is_empty() || !shows_a_base(asm, &symbol) {
        return Some(vec![]);
    }
    if stores.iter().map(|s| s.k).collect::<BTreeSet<_>>().len() < 3 {
        return Some(vec![]);
    }
    let taken = idents(&clean);
    let extern_byte = re(&format!(r"^[ \t]*extern\s+(?P<type>{BYTE})\s+(?P<name>{IDENT})\s*;"), crate::pyre::MULTILINE);
    let mut carriers: Vec<(Text, Text)> = vec![];
    for m in extern_byte.find_all(&clean) {
        let nm = clean[m[4].unwrap()..m[5].unwrap()].to_vec();
        if nm != symbol {
            carriers.push((clean[m[2].unwrap()..m[3].unwrap()].to_vec(), nm));
        }
    }
    let used = idents(&clean[opening..end.min(clean.len())]);
    carriers.sort_by_key(|c| used.contains(&c.1));
    let mut local = cs("base");
    while taken.contains(&local) {
        local.push('_');
    }
    // sorted(stores, reverse=True): begins are distinct
    stores.sort_by(|a, b| b.begin.cmp(&a.begin));
    let u8kind = re(r"u8|unsigned\s+char", 0);
    let mut result = vec![];
    for (kind, carrier) in carriers.iter().take(CARRIERS) {
        let mut text = source.to_vec();
        for s in &stores {
            let mut t = text[..s.begin].to_vec();
            t.extend(local.iter());
            t.extend(cs(&format!("[{}] = ", s.k)));
            t.extend(s.value.iter());
            t.push(';');
            t.extend_from_slice(&text[s.stop..]);
            text = t;
        }
        let plain = matches!(u8kind.match_at(kind, 0), Some(c) if c[1] == Some(kind.len()));
        let mut read = vec![];
        if !plain {
            read.extend(cs("(u8)"));
        }
        read.extend(carrier.iter());
        let brace = (start..text.len()).find(|&i| text[i] == '{').map_or(0, |b| b + 1);
        let mut declare = cs("\n    u8 *");
        declare.extend(local.iter());
        declare.extend(cs(" = (u8 *)&"));
        declare.extend(symbol.iter());
        declare.extend(cs(" + ("));
        declare.extend(read);
        declare.extend(cs(" >> 8);"));
        let mut out = text[..brace].to_vec();
        out.extend(declare);
        out.extend_from_slice(&text[brace..]);
        result.push((cs(FAMILY), out));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "opaque_symbol_base.variants" => {
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
