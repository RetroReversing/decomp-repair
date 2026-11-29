//! gbi_texture_load.py: m2c's texture loader on a returned cursor, written as libultra's composite `gDPLoadTextureBlock` macros.
//! `variants(source, name, header)` answers `None` (keep the Python) only where Python raises something its `try` does not catch
//! (an integer literal past 127 bits or with a non-ASCII digit, which `int(x, 0)` reads in its own way).
//! `_Unknown`, `IndexError` and `ValueError` (the exceptions the Python catches) are `Fail::Caught`.
use super::csource::{blank, sub_with};
use super::integer_repair_support::{view, View, IDENT};
use super::pattern_repairs::{close, finditer};
use super::wave3_m_util::{strip, sub};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL, IGNORECASE, MULTILINE};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

#[derive(Debug)]
enum Fail {
    Caught,
    Fatal,
}
type R<T> = Result<T, Fail>;

const FAMILY: &str = "gbi_texture_load";
const WIDE_FAMILY: &str = "gbi_texture_load_wide";
const CHAIN_FAMILY: &str = "gbi_texture_load_chain";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
const GFX: &str = "typedef union { struct { unsigned int w0; unsigned int w1; } words; long long force_align; } Gfx;";

fn pt(p: &str) -> String {
    p.replace("@I@", IDENT).replace("@N@", NUMBER)
}
fn rgf(p: &str, flags: u32) -> Regex {
    rx(&[&cs(&pt(p))], flags)
}
fn rg(p: &str) -> Regex {
    rgf(p, 0)
}
fn fm(p: &str, t: &[char]) -> Option<Caps> {
    rx(&[&cs("(?:"), &cs(&pt(p)), &cs(r")\Z")], 0).match_at(t, 0)
}
fn fm_s(p: &str, t: &[char]) -> Option<Caps> {
    rx(&[&cs("(?:"), &cs(&pt(p)), &cs(r")\Z")], DOTALL).match_at(t, 0)
}
fn has(t: &[char], p: &str) -> bool {
    rg(p).search(t, 0).is_some()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn txt(t: &[char]) -> String {
    t.iter().collect()
}
fn gr<'a>(t: &'a [char], c: &[Option<usize>], k: usize) -> &'a [char] {
    &t[c[2 * k].unwrap()..c[2 * k + 1].unwrap()]
}
fn gro<'a>(t: &'a [char], c: &[Option<usize>], k: usize) -> Option<&'a [char]> {
    match (c.get(2 * k).copied().flatten(), c.get(2 * k + 1).copied().flatten()) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}
fn match_in(r: &Regex, t: &[char], pos: usize, endpos: usize) -> Option<Caps> {
    r.match_at(&t[..endpos.min(t.len())], pos)
}
fn search_in(r: &Regex, t: &[char], pos: usize, endpos: usize) -> Option<Caps> {
    r.search(&t[..endpos.min(t.len())], pos)
}
fn startswith(t: &[char], p: &str) -> bool {
    t.len() >= p.chars().count() && t.iter().copied().zip(p.chars()).all(|(a, b)| a == b)
}
fn rstrip_chars(t: &[char], set: &str) -> Text {
    let mut e = t.len();
    while e > 0 && set.contains(t[e - 1]) {
        e -= 1;
    }
    t[..e].to_vec()
}
/// Python slicing `t[a:b]` with `usize` bounds clipped.
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let b = b.min(t.len());
    let a = a.min(b);
    &t[a..b]
}
fn apply(text: &[char], a: usize, b: usize, new: &[char]) -> Text {
    let mut out = text[..a.min(text.len())].to_vec();
    out.extend_from_slice(new);
    out.extend_from_slice(&text[b.min(text.len())..]);
    out
}
fn rfind_newline(t: &[char], end: usize) -> isize {
    t[..end.min(t.len())].iter().rposition(|&c| c == '\n').map_or(-1, |i| i as isize)
}
fn find_newline(t: &[char], from: usize) -> isize {
    (from..t.len()).find(|&i| t[i] == '\n').map_or(-1, |i| i as isize)
}
fn is_space_text(t: &[char]) -> bool {
    !t.is_empty() && t.iter().all(|&c| py_isspace(c))
}

/// `int(text, 0)`: `Caught` is the `ValueError`, `Fatal` a value this port does not read.
fn py_int0(s: &[char]) -> R<i128> {
    if s.iter().any(|c| !c.is_ascii()) {
        return Err(Fail::Fatal);
    }
    let t: String = s.iter().collect();
    let t = t.trim();
    let (neg, body) = match t.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let b = body.as_bytes();
    let (base, digits): (u32, &str) = if b.len() >= 2 && b[0] == b'0' && matches!(b[1], b'x' | b'X') {
        (16, &body[2..])
    } else if b.len() >= 2 && b[0] == b'0' && matches!(b[1], b'o' | b'O') {
        (8, &body[2..])
    } else if b.len() >= 2 && b[0] == b'0' && matches!(b[1], b'b' | b'B') {
        (2, &body[2..])
    } else {
        (10, body)
    };
    // underscores: single, between digits (and one right after a prefix)
    let prefixed = base != 10;
    let mut clean = String::new();
    let mut prev_us = prefixed;
    let mut any = false;
    for (i, ch) in digits.chars().enumerate() {
        if ch == '_' {
            if prev_us && !(prefixed && i == 0) {
                return Err(Fail::Caught);
            }
            if i == 0 && !prefixed {
                return Err(Fail::Caught);
            }
            prev_us = true;
        } else {
            if !ch.is_digit(base) {
                return Err(Fail::Caught);
            }
            clean.push(ch);
            prev_us = false;
            any = true;
        }
    }
    if !any || digits.ends_with('_') {
        return Err(Fail::Caught);
    }
    if base == 10 && clean.len() > 1 && clean.starts_with('0') && clean.chars().any(|c| c != '0') {
        return Err(Fail::Caught);
    }
    let v = i128::from_str_radix(&clean, base).map_err(|_| Fail::Fatal)?;
    Ok(if neg { -v } else { v })
}

fn close_at(text: &[char], at: usize) -> R<usize> {
    let Some(&left) = text.get(at) else { return Err(Fail::Caught) };
    let right = match left {
        '(' => ')',
        '{' => '}',
        '[' => ']',
        _ => return Err(Fail::Caught),
    };
    match close(text, at, left, right) {
        Some(after) => Ok(after - 1),
        None => Err(Fail::Caught),
    }
}

fn label_re() -> Regex {
    rg(r"\s*(case\s+[\w\-]+\s*:|default\s*:|@I@\s*:(?!:))")
}

