//! held_symbol_store_pointer.py: two stores around one symbol written through a pointer that holds its address.
//! `held_stores` answers `None` (keep the Python) when an offset is a decimal with a leading zero (`int(x, 0)` raises).
use super::csource::{blank, find, splitlines, strip, sub};
use super::{cs, escape, rx};
use crate::pyre::Regex;

const FAMILY: &str = "held_symbol_store_pointer";
const LIMIT: usize = 6;
const VALUE: &str = r"[\w]+|-\s*[\w]+";
type S = Vec<char>;

/// `held_stores` result: `(symbol, (type at offset 0, [(offset, type)] ascending))`, symbols in first-store order.
pub type Held = Vec<(S, (&'static str, Vec<(i128, &'static str)>))>;

fn ty(op: &[char]) -> &'static str {
    match op.iter().collect::<String>().as_str() {
        "sb" => "u8",
        "sh" => "s16",
        _ => "s32",
    }
}

/// Python `int(text, 0)` for `-?(0x[0-9A-Fa-f]+|\d+)`; `None` where Python raises (leading zeros) or we overflow.
fn int0(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    let (neg, body) = match s.strip_prefix('-') { Some(b) => (true, b), None => (false, s.as_str()) };
    let v = if let Some(h) = body.strip_prefix("0x") {
        if h.len() > 30 { return None; }
        i128::from_str_radix(h, 16).ok()?
    } else {
        if body.len() > 30 || !body.chars().all(|c| c.is_ascii_digit()) { return None; }
        if body.len() > 1 && body.starts_with('0') && body.chars().any(|c| c != '0') { return None; }
        body.parse::<i128>().ok()?
    };
    Some(if neg { -v } else { v })
}