fn statements(clean: &[char], start: usize, end: usize) -> R<Vec<(usize, usize)>> {
    let (label_r, head_r, other_r, stop_r) = (label_re(), rg(r"(?:if|switch|while|for)\s*\("), rg(r"\s*else\b\s*(?:if\s*\()?"), rg(r"[;(\[{]"));
    let mut out = vec![];
    let mut i = start;
    loop {
        while i < end && py_isspace(clean[i]) {
            i += 1;
        }
        if i >= end {
            return Ok(out);
        }
        if let Some(label) = match_in(&label_r, clean, i, end) {
            out.push((i, label[1].unwrap()));
            i = label[1].unwrap();
            continue;
        }
        let at = i;
        if let Some(head) = match_in(&head_r, clean, i, end) {
            i = close_at(clean, head[1].unwrap() - 1)? + 1;
            loop {
                loop {
                    match clean.get(i) {
                        Some(&c) if py_isspace(c) => i += 1,
                        Some(_) => break,
                        None => return Err(Fail::Caught),
                    }
                }
                if clean[i] != '{' {
                    return Err(Fail::Caught);
                }
                i = close_at(clean, i)? + 1;
                let Some(other) = match_in(&other_r, clean, i, end) else { break };
                i = other[1].unwrap();
                if rstrip_chars(sl(clean, other[0].unwrap(), other[1].unwrap()), " \t\n\r\x0b\x0c").last() == Some(&'(') {
                    i = close_at(clean, i - 1)? + 1;
                }
            }
        } else if clean[i] == '{' {
            i = close_at(clean, i)? + 1;
        } else {
            let mut last: Option<Caps> = None;
            loop {
                let stop = search_in(&stop_r, clean, i, end);
                match &stop {
                    Some(s) if clean[s[0].unwrap()] != ';' => {
                        i = close_at(clean, s[0].unwrap())? + 1;
                    }
                    _ => {
                        last = stop;
                        break;
                    }
                }
            }
            i = match last {
                Some(s) => s[1].unwrap(),
                None => end,
            };
        }
        out.push((at, i));
    }
}

fn strip_expr(e: &[char]) -> R<Text> {
    let cast = rg(r"\(\s*(?:s8|u8|s16|u16|s32|u32|int|unsigned int|unsigned|signed int)\s*\)\s*");
    let mut e: Text = strip(&sub(&cast, &[], e, 0)).to_vec();
    while e.first() == Some(&'(') && close_at(&e, 0)? == e.len() - 1 {
        e = strip(&e[1..e.len() - 1]).to_vec();
    }
    Ok(e)
}

fn split_or(e: &[char]) -> Vec<Text> {
    let mut parts = vec![];
    let (mut depth, mut last) = (0i64, 0usize);
    for hit in rg(r"[(\[]|[)\]]|(?<!\|)\|(?!\|)").find_all(e) {
        let (s, t) = (hit[0].unwrap(), hit[1].unwrap());
        if e[s] == '|' {
            if depth == 0 {
                parts.push(e[last..s].to_vec());
                last = t;
            }
        } else {
            depth += if e[s] == '(' || e[s] == '[' { 1 } else { -1 };
        }
    }
    parts.push(e[last..].to_vec());
    parts
}

fn word(e: &[char]) -> R<(i128, Vec<Text>)> {
    let e = strip_expr(e)?;
    let parts = split_or(&e);
    if parts.len() > 1 {
        let (mut constant, mut terms) = (0i128, vec![]);
        for part in &parts {
            let (k, more) = word(part)?;
            constant |= k;
            terms.extend(more);
        }
        return Ok((constant, terms));
    }
    if rg(&format!(r"(?:{NUMBER})\Z")).match_at(&e, 0).is_some() {
        let v = py_int0(&rstrip_chars(&e, "uUlL"))?;
        return Ok((v & 0xFFFF_FFFF, vec![]));
    }
    Ok((0, vec![e]))
}

fn substitute(e: &[char], values: &[(Text, Text)]) -> Text {
    let r = rg(r"(?<![\w.>])(@I@)\b");
    let mut e = e.to_vec();
    for _ in 0..4 {
        let new = sub_with(&r, &e, |t, m| {
            let name = gr(t, m, 1);
            match values.iter().find(|(k, _)| k == name) {
                Some((_, v)) => {
                    let mut o = vec!['('];
                    o.extend_from_slice(v);
                    o.push(')');
                    o
                }
                None => name.to_vec(),
            }
        });
        if new == e {
            return e;
        }
        e = new;
    }
    e
}

struct Arm {
    at: Vec<(Text, i128)>,
    values: Vec<(Text, Text)>,
    words: BTreeMap<i128, Text>,
    results: Vec<Text>,
}

impl Arm {
    fn at_get(&self, n: &[char]) -> Option<i128> {
        self.at.iter().find(|(k, _)| k == n).map(|x| x.1)
    }
    fn at_set(&mut self, n: Text, v: i128) {
        match self.at.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = v,
            None => self.at.push((n, v)),
        }
    }
    fn pop_value(&mut self, n: &[char]) {
        self.values.retain(|(k, _)| k != n);
    }

    fn read(&mut self, text: &[char]) -> R<()> {
        let text = strip(&rstrip_chars(text, ";")).to_vec();
        if rg(r"if\s*\(").match_at(&text, 0).is_some() {
            if has(&text, r"M2C_FIELD\([^;]*\)\s*=(?!=)|(?:^|[;{}])\s*\*\s*\w+\s*=(?!=)") {
                return Err(Fail::Caught);
            }
            for m in rg(r"(?<![\w.>])(@I@)\s*=(?!=)").find_all(&text) {
                let name = gr(&text, &m, 1).to_vec();
                if self.at_get(&name).is_some() {
                    return Err(Fail::Caught);
                }
                self.pop_value(&name);
            }
            return Ok(());
        }
        let store = rgf(r"(?:M2C_FIELD\(\s*(@I@)\s*,[^,]*\*\s*,\s*(-?\w+)\s*\)|\*\s*(@I@))\s*=(?!=)\s*(.*)\Z", DOTALL).match_at(&text, 0);
        if let Some(store) = store {
            let base = gro(&text, &store, 1).or(gro(&text, &store, 3)).unwrap().to_vec();
            let Some(at) = self.at_get(&base) else { return Err(Fail::Caught) };
            let off = match gro(&text, &store, 2) {
                Some(o) => py_int0(o)?,
                None => 0,
            };
            let offset = at + off;
            if self.words.contains_key(&offset) {
                return Err(Fail::Caught);
            }
            let value = strip_expr(&substitute(gr(&text, &store, 4), &self.values))?;
            self.words.insert(offset, value);
            return Ok(());
        }
        let Some(assign) = rgf(r"(@I@)\s*=(?!=)\s*(.*)\Z", DOTALL).match_at(&text, 0) else { return Err(Fail::Caught) };
        let name = gr(&text, &assign, 1).to_vec();
        let value = strip_expr(gr(&text, &assign, 2))?;
        if let Some(step) = fm(r"(@I@)(?:\s*\+\s*(@N@))?", &value) {
            if let Some(base) = self.at_get(gr(&value, &step, 1)) {
                let extra = match gro(&value, &step, 2) {
                    Some(n) => py_int0(n)?,
                    None => 0,
                };
                self.at_set(name.clone(), base + extra);
                self.results.push(name);
                return Ok(());
            }
        }
        if self.at_get(&name).is_some() || has(&value, r"(?<![\w.>])(?!M2C_FIELD\b)@I@\s*\((?!\s*[su](?:8|16|32)\b)") {
            return Err(Fail::Caught);
        }
        self.pop_value(&name);
        let value = substitute(&value, &self.values);
        if !has(&value, &format!(r"\b{}\b", txt(&name))) {
            self.values.push((name, value));
        }
        Ok(())
    }

    fn commands(&self) -> R<Vec<(Text, Text)>> {
        let count = self.words.len() / 2;
        let want: Vec<i128> = (0..2 * count as i128).map(|i| 4 * i).collect();
        let have: Vec<i128> = self.words.keys().copied().collect();
        if count == 0 || have != want {
            return Err(Fail::Caught);
        }
        Ok((0..count as i128).map(|i| (self.words[&(8 * i)].clone(), self.words[&(8 * i + 4)].clone())).collect())
    }
}

type Command = (Text, Text);

fn opcode(c: &Command) -> R<i128> {
    Ok(word(&c.0)?.0 >> 24)
}

fn plain(c: &Command, w0: i128, w1: Option<i128>) -> R<bool> {
    let (k0, other0) = word(&c.0)?;
    let (k1, other1) = word(&c.1)?;
    Ok(other0.is_empty() && k0 == w0 && (w1.is_none() || (other1.is_empty() && Some(k1) == w1)))
}

struct Flags {
    tile: i128,
    palette: i128,
    cmt: i128,
    maskt: Text,
    cms: i128,
    masks: Text,
}

fn tile_flags(w1: &[char]) -> R<Flags> {
    let (constant, terms) = word(w1)?;
    let mut maskt = cs(&((constant >> 14) & 15).to_string());
    let mut masks = cs(&((constant >> 4) & 15).to_string());
    for term in &terms {
        let Some(shift) = fm_s(r"(.+?)\s*(<<|\*)\s*(\w+)", term) else { return Err(Fail::Caught) };
        let amount_t = gr(term, &shift, 3);
        if rg(&format!(r"(?:{NUMBER})\Z")).match_at(amount_t, 0).is_none() {
            return Err(Fail::Caught);
        }
        let amount = py_int0(amount_t)?;
        let bits = if gr(term, &shift, 2) == &cs("<<")[..] { Some(amount) } else if amount == 16 { Some(4) } else { None };
        match bits {
            Some(14) => maskt = strip_expr(gr(term, &shift, 1))?,
            Some(4) => masks = strip_expr(gr(term, &shift, 1))?,
            _ => return Err(Fail::Caught),
        }
    }
    if constant & 0x3C0F != 0 {
        return Err(Fail::Caught);
    }
    Ok(Flags { tile: (constant >> 24) & 7, palette: (constant >> 20) & 15, cmt: (constant >> 18) & 3, maskt, cms: (constant >> 8) & 3, masks })
}

fn size_of(w1: &[char]) -> R<(Text, Text)> {
    let cast = rg(r"\(\s*(?:s8|u8|s16|u16|s32|u32|int|unsigned int|unsigned|signed int)\s*\)\s*");
    let text = sub(&cast, &[], w1, 0);
    let mut sides: Vec<Text> = vec![];
    let parens = rg(r"[()]");
    for hit in rg(r"-\s*1\s*(\))\s*(?:\*\s*4|<<\s*2)\s*\)?\s*&\s*0xFFF").find_all(&text) {
        let g1s = hit[2].unwrap();
        let mut depth = 0i64;
        let upto = (g1s + 1).min(text.len());
        let ps = parens.find_all(&text[..upto]);
        for p in ps.iter().rev() {
            depth += if text[p[0].unwrap()] == ')' { 1 } else { -1 };
            if depth == 0 {
                sides.push(strip_expr(&text[p[1].unwrap()..hit[0].unwrap().max(p[1].unwrap())])?);
                break;
            }
        }
    }
    if sides.len() != 2 || !has(&text, r"<<\s*(?:0xC|12)\b") {
        return Err(Fail::Caught);
    }
    Ok((sides[0].clone(), sides[1].clone()))
}