/// `held_stores(asm)`.
pub fn held_stores(asm: &[char]) -> Option<Held> {
    let comment = rx(&[&cs(r"/\*.*?\*/")], 0);
    let made = rx(&[&cs(r"addiu\s+(\$\w+)\s*,\s*\$\w+\s*,\s*%lo\(\s*([A-Za-z_]\w*)\s*\)")], 0);
    let store = rx(&[&cs(r"(sb|sh|sw)\s+\$\w+\s*,\s*(-?(?:0x[0-9A-Fa-f]+|\d+))?\((\$\w+)\)")], 0);
    let written = rx(&[&cs(r"(?!s[bhw]\b|b|j)[a-z][\w.]*\s+(\$\w+)\s*,")], 0);
    let mut held: Vec<(S, S)> = vec![];
    let mut found: Vec<(S, Vec<(i128, &'static str)>)> = vec![];
    for line in splitlines(asm) {
        let text0 = sub(&comment, line, &[]);
        let text = strip(&text0);
        if let Some(m) = made.match_at(text, 0) {
            let reg = text[m[2].unwrap()..m[3].unwrap()].to_vec();
            let sym = text[m[4].unwrap()..m[5].unwrap()].to_vec();
            held.retain(|h| h.0 != reg);
            held.push((reg, sym));
            continue;
        }
        if let Some(m) = store.match_at(text, 0) {
            let reg = &text[m[6].unwrap()..m[7].unwrap()];
            if let Some((_, sym)) = held.iter().find(|h| h.0 == reg) {
                let off = match (m[4], m[5]) { (Some(a), Some(b)) => int0(&text[a..b])?, _ => 0 };
                let t = ty(&text[m[2].unwrap()..m[3].unwrap()]);
                let i = match found.iter().position(|f| &f.0 == sym) {
                    Some(i) => i,
                    None => { found.push((sym.clone(), vec![])); found.len() - 1 }
                };
                match found[i].1.iter_mut().find(|o| o.0 == off) {
                    Some(o) => o.1 = t,
                    None => found[i].1.push((off, t)),
                }
            }
            continue;
        }
        if ["jal", "glabel", "."].iter().any(|p| super::csource::starts_at(text, 0, p)) {
            held.clear();
            continue;
        }
        if let Some(m) = written.match_at(text, 0) {
            let reg = &text[m[2].unwrap()..m[3].unwrap()];
            held.retain(|h| h.0 != reg);
        }
    }
    let mut out: Held = vec![];
    for (sym, offs) in found {
        let Some(first) = offs.iter().find(|o| o.0 == 0).map(|o| o.1) else { continue };
        if offs.len() < 2 { continue }
        let mut rest: Vec<(i128, &'static str)> = offs.into_iter().filter(|o| o.0 != 0).collect();
        out.push((sym, (first, rest)));
    }
    Some(out)
}

fn address(name: &[char]) -> Option<i128> {
    let s: String = name.iter().collect();
    let h = s.strip_prefix("D_").or_else(|| s.strip_prefix("lbl_"))?;
    if h.len() == 8 && h.chars().all(|c| c.is_ascii_hexdigit()) { i128::from_str_radix(h, 16).ok() } else { None }
}

fn hex8(n: i128) -> String {
    if n < 0 { format!("-{:07X}", -n) } else { format!("{:08X}", n) }
}

/// `_second(sym, offsets)`.
fn second(sym: &[char], offsets: &[i128]) -> S {
    let mut forms: Vec<String> = vec![];
    let esc: String = escape(sym).iter().collect();
    for &offset in offsets {
        let (sign, size) = if offset < 0 { ("-".to_string(), -offset) } else { (r"\+".to_string(), offset) };
        let number = format!("(?:0[xX]0*{:X}|0[xX]0*{:x}|{})", size, size, size);
        let k = forms.len();
        forms.push(format!(r"\*[()\s\w*]*?&\s*{esc}[()\s]*{sign}\s*{number}[()\s]*=\s*(?P<v{k}>{VALUE})\s*;"));
        let k = forms.len();
        match address(sym) {
            Some(base) => {
                let other = format!("(?:D|lbl)_(?i:{})", hex8(base + offset));
                forms.push(format!(r"{other}\s*=\s*(?P<v{k}>{VALUE})\s*;"));
            }
            None => forms.push(format!("(?!)(?P<v{k}>)")),
        }
    }
    cs(&forms.join("|"))
}

fn pointer(source: &[char]) -> Option<&'static str> {
    for name in ["p", "held", "held_ptr"] {
        let re = rx(&[&cs(r"\b"), &cs(name), &cs(r"\b")], 0);
        if re.search(source, 0).is_none() {
            return Some(name);
        }
    }
    None
}

fn finditer(re: &Regex, t: &[char], start: usize, end: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..end.min(t.len())];
    let (mut out, mut pos, mut adv) = (vec![], start, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        out.push(c);
    }
    out
}

/// `variants(source, name, asm='')`; `None` only when `held_stores` does.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(S, S)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let ptr = pointer(source);
    let mut sites: Vec<(usize, usize, S)> = vec![];
    let mut held = held_stores(asm)?;
    held.sort_by(|a, b| a.0.cmp(&b.0));
    for (sym, (first, rest)) in &held {
        let mut rest = rest.clone();
        rest.sort();
        let offsets: Vec<i128> = rest.iter().map(|r| r.0).collect();
        let pat = rx(&[&cs(r"(?<![\w.>&*\]])(?<!\* )"), &escape(sym), &cs(&format!(r"\s*=\s*(?P<first>{VALUE})\s*;\s*(?:")), &second(sym, &offsets), &cs(")")], 0);
        let gi = |n: &str| pat.names[n];
        for hit in finditer(&pat, &clean, span.0, span.1) {
            let before = strip(&clean[..hit[0].unwrap()]);
            if !matches!(before.last(), Some(';' | '{' | '}' | ':')) { continue; }
            let index = (0..offsets.len() * 2).find(|i| hit[2 * gi(&format!("v{i}"))].is_some()).unwrap();
            let offset = offsets[index / 2];
            let step = if offset < 0 { format!("- {:#x}", -offset) } else { format!("+ {:#x}", offset) };
            let Some(p) = ptr else { return Some(vec![]) };
            let g = |n: usize| -> String { clean[hit[2 * n].unwrap()..hit[2 * n + 1].unwrap()].iter().collect() };
            let symstr: String = sym.iter().collect();
            let rest_ty = rest.iter().find(|r| r.0 == offset).unwrap().1;
            let block = format!(
                "{{ u8 *{p}; do {{ {p} = (u8 *) &{symstr}; }} while (0); *({first} *) {p} = {}; *({rest_ty} *) ({p} {step}) = {}; }}",
                g(gi("first")), g(gi(&format!("v{index}")))
            );
            sites.push((hit[0].unwrap(), hit[1].unwrap(), cs(&block)));
        }
    }
    let mut groups: Vec<Vec<&(usize, usize, S)>> = vec![];
    if sites.len() > 1 { groups.push(sites.iter().collect()); }
    for s in &sites { groups.push(vec![s]); }
    let mut out = vec![];
    for group in groups.into_iter().take(LIMIT) {
        let mut child = source.to_vec();
        let mut g = group;
        g.sort();
        for (start, end, text) in g.into_iter().rev() {
            let mut n = child[..*start].to_vec();
            n.extend_from_slice(text);
            n.extend_from_slice(&child[*end..]);
            child = n;
        }
        out.push((cs(FAMILY), child));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "held_symbol_store_pointer.held_stores" => {
            let Some(h) = held_stores(&text(a[0])) else { return Some("ni".into()) };
            // a dict {symbol: (width, {offset: width})}: pairs [key, value]; the offsets dict is a list of pairs too
            Some(list(&h, |(sym, (first, rest))| {
                let r = list(rest, |(o, t)| format!("[{o},{}]", s(&cs(t))));
                format!("[{},({},{})]", s(sym), s(&cs(first)), r)
            }))
        }
        "held_symbol_store_pointer.variants" => {
            let asm = a.get(2).map_or(vec![], |x| text(x));
            let Some(v) = variants(&text(a[0]), &text(a[1]), &asm) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