type Decoded = (&'static str, Vec<Text>);

fn block(commands: &[Command]) -> R<Decoded> {
    let (image, load, sync, pipe, render, size) = (&commands[0], &commands[1], &commands[2], &commands[4], &commands[5], &commands[6]);
    let (k_image, extra) = word(&image.0)?;
    if !extra.is_empty() || k_image & 0x7FFFF != 0 || !plain(sync, 0xE6000000, Some(0))? || !plain(pipe, 0xE7000000, Some(0))? {
        return Err(Fail::Caught);
    }
    let fmt = (k_image >> 21) & 7;
    let lf = tile_flags(&load.1)?;
    if lf.tile != 7 || lf.palette != 0 {
        return Err(Fail::Caught);
    }
    let render_k = word(&render.0)?.0;
    let siz = (render_k >> 19) & 3;
    if (render_k >> 21) & 7 != fmt || siz > 2 {
        return Err(Fail::Caught);
    }
    let rf = tile_flags(&render.1)?;
    if rf.tile != 0 || rf.cmt != lf.cmt || rf.maskt != lf.maskt || rf.cms != lf.cms || rf.masks != lf.masks {
        return Err(Fail::Caught);
    }
    let (width, height) = size_of(&size.1)?;
    let tail = [cs(&rf.palette.to_string()), cs(&lf.cms.to_string()), cs(&lf.cmt.to_string()), lf.masks.clone(), lf.maskt.clone(), cs("0"), cs("0")];
    let mut args = vec![image.1.clone(), cs(&fmt.to_string())];
    if siz == 0 {
        args.push(width);
        args.push(height);
        args.extend(tail);
        return Ok(("gDPLoadTextureBlock_4b", args));
    }
    args.push(cs(["G_IM_SIZ_8b", "G_IM_SIZ_16b"][(siz - 1) as usize]));
    args.push(width);
    args.push(height);
    args.extend(tail);
    Ok(("gDPLoadTextureBlock", args))
}

fn decode(commands: &[Command]) -> R<Vec<Decoded>> {
    let mut out = vec![];
    let mut i = 0;
    while i < commands.len() {
        let ops: Vec<i128> = commands[i..(i + 7).min(commands.len())].iter().map(opcode).collect::<R<_>>()?;
        let first = &commands[i];
        let (k0, other) = word(&first.0)?;
        if ops[0] == 0xE3 && other.is_empty() && k0 == 0xE3001001 {
            out.push(("gDPSetTextureLUT", vec![first.1.clone()]));
            i += 1;
        } else if ops.len() >= 6 && ops[..6] == [0xFD, 0xE8, 0xF5, 0xE6, 0xF0, 0xE7] {
            let (tile, load, last) = (&commands[i + 2], &commands[i + 4], &commands[i + 5]);
            if !(plain(first, 0xFD100000, None)? && plain(&commands[i + 1], 0xE8000000, Some(0))? && plain(tile, 0xF5000100, Some(0x07000000))? && plain(&commands[i + 3], 0xE6000000, Some(0))? && plain(last, 0xE7000000, Some(0))?) {
                return Err(Fail::Caught);
            }
            if plain(load, 0xF0000000, Some(0x0703C000))? {
                out.push(("gDPLoadTLUT_pal16", vec![cs("0"), first.1.clone()]));
            } else if plain(load, 0xF0000000, Some(0x073FC000))? {
                out.push(("gDPLoadTLUT_pal256", vec![first.1.clone()]));
            } else {
                return Err(Fail::Caught);
            }
            i += 6;
        } else if ops == [0xFD, 0xF5, 0xE6, 0xF3, 0xE7, 0xF5, 0xF2] {
            out.push(block(&commands[i..i + 7])?);
            i += 7;
        } else {
            return Err(Fail::Caught);
        }
    }
    Ok(out)
}

fn stores(text: &[char]) -> bool {
    rgf(r"0x(?:FD|F5|F3|F2|E3001001)[0-9A-Fa-f]*\b", IGNORECASE).search(text, 0).is_some() && text.windows(10).any(|w| w == &cs("M2C_FIELD(")[..])
}

fn tail_of(clean: &[char], label: &[char]) -> R<Vec<(usize, usize)>> {
    let Some(found) = rgf(&format!(r"(?m)^[ \t]*{}\s*:", txt(label)), 0).search(clean, 0) else { return Err(Fail::Caught) };
    let fend = found[1].unwrap();
    let mut depth = 0i64;
    let mut brace_start = None;
    for b in rg(r"[{}]").find_all(clean).into_iter().filter(|m| m[0].unwrap() >= fend) {
        depth += if clean[b[0].unwrap()] == '{' { 1 } else { -1 };
        if depth < 0 {
            brace_start = Some(b[0].unwrap());
            break;
        }
    }
    let Some(bs) = brace_start else { return Err(Fail::Caught) };
    let mut out = vec![];
    for (a, b) in statements(clean, fend, bs)? {
        out.push((a, b));
        let t = &clean[a..b];
        if ["break", "return", "goto", "case", "default"].iter().any(|p| startswith(t, p)) {
            return Ok(out);
        }
    }
    Ok(out)
}

struct ArmRec {
    a: usize,
    b: usize,
    ending: Text,
    commands: Vec<Decoded>,
    arm: Arm,
}

struct Ctx<'a> {
    source: &'a [char],
    clean: &'a [char],
    cursor: Text,
    found: Vec<ArmRec>,
}

impl Ctx<'_> {
    fn walk(&mut self, start: usize, end: usize, aliases: &[Text]) -> R<()> {
        let mut aliases: Vec<Text> = aliases.to_vec();
        let mut group: Vec<(usize, usize)> = vec![];
        let label_r = label_re();
        for (a, b) in statements(self.clean, start, end)? {
            let text = &self.clean[a..b];
            let inner = text.iter().position(|&c| c == '{');
            let is_label = rg(r"\s*(?:case\s+[\w\-]+\s*:|default\s*:|@I@\s*:(?!:))\Z").match_at(text, 0).is_some() && label_r.match_at(text, 0).is_some();
            if is_label && (startswith(text, "case") || startswith(text, "default")) {
                self.finish(&group, cs("break"), &aliases)?;
                group = vec![];
                continue;
            }
            if let (Some(inner), true) = (inner, stores(text)) {
                self.finish(&group, cs("fall"), &aliases)?;
                group = vec![];
                let opening = a + inner;
                let inner_end = close_at(self.clean, opening)?;
                self.walk(opening + 1, inner_end, &aliases)?;
                let after = inner_end + 1;
                for brace in rg(r"\{").find_all(sl(self.clean, after, b)) {
                    let at = after + brace[0].unwrap();
                    let seg = sl(self.clean, after, at);
                    if seg.iter().filter(|&&c| c == '{').count() == seg.iter().filter(|&&c| c == '}').count() {
                        let e = close_at(self.clean, at)?;
                        self.walk(at + 1, e, &aliases)?;
                    }
                }
                continue;
            }
            if ["break", "goto", "return"].iter().any(|p| startswith(text, p)) {
                self.finish(&group, text.to_vec(), &aliases)?;
                group = vec![];
                continue;
            }
            group.push((a, b));
            if let Some(alias) = fm(&format!(r"(@I@)\s*=\s*{}\s*;", txt(&self.cursor)), text) {
                aliases.push(gr(text, &alias, 1).to_vec());
            }
        }
        self.finish(&group, cs("fall"), &aliases)
    }

    fn finish(&mut self, group: &[(usize, usize)], ending: Text, aliases: &[Text]) -> R<()> {
        let (source, clean) = (self.source, self.clean);
        if group.is_empty() || !group.iter().any(|&(a, b)| stores(&clean[a..b])) {
            return Ok(());
        }
        let mut texts: Vec<Text> = group.iter().map(|&(a, b)| source[a..b].to_vec()).collect();
        if let Some(jump) = rg(r"goto\s+(@I@)\s*;").match_at(&ending, 0) {
            let tail = tail_of(clean, gr(&ending, &jump, 1))?;
            let Some(&(la, lb)) = tail.last() else { return Err(Fail::Caught) };
            if !startswith(&clean[la..lb], "break") {
                return Err(Fail::Caught);
            }
            let label_r = label_re();
            let mut more: Vec<Text> = tail.iter().filter(|&&(a, b)| !fully(&label_r, &clean[a..b])).map(|&(a, b)| source[a..b].to_vec()).collect();
            more.pop();
            texts.extend(more);
        }
        let c = txt(&self.cursor);
        let begin = group.iter().position(|&(a, b)| has(&clean[a..b], &format!(r"\b{c}\b")) && has(&clean[a..b], &format!(r"{c}\s*\+|\(\s*{c}\s*,")));
        let Some(begin) = begin else { return Err(Fail::Caught) };
        let mut arm = Arm { at: vec![(self.cursor.clone(), 0)], values: vec![], words: BTreeMap::new(), results: vec![] };
        for al in aliases {
            arm.at_set(al.clone(), 0);
        }
        let label_r = label_re();
        for (i, text) in texts.iter().enumerate() {
            let text = strip(&blank(text)).to_vec();
            if fully(&label_r, &text) {
                continue;
            }
            let is_plain = fm(&format!(r"(@I@)\s*=\s*{c}\s*;"), &text).is_some();
            if i < begin && !is_plain {
                continue;
            }
            arm.read(&text)?;
        }
        let commands = decode(&arm.commands()?)?;
        self.found.push(ArmRec { a: group[begin].0, b: group.last().unwrap().1, ending, commands, arm });
        Ok(())
    }
}

/// `_LABEL.fullmatch(text)`.
fn fully(label_r: &Regex, t: &[char]) -> bool {
    let _ = label_r;
    fm(r"\s*(?:case\s+[\w\-]+\s*:|default\s*:|@I@\s*:(?!:))", t).is_some()
}

fn returned(text: &[char], start: usize, result: &[char], cursor: &[char]) -> R<Text> {
    let clean = blank(text);
    let Some(body) = (start..clean.len()).find(|&i| clean[i] == '{') else { return Err(Fail::Caught) };
    let rr = txt(result);
    let uses: Vec<usize> = rg(&format!(r"(?<![\w.>]){rr}\b")).find_all(&clean[body..]).iter().map(|m| m[0].unwrap() + body).collect();
    let mut drop: Vec<(usize, usize, Text)> = vec![];
    let mut returns: Vec<(usize, usize, Text)> = vec![];
    for at in uses {
        let line = (rfind_newline(&clean, at) + 1) as usize;
        let end = find_newline(&clean, at);
        let stop = if end < 0 { clean.len().saturating_sub(1) } else { end as usize };
        let row = strip(sl(&clean, line, stop)).to_vec();
        let c = txt(cursor);
        if fm(&format!(r"{rr}\s*=\s*{c}\s*;"), &row).is_some() {
            drop.push((line, (end + 1) as usize, vec![]));
        } else if fm(&format!(r"return\s+{rr}\s*;"), &row).is_some() {
            returns.push((at, at + result.len(), cursor.to_vec()));
        } else if fm(&format!(r"[\w ]+?[\s*]+{rr}\s*;"), &row).is_none() {
            return Ok(text.to_vec());
        } else {
            drop.push((line, (end + 1) as usize, vec![]));
        }
    }
    if returns.is_empty() {
        return Ok(text.to_vec());
    }
    let mut all: Vec<(usize, usize, Text)> = drop;
    all.extend(returns);
    all.sort();
    let mut text = text.to_vec();
    for (a, b, new) in all.iter().rev() {
        text = apply(&text, *a, *b, new);
    }
    Ok(text)
}

fn needs(command: &str) -> &'static [&'static str] {
    const BASE: [&str; 6] = ["_SHIFTL", "gWords", "gDPSetTextureImage", "gDPSetTile", "gDPLoadSync", "gDPPipeSync"];
    let _ = BASE;
    match command {
        "gDPSetTextureLUT" => &["gWords", "gDPSetTextureLUT"],
        "gDPLoadTLUT_pal16" => &["_SHIFTL", "gWords", "gDPSetTextureImage", "gDPSetTile", "gDPLoadSync", "gDPPipeSync", "gDPTileSync", "gDPLoadTLUTCmd", "gDPLoadTLUT_pal16"],
        "gDPLoadTLUT_pal256" => &["_SHIFTL", "gWords", "gDPSetTextureImage", "gDPSetTile", "gDPLoadSync", "gDPPipeSync", "gDPTileSync", "gDPLoadTLUTCmd", "gDPLoadTLUT_pal256"],
        "gDPLoadTextureBlock" => &["_SHIFTL", "gWords", "gDPSetTextureImage", "gDPSetTile", "gDPLoadSync", "gDPPipeSync", "gDPLoadBlock", "gDPSetTileSize", "TXL2WORDS", "gDPLoadTextureBlock"],
        _ => &["_SHIFTL", "gWords", "gDPSetTextureImage", "gDPSetTile", "gDPLoadSync", "gDPPipeSync", "gDPLoadBlock", "gDPSetTileSize", "TXL2WORDS_4b", "gDPLoadTextureBlock_4b"],
    }
}

fn macro_text(name: &str) -> &'static str {
    match name {
        "_SHIFTL" => "#define _SHIFTL(v, s, w) ((unsigned int)(((unsigned int)(v) & ((0x01 << (w)) - 1)) << (s)))",
        "gWords" => "#define gWords(pkt, hi, lo) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = (hi); _g->words.w1 = (unsigned int)(lo); }",
        "gDPSetTextureLUT" => "#define gDPSetTextureLUT(pkt, type) gWords(pkt, 0xE3001001, type)",
        "gDPSetTextureImage" => "#define gDPSetTextureImage(pkt, f, s, w, i) gWords(pkt, _SHIFTL(0xFD, 24, 8) | _SHIFTL(f, 21, 3) | _SHIFTL(s, 19, 2) | _SHIFTL((w) - 1, 0, 12), i)",
        "gDPSetTile" => "#define gDPSetTile(pkt, fmt, siz, line, tmem, tile, palette, cmt, maskt, shiftt, cms, masks, shifts) gWords(pkt, _SHIFTL(0xF5, 24, 8) | _SHIFTL(fmt, 21, 3) | _SHIFTL(siz, 19, 2) | _SHIFTL(line, 9, 9) | _SHIFTL(tmem, 0, 9), _SHIFTL(tile, 24, 3) | _SHIFTL(palette, 20, 4) | _SHIFTL(cmt, 18, 2) | _SHIFTL(maskt, 14, 4) | _SHIFTL(shiftt, 10, 4) | _SHIFTL(cms, 8, 2) | _SHIFTL(masks, 4, 4) | _SHIFTL(shifts, 0, 4))",
        "gDPTileSync" => "#define gDPTileSync(pkt) gWords(pkt, _SHIFTL(0xE8, 24, 8), 0)",
        "gDPLoadSync" => "#define gDPLoadSync(pkt) gWords(pkt, _SHIFTL(0xE6, 24, 8), 0)",
        "gDPPipeSync" => "#define gDPPipeSync(pkt) gWords(pkt, _SHIFTL(0xE7, 24, 8), 0)",
        "gDPLoadTLUTCmd" => "#define gDPLoadTLUTCmd(pkt, tile, count) gWords(pkt, _SHIFTL(0xF0, 24, 8), _SHIFTL(tile, 24, 3) | _SHIFTL(count, 14, 10))",
        "gDPLoadBlock" => "#define gDPLoadBlock(pkt, tile, uls, ult, lrs, dxt) gWords(pkt, _SHIFTL(0xF3, 24, 8) | _SHIFTL(uls, 12, 12) | _SHIFTL(ult, 0, 12), _SHIFTL(tile, 24, 3) | _SHIFTL(((lrs) < 2047 ? (lrs) : 2047), 12, 12) | _SHIFTL(dxt, 0, 12))",
        "gDPSetTileSize" => "#define gDPSetTileSize(pkt, t, uls, ult, lrs, lrt) gWords(pkt, _SHIFTL(0xF2, 24, 8) | _SHIFTL(uls, 12, 12) | _SHIFTL(ult, 0, 12), _SHIFTL(t, 24, 3) | _SHIFTL(lrs, 12, 12) | _SHIFTL(lrt, 0, 12))",
        "gDPLoadTLUT_pal16" => "#define gDPLoadTLUT_pal16(pkt, pal, dram) { gDPSetTextureImage(pkt, 0, 2, 1, dram); gDPTileSync(pkt); gDPSetTile(pkt, 0, 0, 0, (256 + (((pal) & 0xf) * 16)), 7, 0, 0, 0, 0, 0, 0, 0); gDPLoadSync(pkt); gDPLoadTLUTCmd(pkt, 7, 15); gDPPipeSync(pkt); }",
        "gDPLoadTLUT_pal256" => "#define gDPLoadTLUT_pal256(pkt, dram) { gDPSetTextureImage(pkt, 0, 2, 1, dram); gDPTileSync(pkt); gDPSetTile(pkt, 0, 0, 0, 256, 7, 0, 0, 0, 0, 0, 0, 0); gDPLoadSync(pkt); gDPLoadTLUTCmd(pkt, 7, 255); gDPPipeSync(pkt); }",
        "G_IM_SIZ_8b" => "#define G_IM_SIZ_8b 1\n#define G_IM_SIZ_8b_LOAD_BLOCK 2\n#define G_IM_SIZ_8b_INCR 1\n#define G_IM_SIZ_8b_SHIFT 1\n#define G_IM_SIZ_8b_BYTES 1\n#define G_IM_SIZ_8b_LINE_BYTES 1",
        "G_IM_SIZ_16b" => "#define G_IM_SIZ_16b 2\n#define G_IM_SIZ_16b_LOAD_BLOCK 2\n#define G_IM_SIZ_16b_INCR 0\n#define G_IM_SIZ_16b_SHIFT 0\n#define G_IM_SIZ_16b_BYTES 2\n#define G_IM_SIZ_16b_LINE_BYTES 2",
        "TXL2WORDS" => "#define TXL2WORDS(txls, b_txl) (1 > ((txls) * (b_txl) / 8) ? 1 : ((txls) * (b_txl) / 8))\n#define CALC_DXT(width, b_txl) (((1 << 11) + TXL2WORDS(width, b_txl) - 1) / TXL2WORDS(width, b_txl))",
        "TXL2WORDS_4b" => "#define TXL2WORDS_4b(txls) (1 > ((txls) / 16) ? 1 : ((txls) / 16))\n#define CALC_DXT_4b(width) (((1 << 11) + TXL2WORDS_4b(width) - 1) / TXL2WORDS_4b(width))",
        "gDPLoadTextureBlock" => "#define gDPLoadTextureBlock(pkt, timg, fmt, siz, width, height, pal, cms, cmt, masks, maskt, shifts, shiftt) { gDPSetTextureImage(pkt, fmt, siz##_LOAD_BLOCK, 1, timg); gDPSetTile(pkt, fmt, siz##_LOAD_BLOCK, 0, 0, 7, 0, cmt, maskt, shiftt, cms, masks, shifts); gDPLoadSync(pkt); gDPLoadBlock(pkt, 7, 0, 0, (((width) * (height) + siz##_INCR) >> siz##_SHIFT) - 1, CALC_DXT(width, siz##_BYTES)); gDPPipeSync(pkt); gDPSetTile(pkt, fmt, siz, (((width) * siz##_LINE_BYTES) + 7) >> 3, 0, 0, pal, cmt, maskt, shiftt, cms, masks, shifts); gDPSetTileSize(pkt, 0, 0, 0, ((width) - 1) << 2, ((height) - 1) << 2); }",
        _ => "#define gDPLoadTextureBlock_4b(pkt, timg, fmt, width, height, pal, cms, cmt, masks, maskt, shifts, shiftt) { gDPSetTextureImage(pkt, fmt, 2, 1, timg); gDPSetTile(pkt, fmt, 2, 0, 0, 7, 0, cmt, maskt, shiftt, cms, masks, shifts); gDPLoadSync(pkt); gDPLoadBlock(pkt, 7, 0, 0, (((width) * (height) + 3) >> 2) - 1, CALC_DXT_4b(width)); gDPPipeSync(pkt); gDPSetTile(pkt, fmt, 0, ((((width) >> 1) + 7) >> 3), 0, 0, pal, cmt, maskt, shiftt, cms, masks, shifts); gDPSetTileSize(pkt, 0, 0, 0, ((width) - 1) << 2, ((height) - 1) << 2); }",
    }
}

fn rewrite(part: &View, name: &[char], header: &[char]) -> R<Option<(Text, Vec<ArmRec>)>> {
    let (source, clean) = (&part.source, &part.clean);
    let definition = rgf(&format!(r"(?m)^((?:void|Gfx)\s*\*)\s*{}\s*\(\s*((?:void|Gfx)\s*\*)\s*(@I@)\b", txt(name)), 0);
    let Some(head) = definition.search(clean, 0) else { return Ok(None) };
    let cursor = gr(clean, &head, 3).to_vec();
    let mut ctx = Ctx { source, clean, cursor: cursor.clone(), found: vec![] };
    ctx.walk(part.opening + 1, part.end - 1, &[])?;
    let mut arms = ctx.found;
    if arms.is_empty() {
        return Ok(None);
    }
    let c = txt(&cursor);
    let mut outside: Text = sl(clean, part.opening + 1, part.end - 1).to_vec();
    let mut order: Vec<usize> = (0..arms.len()).collect();
    order.sort_by(|&x, &y| arms[y].a.cmp(&arms[x].a));
    for &i in &order {
        let (a, b) = (arms[i].a, arms[i].b);
        let mut o = outside[..(a - part.opening - 1).min(outside.len())].to_vec();
        o.extend(std::iter::repeat(' ').take(b - a));
        o.extend_from_slice(&outside[(b - part.opening - 1).min(outside.len())..]);
        outside = o;
    }
    let mut copies: BTreeSet<Text> = BTreeSet::new();
    let lead = rg(r"^\s*(?:(?:case\s+\w+|default|\w+)\s*:\s*)*");
    for u in rg(&format!(r"[^;{{}}]*\b{c}\b[^;{{}}]*;")).find_all(&outside) {
        let whole = &outside[u[0].unwrap()..u[1].unwrap()];
        let text = strip(&sub(&lead, &[], whole, 0)).to_vec();
        let Some(copy) = fm(&format!(r"(?:(@I@)\s*=|return)\s*{c}\s*;"), &text) else { return Ok(None) };
        if let Some(n) = gro(&text, &copy, 1) {
            copies.insert(n.to_vec());
        }
    }
    let read = sub(&rgf(r"(?m)^[ \t]*[\w ]+?[ \t*]+\w+(?:\[\w+\])?[ \t]*;[ \t]*$", 0), &[], &outside, 0);
    for rec in &arms {
        let end = 8 * (rec.arm.words.len() as i128 / 2);
        let kept: BTreeSet<Text> = rec.arm.results.iter().filter(|n| rec.arm.at_get(n) == Some(end) && copies.contains(*n)).cloned().collect();
        let region = &clean[rec.a..rec.b];
        for m in rg(r"(?<![\w.>])(@I@)\s*=(?!=)").find_all(region) {
            let local = gr(region, &m, 1).to_vec();
            if !kept.contains(&local) && has(&read, &format!(r"(?<![\w.>]){}\b(?!\s*=(?!=))", txt(&local))) {
                return Ok(None);
            }
        }
    }
    let mut used: Vec<&'static str> = vec![];
    let mut text = source.to_vec();
    arms.sort_by(|x, y| y.a.cmp(&x.a));
    for rec in &arms {
        let (a, b) = (rec.a, rec.b);
        let ls = (rfind_newline(source, a) + 1) as usize;
        let ind0 = sl(source, ls, a).to_vec();
        let indent = if is_space_text(&ind0) { ind0 } else { cs("    ") };
        let mut lines: Vec<String> = vec![];
        for (m, arguments) in &rec.commands {
            used.push(m);
            let mut args = vec![format!("{c}++")];
            args.extend(arguments.iter().map(|x| txt(x)));
            lines.push(format!("{m}({});", args.join(", ")));
        }
        let end = 8 * (rec.arm.words.len() as i128 / 2);
        let mut seen: Vec<&Text> = vec![];
        for result in &rec.arm.results {
            if seen.contains(&result) {
                continue;
            }
            seen.push(result);
            if rec.arm.at_get(result) == Some(end) && copies.contains(result) {
                lines.push(format!("{} = {c};", txt(result)));
            }
        }
        if rec.ending != cs("fall") {
            lines.push(if startswith(&rec.ending, "return") { format!("return {c};") } else { "break;".to_string() });
        }
        let mut stop = b;
        let closing = rg(r"\s*(?:break|goto\s+\w+|return[^;]*)\s*;").match_at(clean, b);
        if rec.ending != cs("fall") {
            if let Some(cl) = closing {
                stop = cl[1].unwrap();
            }
        }
        let joined = lines.join(&format!("\n{}", txt(&indent)));
        text = apply(&text, a, stop, &cs(&joined));
    }
    let new_clean = blank(&text);
    let Some(brace) = (head[0].unwrap()..new_clean.len()).find(|&i| new_clean[i] == '{') else { return Err(Fail::Caught) };
    if has(&new_clean[brace..], &format!(r"\b{c}\s*\+(?!\+)")) {
        return Ok(None);
    }
    for result in &copies {
        text = returned(&text, head[0].unwrap(), result, &cursor)?;
    }
    let start = head[0].unwrap();
    let mut t2 = text[..start.min(text.len())].to_vec();
    t2.extend(cs(&format!("Gfx *{}(Gfx *{c}", txt(name))));
    t2.extend_from_slice(&text[head[1].unwrap().min(text.len())..]);
    let text = t2;
    let mut needed: Vec<&str> = vec![];
    for m in &used {
        for n in needs(m) {
            if !needed.contains(n) {
                needed.push(n);
            }
        }
    }
    if used.contains(&"gDPLoadTextureBlock") {
        for n in ["G_IM_SIZ_8b", "G_IM_SIZ_16b"] {
            if !needed.contains(&n) {
                needed.push(n);
            }
        }
    }
    let mut hs = header.to_vec();
    hs.push('\n');
    hs.extend_from_slice(source);
    let mut lines: Vec<String> = if has(&hs, r"}\s*Gfx\s*;") { vec![] } else { vec![GFX.to_string()] };
    for m in needed {
        lines.push(format!("#ifndef {m}\n{}\n#endif", macro_text(m)));
    }
    let mut out = text[..start.min(text.len())].to_vec();
    out.extend(cs(&lines.join("\n")));
    out.push('\n');
    out.extend_from_slice(&text[start.min(text.len())..]);
    Ok(Some((out, arms)))
}

fn if_chain(text: &[char]) -> R<Option<Text>> {
    let b0 = blank(text);
    for head in rg(r"switch\s*\(\s*(@I@)\s*\)\s*\{").find_all(&b0) {
        let value = gr(&b0, &head, 1).to_vec();
        let opening = head[1].unwrap() - 1;
        let closing = close_at(&b0, opening)?;
        let body = sl(text, opening + 1, closing).to_vec();
        if !has(&body, r"\bgDPLoadTextureBlock") {
            continue;
        }
        let plain_b = blank(&body);
        let lr = rg(r"(?m)^[ \t]*(?:case\s+(\w+)|default)\s*:");
        let labels = lr.find_all(&plain_b);
        let case = |m: &Caps| gro(&plain_b, m, 1).map(|x| x.to_vec());
        if labels.len() < 2 || case(labels.last().unwrap()).is_some() || labels[..labels.len() - 1].iter().any(|l| case(l).is_none()) {
            continue;
        }
        let mut arms: Vec<(Option<Text>, Text)> = vec![];
        for (k, label) in labels.iter().enumerate() {
            let nxt = labels.get(k + 1);
            let part = sl(&body, label[1].unwrap(), nxt.map_or(body.len(), |n| n[0].unwrap())).to_vec();
            let Some(last) = rg(r"\bbreak\s*;\s*\Z").search(&blank(&part), 0) else { break };
            arms.push((case(label), part[..last[0].unwrap()].to_vec()));
        }
        if arms.len() != labels.len() {
            continue;
        }
        let vs = txt(&value);
        let ab = blank(&arms.last().unwrap().1);
        let Some(guard) = rgf(&format!(r"\s*if\s*\(\s*{vs}\s*==\s*(\w+)\s*\)\s*\{{"), 0).match_at(&ab, 0) else { continue };
        let rest = arms.last().unwrap().1.clone();
        let end = close_at(&blank(&rest), guard[1].unwrap() - 1)?;
        if !strip(sl(&rest, end + 1, rest.len())).is_empty() {
            continue;
        }
        let mid = {
            let mut m = sl(&rest, guard[1].unwrap(), end).to_vec();
            while m.last().map_or(false, |&c| py_isspace(c)) {
                m.pop();
            }
            m
        };
        let third = sub(&rg(r"\bbreak\s*;\s*\Z"), &[], &mid, 0);
        let last = arms.len() - 1;
        arms[last] = (Some(gr(&ab, &guard, 1).to_vec()), third);
        if arms.iter().any(|(_, p)| has(&blank(p), r"\b(?:break|continue|goto)\b")) {
            continue;
        }
        let mut chain_parts: Vec<String> = vec![];
        for (case, part) in &arms {
            let mut p = part.clone();
            while p.last().map_or(false, |&c| py_isspace(c)) {
                p.pop();
            }
            chain_parts.push(format!("if ({vs} == {}) {{{}\n        }}", txt(case.as_ref().unwrap()), txt(&p)));
        }
        let mut out = text[..head[0].unwrap()].to_vec();
        out.extend(cs(&chain_parts.join(" else ")));
        out.extend_from_slice(&text[(closing + 1).min(text.len())..]);
        return Ok(Some(out));
    }
    Ok(None)
}

fn records(text: &[char]) -> R<Text> {
    let read = rg(r"M2C_FIELD\(\(\((@I@) \* (\w+)\) \+ (@I@)\), (s32|u32) \*, (\w+)\)");
    let lead = rg(r"\s*gDPLoad");
    let mut out: Vec<Text> = vec![];
    for line in text.split(|&c| c == '\n') {
        if lead.match_at(line, 0).is_some() {
            let mut result = vec![];
            let mut at = 0;
            for hit in read.find_all(line) {
                let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
                result.extend_from_slice(&line[at..s]);
                let size = py_int0(gr(line, &hit, 2))?;
                let offset = py_int0(gr(line, &hit, 5))?;
                if offset <= 0 || offset + 4 > size {
                    result.extend_from_slice(&line[s..e]);
                } else {
                    let after = if size > offset + 4 { format!(" char pad1[{}];", size - offset - 4) } else { String::new() };
                    result.extend(cs(&format!(
                        "((struct {{ char pad0[{offset}]; {} data;{after} }} *) {})[{}].data",
                        txt(gr(line, &hit, 4)),
                        txt(gr(line, &hit, 3)),
                        txt(gr(line, &hit, 1))
                    )));
                }
                at = e;
            }
            result.extend_from_slice(&line[at..]);
            out.push(result);
        } else {
            out.push(line.to_vec());
        }
    }
    Ok(out.join(&'\n'))
}

fn widened(text: &[char], arms: &[ArmRec]) -> Option<Text> {
    let mut names: BTreeSet<Text> = BTreeSet::new();
    for rec in arms {
        for (m, args) in &rec.commands {
            if *m != "gDPSetTextureLUT" {
                let arg = if *m != "gDPLoadTLUT_pal16" { &args[0] } else { &args[1] };
                for n in rg("@I@").find_all(arg) {
                    names.insert(arg[n[0].unwrap()..n[1].unwrap()].to_vec());
                }
            }
        }
    }
    let mut new = text.to_vec();
    for name in &names {
        let r = rgf(&format!(r"(?m)^([ \t]*)(?:u8|u16)([ \t]+{}[ \t]*;)", txt(name)), 0);
        new = sub_with(&r, &new, |t, m| {
            let mut o = gr(t, m, 1).to_vec();
            o.extend(cs("s32"));
            o.extend_from_slice(gr(t, m, 2));
            o
        });
    }
    if new != text {
        Some(new)
    } else {
        None
    }
}

/// `variants(source, name, header='')`: `[(family, new_source)]`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    match run(source, name, header) {
        Ok(v) => Some(v),
        Err(_) => None,
    }
}

fn run(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    if !source.windows(10).any(|w| w == &cs("M2C_FIELD(")[..]) || rgf(r"0xFD[0-9A-F]{6}", IGNORECASE).search(source, 0).is_none() {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let rewritten = match rewrite(&part, name, header) {
        Ok(r) => r,
        Err(Fail::Caught) => return Ok(vec![]),
        Err(Fail::Fatal) => return Err(Fail::Fatal),
    };
    let Some((text, arms)) = rewritten else { return Ok(vec![]) };
    let wide = widened(&text, &arms);
    let mut out: Vec<(String, Text)> = vec![];
    if let Some(w) = &wide {
        out.push((WIDE_FAMILY.to_string(), w.clone()));
    }
    out.push((FAMILY.to_string(), text.clone()));
    let base = wide.clone().unwrap_or_else(|| text.clone());
    let chain = (|| -> R<Text> {
        let first = if_chain(&base)?;
        records(&first.unwrap_or_else(|| base.clone()))
    })();
    match chain {
        Ok(chain) => {
            if chain != base {
                out.insert(0, (CHAIN_FAMILY.to_string(), chain));
            }
            Ok(out)
        }
        Err(Fail::Caught) => Ok(out),
        Err(Fail::Fatal) => Err(Fail::Fatal),
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gbi_texture_load.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
