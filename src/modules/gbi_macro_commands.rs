//! gbi_macro_commands.py: m2c's raw display-list stores written back as the SDK's Gbi macros. Ported in full: the
//! helper layer (`_number`, `_strip`, `_terms`, `_fields`, `_decode`, `_plan`, `_movable`, `_inline`, `_distribute`,
//! `_arm_stores`, `_explicit_reads`, `_trim_arguments`, `_split_reused`, `_parameter_cursor`) and `variants`. `Err` (answered
//! `ni`, keep the Python) where the Python raises: `int('010', 0)`, a number beyond i128, `StopIteration` when every local
//! name is taken, and an unbalanced `}` where `_match_open` returns -1 (Python then slices from the end).
use super::csource::strip;
use super::display_cursor_record_repairs::{number, records_of, statements, store_of};
use super::escape;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, Edit};
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet, HashMap};

type Text = Vec<char>;
type Span = (usize, usize);
type R<T> = Result<T, ()>;
pub(crate) type Rec = BTreeMap<Text, (Text, i128)>;
pub(crate) type Cmd = (&'static str, Vec<Text>);
pub(crate) type Masked<'a> = &'a dyn Fn(&[char], i128) -> R<bool>;

const FAMILY: &str = "gbi_macro_commands";
const RAW_FAMILY: &str = "gbi_raw_commands";
const RUN_FAMILY: &str = "gbi_macro_run";
const LOCAL_FAMILY: &str = "gbi_macro_local";
const LOCAL_RUN_FAMILY: &str = "gbi_macro_local_run";
const TRIM_FAMILY: &str = "gbi_macro_args_trim";
const PARAMETER_FAMILY: &str = "gbi_macro_param_cursor";
const LIMIT: usize = 10;
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|\d+";
const PARAMETER_CURSOR: &str = "__repair_cursor";

fn ch(s: &str) -> Text {
    s.chars().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn fm(s: String) -> Text {
    s.chars().collect()
}
fn has(t: &[char], needle: &[char]) -> bool {
    needle.is_empty() || (t.len() >= needle.len() && (0..=t.len() - needle.len()).any(|i| &t[i..i + needle.len()] == needle))
}
/// `text.rfind(ch, 0, end)`: -1 when absent.
fn rfind_to(t: &[char], c: char, end: usize) -> isize {
    t[..end.min(t.len())].iter().rposition(|&x| x == c).map_or(-1, |p| p as isize)
}
/// `text.rfind(needle, 0, end)`.
fn rfind_text(t: &[char], needle: &[char], end: usize) -> isize {
    let t = &t[..end.min(t.len())];
    if needle.len() > t.len() {
        return -1;
    }
    (0..=t.len() - needle.len()).rev().find(|&i| &t[i..i + needle.len()] == needle).map_or(-1, |p| p as isize)
}
fn replace_all(t: &[char], from: &[char], to: &[char]) -> Text {
    let (mut out, mut i) = (vec![], 0);
    while i < t.len() {
        if !from.is_empty() && t[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}
fn lead_blank(t: &[char]) -> &[char] {
    let n = t.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    &t[..n]
}
/// `re.fullmatch(pattern, text)` as a match at 0 anchored by `\Z`.
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}
fn digits_ok(t: &[char]) -> R<i128> {
    number(t)
}

// ---- stores -----------------------------------------------------------------------------------------------------

fn word_value(value: &[char]) -> Text {
    let p = format!(r"(?:\(\s*\w+\s*\*+\s*\)\s*)?(?:NULL|\(\s*(-?(?:{NUMBER}))\s*\)|(-?(?:{NUMBER})))");
    match full(&p, value) {
        None => value.to_vec(),
        Some(m) => {
            if m[2].is_some() {
                group(value, &m, 1).to_vec()
            } else if m[4].is_some() {
                group(value, &m, 2).to_vec()
            } else {
                ch("0")
            }
        }
    }
}

fn raw_store(text: &[char], records: &Rec) -> R<Option<(Text, i128, Text)>> {
    if let Some(s) = store_of(text, records)? {
        return Ok(Some((s.pointer, s.offset, s.value)));
    }
    if let Some(eq) = text.iter().position(|&c| c == '=') {
        let (lhs, value) = (&text[..eq], &text[eq + 1..]);
        if !value.starts_with(&['=']) && re(r"[-+*/|&^<>!]$").search(rstrip(lhs), 0).is_none() {
            let flat: Text = lhs.iter().copied().filter(|&c| !(crate::scan::py_isspace(c) || c == '(' || c == ')')).collect();
            let p = format!(r"\*(?:s32|u32|int|unsigned|unsignedint|(?:s32|u32|int|void|u8|s8)\*)\*(?:char\*)?({IDENT})(?:\+({NUMBER}))?(?:\+({NUMBER}))?");
            if let Some(m) = full(&p, &flat) {
                let stars = flat.iter().filter(|&&c| c == '*').count();
                if m[4].is_some() || stars == 1 || !has(&flat, &ch("char")) {
                    let off = if m[4].is_some() { number(group(&flat, &m, 2))? } else { 0 };
                    let more = if m[6].is_some() { number(group(&flat, &m, 3))? } else { 0 };
                    let v = rstrip(value);
                    let mut v = v.to_vec();
                    while v.last() == Some(&';') {
                        v.pop();
                    }
                    return Ok(Some((group(&flat, &m, 1).to_vec(), off + more, strip(&v).to_vec())));
                }
            }
        }
    }
    // a word of any pointer type too: m2c types a stored address `M2C_UNK **`
    let m2c = format!(r"M2C_FIELD\s*\(\s*({IDENT})\s*,\s*(?:(?:s32|u32)\s*\*|{IDENT}\s*\*\s*\*)\s*,\s*({NUMBER})\s*\)\s*=(?!=)\s*([^;]+?)\s*;\Z");
    if let Some(m) = re(&m2c).match_at(text, 0) {
        return Ok(Some((group(text, &m, 1).to_vec(), number(group(text, &m, 2))?, group(text, &m, 3).to_vec())));
    }
    // `g[2].words.w1 = v;`: a packet's word by its index from the cursor's local
    let packet = format!(r"({IDENT})\s*(?:\[\s*({NUMBER})\s*\]\s*\.|->)\s*words\s*\.\s*w([01])\s*=(?!=)\s*([^;]+?)\s*;\Z");
    if let Some(m) = re(&packet).match_at(text, 0) {
        let k = if m[4].is_some() { number(group(text, &m, 2))? } else { 0 };
        return Ok(Some((group(text, &m, 1).to_vec(), 8 * k + 4 * number(group(text, &m, 3))?, group(text, &m, 4).to_vec())));
    }
    let deref = format!(r"\*\s*({IDENT})\s*=(?!=)\s*([^;]+?)\s*;\Z");
    if let Some(m) = re(&deref).match_at(text, 0) {
        return Ok(Some((group(text, &m, 1).to_vec(), 0, group(text, &m, 2).to_vec())));
    }
    Ok(None)
}

fn store(text: &[char], records: &Rec) -> R<Option<(Text, i128, Text)>> {
    Ok(raw_store(text, records)?.map(|(p, o, v)| (p, o, word_value(&v))))
}

// ---- expressions ------------------------------------------------------------------------------------------------

pub(crate) fn wrapped(e: &[char]) -> bool {
    if e.first() != Some(&'(') {
        return false;
    }
    let mut depth = 0i64;
    for (i, &c) in e.iter().enumerate() {
        depth += (c == '(') as i64;
        depth -= (c == ')') as i64;
        if depth == 0 {
            return i == e.len() - 1;
        }
    }
    false
}

pub(crate) fn primary(e: &[char]) -> bool {
    let mut depth = 0i64;
    for (i, &c) in e.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 && "+-*/%&|^<>=?:,".contains(c) && i > 0 {
            let head = st(strip(&e[..i]));
            if !["-", "~", "!", "*", "&"].contains(&head.as_str()) {
                return false;
            }
        }
    }
    true
}

pub(crate) fn cstrip(e: &[char]) -> Text {
    let mut e = strip(e).to_vec();
    let cast = re(r"^\(\s*(?:(?:unsigned|signed)\s+)?(?:s32|u32|int|long|unsigned|s16|u16|short)\s*\)\s*");
    loop {
        if wrapped(&e) {
            e = strip(&e[1..e.len() - 1]).to_vec();
        } else if let Some(m) = cast.match_at(&e, 0) {
            let end = m[1].unwrap();
            if e.len() > end && primary(&e[end..]) {
                e = strip(&e[end..]).to_vec();
            } else {
                return e;
            }
        } else {
            return e;
        }
    }
}

/// `_split(e, op)`: e split on a top-level binary `op`, each part stripped.
fn split(e: &[char], op: &str) -> Vec<Text> {
    let op = ch(op);
    let (mut parts, mut depth, mut start, mut i) = (vec![], 0i64, 0usize, 0usize);
    while i < e.len() {
        let c = e[i];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 && e[i..].starts_with(&op) {
            let before = if i >= 1 { Some(e[i - 1]) } else { None };
            let after = e.get(i + op.len()).copied();
            if op.len() == 1 && (before == Some(op[0]) || after == Some(op[0]) || after == Some('=')) {
                i += 1;
                continue;
            }
            parts.push(e[start..i].to_vec());
            start = i + op.len();
            i = start;
            continue;
        }
        i += 1;
    }
    parts.push(e[start.min(e.len())..].to_vec());
    parts.into_iter().map(|p| strip(&p).to_vec()).collect()
}

fn numeric(e: &[char]) -> R<Option<i128>> {
    let e = cstrip(e);
    match full(r"(0[xX][0-9a-fA-F]+|\d+)[uUlL]*", &e) {
        Some(m) => Ok(Some(digits_ok(group(&e, &m, 1))? & 0xFFFFFFFF)),
        None => Ok(None),
    }
}

fn mask(value: i128) -> Option<(i128, i128)> {
    if value <= 0 {
        return None;
    }
    let shift = value.trailing_zeros() as i128;
    let run = value >> shift;
    if run & (run + 1) == 0 {
        Some((shift, 128 - run.leading_zeros() as i128))
    } else {
        None
    }
}

fn paren(e: &[char]) -> Text {
    if full(&format!(r"{IDENT}|{NUMBER}"), e).is_some() || wrapped(e) {
        e.to_vec()
    } else {
        cat(&[&ch("("), e, &ch(")")])
    }
}

pub(crate) fn ors(e: &[char]) -> Vec<Text> {
    let mut out = vec![];
    for part in split(&cstrip(e), "|") {
        let inner = cstrip(&part);
        if split(&inner, "|").len() > 1 {
            out.extend(ors(&inner));
        } else {
            out.push(part);
        }
    }
    out
}

struct Term {
    text: Text,
    shift: i128,
    width: Option<i128>,
}

fn terms(e: &[char]) -> R<Option<(i128, Vec<Term>)>> {
    let (mut constant, mut out) = (0i128, vec![]);
    for part in ors(e) {
        if let Some(n) = numeric(&part)? {
            constant |= n;
            continue;
        }
        let mut part = cstrip(&part);
        let (mut shift, mut width) = (0i128, None);
        let pieces = split(&part, "<<");
        let mut done = false;
        if pieces.len() == 2 {
            if let Some(k) = numeric(&pieces[1])? {
                part = cstrip(&pieces[0]);
                shift = k;
                done = true;
            }
        }
        if !done {
            let pieces = split(&part, "*");
            if pieces.len() == 2 {
                if let Some(k) = numeric(&pieces[1])? {
                    if k > 1 && k & (k - 1) == 0 && split(&cstrip(&pieces[0]), "&").len() == 2 {
                        part = cstrip(&pieces[0]);
                        shift = 128 - k.leading_zeros() as i128 - 1;
                    }
                }
            }
        }
        let pieces = split(&part, "&");
        if pieces.len() == 2 {
            if let Some(n) = numeric(&pieces[1])? {
                if let Some((low, w)) = mask(n) {
                    width = Some(w);
                    let inner = cstrip(&pieces[0]);
                    if low != 0 && shift != 0 {
                        return Ok(None);
                    }
                    if low != 0 {
                        part = cat(&[&paren(&inner), &fm(format!(" >> {low}"))]);
                        shift = low;
                    } else {
                        part = inner;
                    }
                }
            }
        }
        out.push(Term { text: part, shift, width });
    }
    Ok(Some((constant, out)))
}

// ---- commands ---------------------------------------------------------------------------------------------------

#[derive(Clone)]
enum Val {
    I(i128),
    T(Text),
}
type Fields = Vec<(&'static str, Val)>;
type Spec = [(&'static str, i128, i128)];

fn pick<'a>(f: &'a Fields, k: &str) -> &'a Val {
    &f.iter().find(|(n, _)| *n == k).unwrap().1
}
fn arg(v: &Val) -> Text {
    match v {
        Val::T(t) => t.clone(),
        Val::I(i) => if *i > 9 { fm(format!("{i:#x}")) } else { fm(i.to_string()) },
    }
}
fn argk(f: &Fields, k: &str) -> Text {
    arg(pick(f, k))
}
fn plus(v: &Val, k: i128) -> Val {
    match v {
        Val::I(i) => Val::I(i + k),
        Val::T(t) => Val::T(cat(&[&paren(t), &fm(format!(" + {k}"))])),
    }
}
fn truthy(v: &Val) -> bool {
    match v {
        Val::I(i) => *i != 0,
        Val::T(t) => !t.is_empty(),
    }
}

fn fields(word: &[char], spec: &Spec, masked: Masked) -> R<Option<Fields>> {
    let Some((constant, terms)) = terms(word)? else { return Ok(None) };
    let (mut out, mut covered): (Fields, i128) = (vec![], 0);
    for &(name, shift, width) in spec {
        let m = ((1i128 << width) - 1) << shift;
        covered |= m;
        out.push((name, Val::I((constant & m) >> shift)));
    }
    if constant & !covered & 0xFFFFFFFF != 0 {
        return Ok(None);
    }
    let mut taken: Vec<&str> = vec![];
    for t in terms {
        let (mut text, mut shift) = (t.text, t.shift);
        let mut field = spec.iter().find(|f| f.1 == shift && !taken.contains(&f.0));
        if field.is_none() && t.width.is_none() {
            field = spec.iter().find(|f| f.1 < shift && f.1 + f.2 == 32 && !taken.contains(&f.0));
            if let Some(f) = field {
                text = cat(&[&paren(&text), &fm(format!(" << {}", shift - f.1))]);
                shift = f.1;
            }
        }
        let Some(&(name, _, size)) = field else { return Ok(None) };
        if truthy(pick(&out, name)) {
            return Ok(None);
        }
        match t.width {
            None => {
                if shift + size < 32 && !masked(&text, size)? {
                    return Ok(None);
                }
            }
            Some(w) if w > size => return Ok(None),
            Some(w) if w < size => text = cat(&[&paren(&text), &fm(format!(" & {:#x}", (1i128 << w) - 1))]),
            _ => {}
        }
        for e in out.iter_mut() {
            if e.0 == name {
                e.1 = Val::T(text.clone());
            }
        }
        taken.push(name);
    }
    Ok(Some(out))
}

const COLOR: &Spec = &[("r", 24, 8), ("g", 16, 8), ("b", 8, 8), ("a", 0, 8)];
const TILE_W1: &Spec = &[("tile", 24, 3), ("palette", 20, 4), ("cmt", 18, 2), ("maskt", 14, 4), ("shiftt", 10, 4), ("cms", 8, 2), ("masks", 4, 4), ("shifts", 0, 4)];
const RECT_W0: &Spec = &[("op", 24, 8), ("uls", 12, 12), ("ult", 0, 12)];
const RECT_W1: &Spec = &[("tile", 24, 3), ("lrs", 12, 12), ("lrt", 0, 12)];

fn sync(op: i128) -> Option<&'static str> {
    match op {
        0xE6 => Some("gDPLoadSync"),
        0xE7 => Some("gDPPipeSync"),
        0xE8 => Some("gDPTileSync"),
        0xE9 => Some("gDPFullSync"),
        _ => None,
    }
}

fn decode(op: i128, w0: &[char], w1: &[char], masked: Masked) -> R<Option<Cmd>> {
    let (n0, n1) = (numeric(w0)?, numeric(w1)?);
    if let Some(name) = sync(op) {
        if n0 == Some(op << 24) && n1 == Some(0) {
            return Ok(Some((name, vec![])));
        }
    }
    if op == 0xDE && (n0 == Some(0xDE000000) || n0 == Some(0xDE010000)) {
        return Ok(Some((if n0 == Some(0xDE000000) { "gSPDisplayList" } else { "gSPBranchList" }, vec![cstrip(w1)])));
    }
    if op == 0xDF && n0 == Some(0xDF000000) && n1 == Some(0) {
        return Ok(Some(("gSPEndDisplayList", vec![])));
    }
    if op == 0xFE && n0 == Some(0xFE000000) {
        return Ok(Some(("gDPSetDepthImage", vec![cstrip(w1)])));
    }
    if op == 0xF7 && n0 == Some(0xF7000000) {
        return Ok(Some(("gDPSetFillColor", vec![cstrip(w1)])));
    }
    if op == 0xF6 {
        if let Some(a) = fields(w0, &[("op", 24, 8), ("lrx", 14, 10), ("lry", 2, 10)], masked)? {
            if let Some(b) = fields(w1, &[("ulx", 14, 10), ("uly", 2, 10)], masked)? {
                if !(n1.is_some() && n1.unwrap() & 0xFF000003 != 0) {
                    return Ok(Some(("gDPFillRectangle", vec![argk(&b, "ulx"), argk(&b, "uly"), argk(&a, "lrx"), argk(&a, "lry")])));
                }
            }
        }
    }
    if op == 0xFC {
        if let Some(a) = fields(w0, &[("op", 24, 8), ("muxs0", 0, 24)], masked)? {
            return Ok(Some(("gDPSetCombine", vec![argk(&a, "muxs0"), cstrip(w1)])));
        }
    }
    if (op == 0xE2 || op == 0xE3) && n0.is_some() {
        let n0 = n0.unwrap();
        let length = (n0 & 0xFF) + 1;
        let shift = 32 - ((n0 >> 8) & 0xFF) - length;
        if shift >= 0 && n0 & 0x00FF0000 == 0 {
            return Ok(Some(("gSPSetOtherMode", vec![fm(format!("{op:#x}")), fm(shift.to_string()), fm(length.to_string()), cstrip(w1)])));
        }
        return Ok(None);
    }
    if op == 0xFD || op == 0xFF {
        if let Some(a) = fields(w0, &[("op", 24, 8), ("fmt", 21, 3), ("siz", 19, 2), ("width", 0, 12)], masked)? {
            if let Some(b) = fields(w1, &[("i", 0, 32)], masked)? {
                let name = if op == 0xFD { "gDPSetTextureImage" } else { "gDPSetColorImage" };
                return Ok(Some((name, vec![argk(&a, "fmt"), argk(&a, "siz"), arg(&plus(pick(&a, "width"), 1)), argk(&b, "i")])));
            }
        }
    }
    if op == 0xF5 {
        if let Some(a) = fields(w0, &[("op", 24, 8), ("fmt", 21, 3), ("siz", 19, 2), ("line", 9, 9), ("tmem", 0, 9)], masked)? {
            if let Some(b) = fields(w1, TILE_W1, masked)? {
                let mut v: Vec<Text> = ["fmt", "siz", "line", "tmem"].iter().map(|k| argk(&a, k)).collect();
                v.extend(TILE_W1.iter().map(|f| argk(&b, f.0)));
                return Ok(Some(("gDPSetTile", v)));
            }
        }
    }
    if op == 0xF2 || op == 0xF4 || op == 0xF3 {
        let mut spec0: Vec<(&'static str, i128, i128)> = vec![("op", 24, 8)];
        spec0.extend_from_slice(&RECT_W0[1..]);
        if let Some(a) = fields(w0, &spec0, masked)? {
            if op == 0xF3 {
                let b = fields(w1, &[("tile", 24, 3), ("lrs", 12, 12), ("dxt", 0, 12)], masked)?;
                if let Some(b) = b {
                    if let Val::I(l) = pick(&b, "lrs") {
                        if *l <= 0x7FF {
                            return Ok(Some(("gDPLoadBlock", vec![argk(&b, "tile"), argk(&a, "uls"), argk(&a, "ult"), argk(&b, "lrs"), argk(&b, "dxt")])));
                        }
                    }
                }
                return Ok(None);
            }
            if let Some(b) = fields(w1, RECT_W1, masked)? {
                let name = if op == 0xF2 { "gDPSetTileSize" } else { "gDPLoadTile" };
                return Ok(Some((name, vec![argk(&b, "tile"), argk(&a, "uls"), argk(&a, "ult"), argk(&b, "lrs"), argk(&b, "lrt")])));
            }
            return Ok(None);
        }
    }
    if op == 0xF0 && n0 == Some(0xF0000000) {
        if let Some(b) = fields(w1, &[("tile", 24, 3), ("count", 14, 10)], masked)? {
            return Ok(Some(("gDPLoadTLUTCmd", vec![argk(&b, "tile"), argk(&b, "count")])));
        }
    }
    if op == 0xFA {
        if let Some(a) = fields(w0, &[("op", 24, 8), ("m", 8, 8), ("l", 0, 8)], masked)? {
            if let Some(b) = fields(w1, COLOR, masked)? {
                let mut v = vec![argk(&a, "m"), argk(&a, "l")];
                v.extend(COLOR.iter().map(|f| argk(&b, f.0)));
                return Ok(Some(("gDPSetPrimColor", v)));
            }
        }
    }
    let color = match op {
        0xFB => Some("gDPSetEnvColor"),
        0xF9 => Some("gDPSetBlendColor"),
        0xF8 => Some("gDPSetFogColor"),
        _ => None,
    };
    if let Some(name) = color {
        if n0 == Some(op << 24) {
            if let Some(b) = fields(w1, COLOR, masked)? {
                return Ok(Some((name, COLOR.iter().map(|f| argk(&b, f.0)).collect())));
            }
        }
    }
    if op == 0xD7 {
        if let Some(a) = fields(w0, &[("op", 24, 8), ("bowtie", 16, 8), ("level", 11, 3), ("tile", 8, 3), ("on", 1, 7)], masked)? {
            if matches!(pick(&a, "bowtie"), Val::I(0)) {
                if let Some(b) = fields(w1, &[("s", 16, 16), ("t", 0, 16)], masked)? {
                    return Ok(Some(("gSPTexture", vec![argk(&b, "s"), argk(&b, "t"), argk(&a, "level"), argk(&a, "tile"), argk(&a, "on")])));
                }
            }
        }
    }
    Ok(None)
}

fn opcode(w0: &[char]) -> R<Option<i128>> {
    let Some((constant, terms)) = terms(w0)? else { return Ok(None) };
    if terms.iter().any(|t| t.shift + t.width.unwrap_or(32 - t.shift) > 24) {
        return Ok(None);
    }
    Ok(Some(constant >> 24))
}

fn rectangle(c: &[(Text, Text)], masked: Masked) -> R<Option<Cmd>> {
    let ((w0, w1), (h0, h1), (g0, g1)) = (&c[0], &c[1], &c[2]);
    let op = match numeric(w0)? {
        Some(n) => Some(n >> 24),
        None => opcode(w0)?,
    };
    let halves = (numeric(h0)?, numeric(g0)?);
    let f3d = halves == (Some(0xB4000000), Some(0xB3000000));
    if !(op == Some(0xE4) || op == Some(0xE5)) || !(halves == (Some(0xE1000000), Some(0xF1000000)) || f3d) {
        return Ok(None);
    }
    let a = fields(w0, &[("op", 24, 8), ("xh", 12, 12), ("yh", 0, 12)], masked)?;
    let b = fields(w1, &[("tile", 24, 3), ("xl", 12, 12), ("yl", 0, 12)], masked)?;
    let cc = fields(h1, &[("s", 16, 16), ("t", 0, 16)], masked)?;
    let d = fields(g1, &[("dsdx", 16, 16), ("dtdy", 0, 16)], masked)?;
    let (Some(a), Some(b), Some(cc), Some(d)) = (a, b, cc, d) else { return Ok(None) };
    let name = match (op == Some(0xE4), f3d) {
        (true, false) => "gSPTextureRectangle",
        (false, false) => "gSPTextureRectangleFlip",
        (true, true) => "gSPTextureRectangleF3D",
        (false, true) => "gSPTextureRectangleFlipF3D",
    };
    Ok(Some((name, vec![argk(&b, "xl"), argk(&b, "yl"), argk(&a, "xh"), argk(&a, "yh"), argk(&b, "tile"), argk(&cc, "s"), argk(&cc, "t"), argk(&d, "dsdx"), argk(&d, "dtdy")])))
}


fn definition(name: &str) -> &'static str {
    DEFINITIONS.iter().find(|d| d.0 == name).unwrap().1
}

pub(crate) fn prelude(used: &[&'static str], header: &[char], source: &[char]) -> Text {
    let mut names: Vec<&'static str> = vec!["_SHIFTL"];
    let mut seen: BTreeSet<&'static str> = BTreeSet::new();
    fn add(name: &'static str, names: &mut Vec<&'static str>, seen: &mut BTreeSet<&'static str>) {
        if let Some(n) = NEEDS.iter().find(|n| n.0 == name) {
            for d in n.1 {
                add(d, names, seen);
            }
        }
        if !seen.contains(name) {
            seen.insert(name);
            names.push(name);
        }
    }
    for n in used {
        add(n, &mut names, &mut seen);
    }
    let mut lines: Vec<String> = vec![];
    if re(r"\bGfx\b").search(&cat(&[header, source]), 0).is_none() {
        lines.push(GFX.to_string());
    }
    let mut once: Vec<&str> = vec![];
    for n in names {
        if !once.contains(&n) {
            once.push(n);
        }
    }
    for n in once {
        lines.push(format!("#ifndef {n}\n{}\n#endif", definition(n)));
    }
    fm(format!("{}\n", lines.join("\n")))
}

pub(crate) fn macros(commands: &[(Text, Text)], masked: Masked, raw: bool) -> R<Vec<Cmd>> {
    let (mut out, mut i) = (vec![], 0);
    while i < commands.len() {
        let (w0, w1) = &commands[i];
        let mut found = None;
        if !raw {
            if i + 2 < commands.len() {
                if let Some(f) = rectangle(&commands[i..i + 3], masked)? {
                    out.push(f);
                    i += 3;
                    continue;
                }
            }
            if let Some(op) = opcode(w0)? {
                found = decode(op, w0, w1, masked)?;
            }
        }
        out.push(found.unwrap_or(("gRawWords", vec![cstrip(w0), cstrip(w1)])));
        i += 1;
    }
    Ok(out)
}

// ---- runs -------------------------------------------------------------------------------------------------------

fn depths_of(clean: &[char], start: usize, end: usize) -> Vec<i64> {
    let mut depth = 0i64;
    (start..end)
        .map(|i| {
            depth += (clean[i] == '{') as i64;
            depth -= (clean[i] == '}') as i64;
            depth
        })
        .collect()
}

#[derive(Clone)]
enum Base {
    Root,
    From(Text, i128),
}

struct Run {
    base: Vec<(Text, Base)>,
    statements: Vec<usize>,
    stores: Vec<((Text, i128), Vec<(usize, Text)>)>,
    advances: Vec<(usize, Text, i128)>,
    until: Vec<(Text, usize)>,
    names: BTreeSet<Text>,
    /// What the cursor held at each read `plan` released from the end of the run (`release_tail_reads`).
    released: Vec<Base>,
}

struct Resolved {
    statements: Vec<usize>,
    commands: Vec<(Text, Text)>,
    locals: BTreeMap<Text, Option<usize>>,
    stored: Vec<(usize, Text)>,
    /// The statement of each command's later word, which says where an interleaved statement stood among them.
    written: Vec<usize>,
    /// The cursor was read above the block that holds every store (`hoisted`).
    hoisted: bool,
    /// The statement of each command's earlier word.
    begun: Vec<usize>,
    /// Each cursor publication: its statement and the bytes it publishes past the read.
    advanced: Vec<(usize, i128)>,
    /// The packets before a guard, when the rest of the run stands inside it (`guarded_tail`).
    split: Option<usize>,
}

fn owner(runs: &[Run], live: &HashMap<Text, Text>, name: &[char]) -> Option<(usize, Text)> {
    let key = live.get(name)?;
    runs.iter().position(|r| r.base.iter().any(|(k, _)| k == key)).map(|i| (i, key.clone()))
}

fn set_until(run: &mut Run, name: &[char], at: usize) {
    if let Some(e) = run.until.iter_mut().find(|e| e.0 == name) {
        e.1 = at;
    } else {
        run.until.push((name.to_vec(), at));
    }
}

fn int0(t: &[char]) -> R<i128> {
    number(t)
}

fn plan(clean: &[char], spans: &[Span], cursor: &[char], size: i128, records: &Rec, start: usize) -> R<Vec<Resolved>> {
    let c = esc(cursor);
    let read = re(&format!(r"({IDENT})\s*=\s*{c}\s*;\Z"));
    let write = re(&format!(r"{c}\s*=\s*({IDENT})\s*(?:\+\s*({NUMBER})\s*)?;\Z"));
    let mention = re(&format!(r"\b{c}\b"));
    let derived = re(&format!(r"({IDENT})\s*=\s*({IDENT})\s*\+\s*({NUMBER})\s*;\Z"));
    let leaves = re(r"\b(?:goto|return|case|default|break|continue)\b");
    let call = call_re();
    let depths = depths_of(clean, start, spans.last().map_or(start, |s| s.1));
    let level = |i: usize| depths[spans[i].0 - start];
    let mut runs: Vec<Run> = vec![];
    let mut last: Option<(usize, Base, usize)> = None;
    let mut live: HashMap<Text, Text> = HashMap::new();
    for (index, &(a, b)) in spans.iter().enumerate() {
        let text = &clean[a..b];
        if leaves.search(text, 0).is_some() {
            last = None;
        }
        if let Some(hit) = read.match_at(text, 0) {
            let x = group(text, &hit, 1).to_vec();
            if let Some((r, _)) = owner(&runs, &live, &x) {
                set_until(&mut runs[r], &x, a);
            }
            let key = fm(format!("{}#{}", st(&x), index));
            live.insert(x.clone(), key.clone());
            let cont = match &last {
                Some((_, _, li)) => level(*li) == level(index) && depths[spans[*li].0 - start..a - start].iter().min().unwrap() >= &level(index),
                None => false,
            };
            if cont {
                let (r, origin, _) = last.clone().unwrap();
                runs[r].base.push((key, origin));
                runs[r].statements.push(index);
            } else {
                runs.push(Run { base: vec![(key, Base::Root)], statements: vec![index], stores: vec![], advances: vec![], until: vec![], names: BTreeSet::from([x.clone()]), released: vec![] });
            }
            let (r, _) = owner(&runs, &live, &x).unwrap();
            runs[r].names.insert(x);
            continue;
        }
        if let Some(d) = derived.match_at(text, 0) {
            let (y, x) = (group(text, &d, 1).to_vec(), group(text, &d, 2).to_vec());
            if y != cursor {
                if let Some((r, parent)) = owner(&runs, &live, &x) {
                    if let Some((p, _)) = owner(&runs, &live, &y) {
                        set_until(&mut runs[p], &y, a);
                    }
                    let key = fm(format!("{}#{}", st(&y), index));
                    live.insert(y.clone(), key.clone());
                    runs[r].base.push((key, Base::From(parent, int0(group(text, &d, 3))?)));
                    runs[r].names.insert(y);
                    runs[r].statements.push(index);
                }
                continue;
            }
        }
        if let Some((pointer, offset, value)) = store(text, records)? {
            if let Some((r, key)) = owner(&runs, &live, &pointer) {
                let slot = (key, offset);
                if let Some(e) = runs[r].stores.iter_mut().find(|e| e.0 == slot) {
                    e.1.push((index, value));
                } else {
                    runs[r].stores.push((slot, vec![(index, value)]));
                }
                runs[r].statements.push(index);
                continue;
            }
        }
        if let Some(w) = write.match_at(text, 0) {
            let p = group(text, &w, 1).to_vec();
            let Some((r, key)) = owner(&runs, &live, &p) else {
                last = None;
                continue;
            };
            let k = if w[4].is_some() { int0(group(text, &w, 2))? } else { 0 };
            runs[r].advances.push((index, key.clone(), k));
            runs[r].statements.push(index);
            last = Some((r, Base::From(key, k), index));
            continue;
        }
        if mention.search(text, 0).is_some() || call.search(text, 0).is_some() {
            last = None;
        }
    }
    for run in &mut runs {
        release_tail_reads(run, clean, spans, &read);
    }
    let mut out = vec![];
    for run in &runs {
        let mut scales = vec![1i128];
        if size != 1 {
            scales.push(size);
        }
        for scale in scales {
            if let Some(resolved) = resolve(run, scale) {
                out.push(resolved);
                break;
            }
        }
    }
    Ok(out)
}

/// A cursor read after the run's last store and publication that nothing is stored or published through
/// (`_cur1 = cursor; *out = _cur1;`, the write-back of a function handed a `Gfx **`) is not the run's: it stays where
/// it is and reads the cursor the packets left, so its local may be used elsewhere. `resolve` checks that the cursor
/// then held the run's whole length.
fn release_tail_reads(run: &mut Run, clean: &[char], spans: &[Span], read: &Regex) {
    loop {
        let Some(&last) = run.statements.iter().max() else { return };
        let ends = fm(format!("#{last}"));
        let Some(at) = run.base.iter().position(|(k, b)| matches!(b, Base::From(..)) && k.ends_with(&ends)) else { return };
        let key = run.base[at].0.clone();
        let used = run.stores.iter().any(|((p, _), _)| *p == key) || run.advances.iter().any(|(_, p, _)| *p == key) || run.base.iter().any(|(_, b)| matches!(b, Base::From(p, _) if *p == key));
        if used || read.match_at(&clean[spans[last].0..spans[last].1], 0).is_none() {
            return;
        }
        let (_, base) = run.base.remove(at);
        run.statements.retain(|&i| i != last);
        let name = key[..key.len() - ends.len()].to_vec();
        let prefix = cat(&[&name, &ch("#")]);
        if !run.base.iter().any(|(k, _)| k.starts_with(&prefix)) {
            run.names.remove(&name);
            run.until.retain(|u| u.0 != name);
        }
        run.released.push(base);
    }
}

fn call_re() -> Regex {
    re(&format!(r"\b(?!(?:if|while|for|switch|return|sizeof|M2C_FIELD)\b)(?!__repair)({IDENT})\s*\("))
}

fn offset_of(run: &Run, name: &[char], scale: i128, depth: usize) -> Option<i128> {
    let base = &run.base.iter().find(|(k, _)| k == name)?.1;
    match base {
        Base::Root => Some(0),
        Base::From(parent, k) => {
            if depth > 32 {
                return None;
            }
            Some(offset_of(run, parent, scale, depth + 1)? + k * scale)
        }
    }
}

fn resolve(run: &Run, scale: i128) -> Option<Resolved> {
    let mut words: BTreeMap<i128, (usize, Text)> = BTreeMap::new();
    for ((pointer, offset), hits) in &run.stores {
        // one literal stored twice into a word (a draft that repeats `g[1].words.w1 = 0;`) is one store, the later one
        let repeated = hits.len() > 1 && hits.iter().all(|h| h.1 == hits[0].1) && matches!(numeric(&hits[0].1), Ok(Some(_)));
        if (hits.len() != 1 && !repeated) || offset.rem_euclid(4) != 0 {
            return None;
        }
        words.insert(offset_of(run, pointer, scale, 0)? + offset, hits[hits.len() - 1].clone());
    }
    let mut totals = vec![];
    for (_, p, k) in &run.advances {
        totals.push(offset_of(run, p, scale, 0)? + k * scale);
    }
    if words.is_empty() || totals.is_empty() {
        return None;
    }
    let max = *totals.iter().max().unwrap();
    for base in &run.released {
        let Base::From(parent, k) = base else { return None };
        if offset_of(run, parent, scale, 0)? + k * scale != max {
            return None;
        }
    }
    let count = max.div_euclid(8);
    if max.rem_euclid(8) != 0 || words.len() as i128 != count * 2 || !words.keys().enumerate().all(|(i, k)| *k == i as i128 * 4) || totals.iter().any(|t| t.rem_euclid(8) != 0) {
        return None;
    }
    let commands = (0..count).map(|k| (words[&(8 * k)].1.clone(), words[&(8 * k + 4)].1.clone())).collect();
    let begun = (0..count).map(|k| words[&(8 * k)].0.min(words[&(8 * k + 4)].0)).collect();
    let advanced = run.advances.iter().map(|a| a.0).zip(totals.iter().copied()).collect();
    let written = (0..count).map(|k| words[&(8 * k)].0.max(words[&(8 * k + 4)].0)).collect();
    let mut statements = run.statements.clone();
    statements.sort();
    statements.dedup();
    let locals = run.names.iter().map(|n| (n.clone(), run.until.iter().find(|u| &u.0 == n).map(|u| u.1))).collect();
    Some(Resolved { statements, commands, locals, stored: run.stores.iter().flat_map(|(_, h)| h.iter().cloned()).collect(), written, hoisted: false, begun, advanced, split: None })
}

fn assigned_re(n: &[char]) -> Regex {
    let e = esc(n);
    re(&format!(r"(?<![\w.>]){e}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.>]){e}\s*(?:\+\+|--)|(?:\+\+|--)\s*{e}\b"))
}

fn movable(clean: &[char], spans: &[Span], run: &Resolved, cursor: &[char], depths: &[i64], offset: usize) -> bool {
    let (first, last) = (run.statements[0], *run.statements.last().unwrap());
    let (lo, hi) = (spans[first].0, spans[last].1);
    let level = depths[spans[first].0 - offset];
    if run.statements.iter().any(|&i| depths[spans[i].0 - offset] != level) {
        return false;
    }
    if *depths[lo - offset..hi - offset].iter().min().unwrap() < level {
        return false;
    }
    let mine: BTreeSet<usize> = run.statements.iter().copied().collect();
    let call = call_re();
    let control = re_m(r"\b(?:goto|return|case|default|break|continue)\b|^\s*\w+\s*:(?!:)");
    let mention = re(&format!(r"\b{}\b", esc(cursor)));
    for index in first..=last {
        if mine.contains(&index) {
            continue;
        }
        let text = &clean[spans[index].0..spans[index].1];
        if call.search(text, 0).is_some() || mention.search(text, 0).is_some() || control.search(text, 0).is_some() {
            return false;
        }
        let head = text.split(|&c| c == '=').next().unwrap();
        if re(r"\*|->|\[").search(head, 0).is_some() && text.contains(&'=') {
            return false;
        }
    }
    if control.search(&clean[lo..hi], 0).is_some() {
        return false;
    }
    let skip = ["M2C_FIELD", "s32", "u32", "u16", "s16", "u8", "s8", "void", "char"];
    let ident = re(IDENT);
    for (index, value) in &run.stored {
        let names: BTreeSet<Text> = ident.find_all(value).iter().map(|m| value[m[0].unwrap()..m[1].unwrap()].to_vec()).filter(|n| !skip.contains(&st(n).as_str())).collect();
        let tail = &clean[spans[*index].1..hi];
        if names.iter().any(|n| assigned_re(n).search(tail, 0).is_some()) {
            return false;
        }
    }
    true
}

/// A run `movable` refuses only because the cursor's read stands above the block that holds its stores and write-back:
/// m2c keeps the read before a guard when the target loads it before the branch. The read stays where it is, so nothing
/// between it and the run may call or name the cursor, and the run itself has to sit flat in its block.
fn hoisted(clean: &[char], spans: &[Span], run: &Resolved, cursor: &[char], depths: &[i64], offset: usize) -> bool {
    let (Some(&read), Some(&first), Some(&last)) = (run.statements.first(), run.statements.get(1), run.statements.last()) else { return false };
    let mention = re(&format!(r"\b{}\b", esc(cursor)));
    if mention.search(&clean[spans[read].0..spans[read].1], 0).is_none() {
        return false;
    }
    let outer = depths[spans[read].0 - offset];
    let inner = depths[spans[first].0 - offset];
    let (lo, hi) = (spans[first].0, spans[last].1);
    if inner <= outer || *depths[spans[read].0 - offset..lo - offset].iter().min().unwrap() < outer || clean[lo..hi].iter().any(|&c| c == '{' || c == '}') {
        return false;
    }
    let call = call_re();
    let control = re_m(r"\b(?:goto|return|case|default|break|continue|for|while|do|switch)\b|^\s*\w+\s*:(?!:)");
    let between = &clean[spans[read].1..lo];
    if call.search(between, 0).is_some() || mention.search(between, 0).is_some() || control.search(between, 0).is_some() {
        return false;
    }
    let tail = Resolved { statements: run.statements[1..].to_vec(), commands: vec![], locals: BTreeMap::new(), stored: run.stored.clone(), written: vec![], hoisted: false, begun: vec![], advanced: vec![], split: None };
    movable(clean, spans, &tail, cursor, depths, offset)
}

/// A run whose first packets stand before a guard and whose last ones inside it, all counted from one cursor read: the
/// number of packets before the guard. Each half has to be movable by itself, the publications before the guard have to
/// end exactly after its packets, and nothing on the way into the block may call or name the cursor.
fn guarded_tail(clean: &[char], spans: &[Span], run: &Resolved, cursor: &[char], depths: &[i64], offset: usize) -> Option<usize> {
    let level = |i: usize| depths[spans[i].0 - offset];
    let outer = level(*run.statements.first()?);
    let at = run.statements.iter().position(|&i| level(i) != outer)?;
    let (head, tail) = run.statements.split_at(at);
    let (first, last) = (tail[0], *tail.last()?);
    let (lo, hi) = (spans[first].0, spans[last].1);
    if level(first) != outer + 1 || clean[lo..hi].iter().any(|&c| c == '{' || c == '}') {
        return None;
    }
    let end = spans[*head.last()?].1;
    let between = &clean[end..lo];
    let call = call_re();
    let control = re_m(r"\b(?:goto|return|case|default|break|continue|for|while|do|switch)\b|^\s*\w+\s*:(?!:)");
    let mention = re(&format!(r"\b{}\b", esc(cursor)));
    if depths[end - offset..lo - offset].iter().any(|&d| d < outer) || call.search(between, 0).is_some() || mention.search(between, 0).is_some() || control.search(between, 0).is_some() {
        return None;
    }
    let count = run.written.iter().take_while(|&&w| w < first).count();
    if count == 0 || count == run.written.len() || run.begun[count..].iter().any(|&b| b < first) {
        return None;
    }
    if run.advanced.iter().filter(|a| a.0 < first).map(|a| a.1).max() != Some(8 * count as i128) {
        return None;
    }
    for half in [head, tail] {
        let part = Resolved {
            statements: half.to_vec(),
            commands: vec![],
            locals: BTreeMap::new(),
            stored: run.stored.iter().filter(|s| half.contains(&s.0)).cloned().collect(),
            written: vec![],
            hoisted: false,
            begun: vec![],
            advanced: vec![],
            split: None,
        };
        if !movable(clean, spans, &part, cursor, depths, offset) {
            return None;
        }
    }
    Some(count)
}

fn private(clean: &[char], spans: &[Span], chosen: &[&Resolved], body: &[char], offset: usize) -> bool {
    let mut rest = body.to_vec();
    let declaration = re(&format!(r"(?:{IDENT}\s+)+\**\s*{IDENT}\s*;\Z"));
    let mut mine: Vec<usize> = chosen.iter().flat_map(|r| r.statements.iter().copied()).collect();
    mine.extend(spans.iter().enumerate().filter(|(_, &(a, b))| declaration.match_at(&clean[a..b], 0).is_some()).map(|(i, _)| i));
    for index in mine {
        let (a, b) = spans[index];
        for p in a - offset..b - offset {
            rest[p] = ' ';
        }
    }
    !chosen.iter().any(|r| {
        r.locals.iter().any(|(name, until)| {
            let end = until.map_or(rest.len(), |u| (u - offset).min(rest.len()));
            re(&format!(r"\b{}\b", esc(name))).search(&rest[..end], 0).is_some()
        })
    })
}

fn load_width(e: &[char]) -> Option<i128> {
    let p = r"^\*\s*\(\s*\(?\s*(u8|u16|unsigned\s+char|unsigned\s+short)\s*\*|^M2C_FIELD\s*\(.*,\s*(u8|u16)\s*\*\s*,\s*[^,]+\)$|^\(\s*(u8|u16|unsigned\s+char|unsigned\s+short)\s*\)";
    let m = re(p).match_at(e, 0)?;
    let kind = (1..=3).find(|&k| m[2 * k].is_some()).map(|k| st(group(e, &m, k)))?;
    Some(if kind == "u8" || kind == "unsigned char" || kind.starts_with("unsigned c") { 8 } else { 16 })
}

fn width(e: &[char], assigned: &dyn Fn(&[char]) -> Vec<Text>, seen: &[Text]) -> R<Option<i128>> {
    let mut e = strip(e).to_vec();
    while wrapped(&e) {
        e = strip(&e[1..e.len() - 1]).to_vec();
    }
    let parts = split(&e, "&");
    if parts.len() > 1 {
        let mut known = vec![];
        for p in &parts {
            let w = match numeric(p)? {
                Some(n) => Some(128 - n.leading_zeros() as i128),
                None => width(p, assigned, seen)?,
            };
            if let Some(w) = w {
                known.push(w);
            }
        }
        return Ok(known.into_iter().min());
    }
    let parts = split(&e, "<<");
    if parts.len() == 2 {
        if let Some(k) = numeric(&parts[1])? {
            return Ok(width(&parts[0], assigned, seen)?.map(|w| w + k));
        }
    }
    if let Some(n) = numeric(&e)? {
        return Ok(Some(128 - n.leading_zeros() as i128));
    }
    if let Some(w) = load_width(&e) {
        return Ok(Some(w));
    }
    if full(IDENT, &e).is_some() && !seen.contains(&e) {
        let values = assigned(&e);
        let mut next = seen.to_vec();
        next.push(e.clone());
        let mut widths = vec![];
        for v in &values {
            widths.push(width(v, assigned, &next)?);
        }
        if !values.is_empty() && widths.iter().all(|w| w.is_some()) {
            return Ok(widths.into_iter().flatten().max());
        }
        return Ok(None);
    }
    Ok(None)
}

pub(crate) fn whole_line(source: &[char], start: usize, end: usize) -> Span {
    let line = (rfind_to(source, '\n', start) + 1) as usize;
    let stop = source[end.min(source.len())..].iter().position(|&c| c == '\n').map_or(source.len(), |p| p + end);
    if !strip(slice(source, line, start)).is_empty() || !strip(slice(source, end, stop)).is_empty() {
        return (start, end);
    }
    (line, (stop + 1).min(source.len()))
}

/// `_match_open`: `Err` for -1 (unbalanced), where Python then slices from the end.
fn match_open(clean: &[char], close: usize) -> R<usize> {
    let mut depth = 0i64;
    for i in (0..=close).rev() {
        depth += (clean[i] == '}') as i64;
        depth -= (clean[i] == '{') as i64;
        if depth == 0 {
            return Ok(i);
        }
    }
    Err(())
}

fn inline(clean: &[char], spans: &[Span], run: &Resolved, others: &BTreeSet<usize>) -> R<(Vec<(Text, Text)>, Vec<usize>)> {
    let (first, last) = (run.statements[0], *run.statements.last().unwrap());
    let mine: BTreeSet<usize> = run.statements.iter().copied().collect();
    let (mut commands, mut removed) = (vec![], vec![]);
    let declaration = re(&format!(r"(?:{IDENT}\s+)+\**\s*{IDENT}\s*;\Z"));
    let ident = re(IDENT);
    for (w0, w1) in &run.commands {
        let mut words = vec![];
        for word in [w0, w1] {
            let mut parts = ors(word);
            for k in 0..parts.len() {
                let name = cstrip(&parts[k]);
                if full(IDENT, &name).is_none() || numeric(&name)?.is_some() {
                    continue;
                }
                let assign = re(&format!(r"{}\s*=(?!=)\s*([^;]+);\Z", esc(&name)));
                let hits: Vec<usize> = (first..=last).filter(|i| !mine.contains(i) && assign.match_at(&clean[spans[*i].0..spans[*i].1], 0).is_some()).collect();
                if hits.len() != 1 {
                    continue;
                }
                let i = hits[0];
                let t = &clean[spans[i].0..spans[i].1];
                let value = strip(group(t, &assign.match_at(t, 0).unwrap(), 1)).to_vec();
                let used = re(&format!(r"(?<![\w.>]){}\b", esc(&name)));
                let mut ok = true;
                for (j, &(a, b)) in spans.iter().enumerate() {
                    let text = &clean[a..b];
                    if j == i || mine.contains(&j) || others.contains(&j) || used.search(text, 0).is_none() || declaration.match_at(text, 0).is_some() {
                        continue;
                    }
                    let good = match assign.match_at(text, 0) {
                        Some(m) => used.search(group(text, &m, 1), 0).is_none(),
                        None => false,
                    };
                    if !good {
                        ok = false;
                        break;
                    }
                }
                let names: BTreeSet<Text> = ident.find_all(&value).iter().map(|m| value[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
                let tail = &clean[spans[i].1..spans[last].1];
                if !ok || names.iter().any(|n| assigned_re(n).search(tail, 0).is_some()) {
                    continue;
                }
                parts[k] = cat(&[&ch("("), &value, &ch(")")]);
                removed.push(i);
            }
            words.push(if parts.len() > 1 { parts.join(&ch(" | ")[..]) } else { parts[0].clone() });
        }
        commands.push((words[0].clone(), words[1].clone()));
    }
    Ok((commands, removed))
}

pub(crate) fn masked_for(clean_body: &[char]) -> impl Fn(&[char], i128) -> R<bool> + '_ {
    move |text: &[char], size: i128| {
        let assigned = |name: &[char]| -> Vec<Text> {
            let r = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*([^;]+);", esc(name)));
            r.find_all(clean_body).iter().map(|m| group(clean_body, m, 1).to_vec()).collect()
        };
        Ok(matches!(width(text, &assigned, &[])?, Some(w) if w <= size))
    }
}

fn distribute(source: &[char], name: &[char], cursor: &[char], records: &Rec) -> R<Text> {
    let Some(part) = view(source, name) else { return Ok(source.to_vec()) };
    let clean = &part.clean;
    let spans = statements(clean, part.opening + 1, part.end - 1);
    for (index, &(a, b)) in spans.iter().enumerate() {
        let Some(found) = store(&clean[a..b], records)? else { continue };
        let j = clean[..a].len() - rstrip(&clean[..a]).len();
        let j = clean[..a].len() - j;
        if j == 0 || clean[j - 1] != '}' {
            continue;
        }
        let j = j - 1;
        let else_open = match_open(clean, j)?;
        let before = rstrip(&clean[..else_open]);
        if !before.ends_with(&ch("else")) {
            continue;
        }
        let before4 = rstrip(&before[..before.len() - 4]);
        if before4.is_empty() || before4[before4.len() - 1] != '}' {
            continue;
        }
        let if_close = before4.len() - 1;
        let if_open = match_open(clean, if_close)?;
        let head = rstrip(&clean[..if_open]);
        if head.last() != Some(&')') || re(r"\belse\s+if\s*\([^{};]*\)\s*$").search(head, 0).is_some() {
            continue;
        }
        let read = re(&format!(r"(?<![\w.>]){}\s*=\s*{}\s*;", esc(&found.0), esc(cursor)));
        let arms = [(if_open, if_close), (else_open, j)];
        if !arms.iter().all(|&(o, c)| read.search(&clean[o..c], 0).is_some()) {
            continue;
        }
        let (mut stores, mut last): (Vec<Span>, usize) = (vec![], index);
        while last < spans.len() {
            let (c, d) = spans[last];
            let hit = store(&clean[c..d], records)?;
            if hit.is_none() || hit.unwrap().0 != found.0 || (!stores.is_empty() && !strip(&clean[spans[last - 1].1..c]).is_empty()) {
                break;
            }
            stores.push((c, d));
            last += 1;
        }
        let text = stores.iter().map(|&(c, d)| source[c..d].to_vec()).collect::<Vec<_>>().join(&ch(" ")[..]);
        let line = (rfind_to(clean, '\n', if_close) + 1) as usize;
        let indent = lead_blank(&clean[line..]).to_vec();
        let mut edits: Vec<Edit> = stores.iter().map(|&(c, d)| (c, d, vec![])).collect();
        for &(_, close) in &arms {
            let rep = if strip(&clean[line..close]).is_empty() { cat(&[&ch("    "), &text, &ch("\n"), &indent]) } else { cat(&[&ch(" "), &text, &ch(" ")]) };
            edits.push((close, close, rep));
        }
        return Ok(edit(source, &edits));
    }
    Ok(source.to_vec())
}

pub(crate) fn arm_stores(source: &[char], name: &[char], records: &Rec) -> R<Text> {
    let Some(part) = view(source, name) else { return Ok(source.to_vec()) };
    let clean = &part.clean;
    let arm = re(r"\bif\s*\(([^{};]*)\)\s*\{([^{};]*;)\s*\}\s*else\s*\{([^{};]*;)\s*\}");
    let mut edits: Vec<Edit> = vec![];
    for m in finditer(&arm, clean, part.opening, part.end) {
        let first = store(strip(group(clean, &m, 2)), records)?;
        let second = store(strip(group(clean, &m, 3)), records)?;
        let (Some(f), Some(s)) = (first, second) else { continue };
        if (&f.0, f.1) != (&s.0, s.1) {
            continue;
        }
        let la = strip(&source[m[4].unwrap()..m[5].unwrap()]).to_vec();
        let ra = strip(&source[m[6].unwrap()..m[7].unwrap()]).to_vec();
        let (lp, rp) = (la.iter().position(|&c| c == '='), ra.iter().position(|&c| c == '='));
        let lhs0 = strip(&la[..lp.unwrap_or(la.len())]).to_vec();
        let rhs0 = strip(&ra[..rp.unwrap_or(ra.len())]).to_vec();
        if lhs0 != rhs0 {
            continue;
        }
        let (Some(lp), Some(rp)) = (lp, rp) else { return Err(()) };
        let condition = strip(&source[m[2].unwrap()..m[3].unwrap()]).to_vec();
        let trim = |t: &[char]| -> Text {
            let mut v = strip(t).to_vec();
            while v.last() == Some(&';') {
                v.pop();
            }
            strip(&v).to_vec()
        };
        let rep = cat(&[&lhs0, &ch(" = ("), &condition, &ch(") ? "), &trim(&la[lp + 1..]), &ch(" : "), &trim(&ra[rp + 1..]), &ch(";")]);
        edits.push((m[0].unwrap(), m[1].unwrap(), rep));
    }
    Ok(if edits.is_empty() { source.to_vec() } else { edit(source, &edits) })
}

const LABELS: &str = r"(?:(?:case\b(?:\((?:[^()]|\([^()]*\))*\)|[^:;?()])*|[A-Za-z_]\w*\s*):(?!:)\s*)+";

fn changes_cursor(text: &[char], cursor: &[char]) -> bool {
    let c = esc(cursor);
    let itself = format!(r"(?:\(\s*{c}\s*\)|(?<![\w.>]){c}\b)");
    let bare = r"(?!\s*(?:\[|\.|->))";
    if re(&format!(r"{itself}\s*(?:\+\+|--)|(?:\+\+|--)\s*{itself}{bare}|(?&)\s*{itself}{bare}")).search(text, 0).is_some() {
        return true;
    }
    let assign = re(&format!(r"(?<![\w.>]){c}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)"));
    assign.find_all(text).iter().any(|m| !rstrip(&text[..m[0].unwrap()]).ends_with(&['*']))
}

/// A run that starts from a pointer the caller handed over, `g = (Gfx *) *arg0; cursor = g + 1;`: the cursor takes the
/// value first and the local reads it back (`cursor = (Gfx *) *arg0; g = cursor;`), which stores the same words and
/// gives the run the cursor read `plan` counts from. Only where the next statement to name the local or the cursor
/// publishes the cursor from that local, with no call, label, jump or brace on the way (a callee could read the cursor).
fn entry_reads(source: &[char], name: &[char], cursor: &[char]) -> R<Text> {
    let Some(part) = view(source, name) else { return Ok(source.to_vec()) };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end - 1);
    let entry = re(&format!(r"({IDENT})\s*=\s*((?:\(\s*{IDENT}\s*\*\s*\)\s*)?\*\s*({IDENT}))\s*;\Z"));
    let control = re_m(r"\b(?:goto|return|case|default|break|continue|for|while|do|switch|if|else)\b|^\s*\w+\s*:(?!:)");
    let call = call_re();
    let spans = statements(clean, start, end);
    let mut edits: Vec<Edit> = vec![];
    for (index, &(a, b)) in spans.iter().enumerate() {
        let text = &clean[a..b];
        let Some(m) = entry.match_at(text, 0) else { continue };
        let (local, value, from) = (group(text, &m, 1), group(text, &m, 2), group(text, &m, 3));
        if local == cursor || from == cursor || from == local {
            continue;
        }
        let named = re(&format!(r"\b(?:{}|{})\b", esc(cursor), esc(local)));
        let publish = re(&format!(r"{}\s*=\s*{}\s*\+\s*(?:{NUMBER})\s*;\Z", esc(cursor), esc(local)));
        let Some(&(na, nb)) = spans[index + 1..].iter().find(|&&(c, d)| named.search(&clean[c..d], 0).is_some()) else { continue };
        let between = &clean[b..na];
        if publish.match_at(&clean[na..nb], 0).is_none() || between.iter().any(|&x| x == '{' || x == '}') || call.search(between, 0).is_some() || control.search(between, 0).is_some() {
            continue;
        }
        let line = (rfind_to(clean, '\n', a) + 1) as usize;
        let lead = lead_blank(&clean[line..a]);
        edits.push((a, b, cat(&[cursor, &ch(" = "), value, &ch(";\n"), lead, local, &ch(" = "), cursor, &ch(";")])));
    }
    Ok(edit(source, &edits))
}

pub(crate) fn explicit_reads(source: &[char], name: &[char], cursor: &[char], kind: &[char]) -> R<Text> {
    let Some(part) = view(source, name) else { return Ok(source.to_vec()) };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end - 1);
    let c = esc(cursor);
    let mention = re(&format!(r"\b{c}\b"));
    let write = re(&format!(r"{c}\s*[+-]?=(?!=)"));
    let labels_re = re(LABELS);
    let call = call_re();
    let own = re(&format!(r"{IDENT}\s*=\s*{c}\s*;\Z"));
    let (mut edits, mut decls, mut current, mut previous): (Vec<Edit>, Vec<Text>, Option<Text>, Option<usize>) = (vec![], vec![], None, None);
    for (a0, b) in statements(clean, start, end) {
        let (mut a, mut text) = (a0, clean[a0..b].to_vec());
        if let Some(p) = previous {
            if re(r"[{}]").search(slice(clean, p, a), 0).is_some() {
                current = None;
            }
        }
        previous = Some(b);
        let labels = labels_re.match_at(&text, 0);
        if let Some(l) = &labels {
            current = None;
            let e = l[1].unwrap();
            a += e;
            text = text[e..].to_vec();
        } else if re(r"case\b").match_at(&text, 0).is_some() {
            return Ok(source.to_vec());
        }
        if write.match_at(&text, 0).is_some() {
            let eq = text.iter().position(|&x| x == '=').unwrap();
            if mention.search(&text[eq + 1..], 0).is_some() {
                return Ok(source.to_vec());
            }
            current = None;
            continue;
        }
        if call.search(&text, 0).is_some() {
            current = None;
            continue;
        }
        if mention.search(&text, 0).is_none() {
            continue;
        }
        if changes_cursor(&text, cursor) || re(r"else\b").match_at(&text, 0).is_some() {
            return Ok(source.to_vec());
        }
        if own.match_at(&text, 0).is_some() {
            current = None;
            continue;
        }
        if current.is_none() {
            let mut pick = None;
            for k in 1..1000 {
                let n = fm(format!("_cur{k}"));
                if !has(clean, &n) && !decls.contains(&n) {
                    pick = Some(n);
                    break;
                }
            }
            let n = pick.ok_or(())?;
            decls.push(n.clone());
            let line = (rfind_to(clean, '\n', a) + 1) as usize;
            let mut indent = lead_blank(slice(clean, line, a)).to_vec();
            if let Some(l) = &labels {
                indent.extend(ch("    "));
                let label = &clean[a - (l[1].unwrap() - l[0].unwrap())..a];
                let from = a - label.len() + rstrip(label).len();
                edits.push((from, a, cat(&[&ch(";\n"), &indent, &n, &ch(" = "), cursor, &ch(";\n"), &indent])));
            } else {
                edits.push((a, a, cat(&[&n, &ch(" = "), cursor, &ch(";\n"), &indent])));
            }
            current = Some(n);
        }
        for m in mention.find_all(&text) {
            edits.push((a + m[0].unwrap(), a + m[1].unwrap(), current.clone().unwrap()));
        }
    }
    if decls.is_empty() {
        return Ok(source.to_vec());
    }
    let decl: Text = decls.iter().flat_map(|d| cat(&[&ch("\n    "), kind, &ch(" *"), d, &ch(";")])).collect();
    edits.push((start, start, decl));
    Ok(edit(source, &edits))
}

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn trim_arguments(source: &[char], name: &[char], cursor: &[char]) -> R<Text> {
    let Some(part) = view(source, name) else { return Ok(source.to_vec()) };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end - 1);
    let spans = statements(clean, start, end);
    let records = records_of(&clean[..part.opening])?;
    let names: BTreeSet<Text> = plan(clean, &spans, cursor, 1, &records, start)?.into_iter().flat_map(|r| r.locals.into_keys()).collect();
    if names.is_empty() {
        return Ok(source.to_vec());
    }
    let call = re(&format!(r"\b({IDENT})\s*\(([^;{{}}]*)\)\s*;"));
    let mut keep: Vec<(Text, usize)> = vec![];
    let skip = ["if", "while", "for", "switch", "return", "sizeof", "M2C_FIELD"];
    let calls = finditer(&call, clean, start, end);
    for m in &calls {
        let f = group(clean, m, 1);
        if skip.contains(&st(f).as_str()) {
            continue;
        }
        let args = split(group(clean, m, 2), ",");
        if let Some(cut) = args.iter().position(|x| idents(x).intersection(&names).next().is_some()) {
            if let Some(e) = keep.iter_mut().find(|e| e.0 == f) {
                e.1 = e.1.min(cut);
            } else {
                keep.push((f.to_vec(), cut));
            }
        }
    }
    keep.retain(|e| e.1 > 0);
    if keep.is_empty() {
        return Ok(source.to_vec());
    }
    let mut edits: Vec<Edit> = vec![];
    for m in &calls {
        let f = group(clean, m, 1);
        if let Some((_, k)) = keep.iter().find(|e| e.0 == f) {
            let args = split(&source[m[4].unwrap()..m[5].unwrap()], ",");
            edits.push((m[4].unwrap(), m[5].unwrap(), args[..(*k).min(args.len())].join(&ch(", ")[..])));
        }
    }
    for (f, k) in &keep {
        let proto = re_m(&format!(r"^([^\n;{{}}()]*\b{}\s*\()([^;(){{}}]*)\)\s*;", esc(f)));
        let head = &clean[..part.opening];
        let Some(found) = proto.search(head, 0) else { return Ok(source.to_vec()) };
        let params = split(&source[found[4].unwrap()..found[5].unwrap()], ",");
        edits.push((found[4].unwrap(), found[5].unwrap(), params[..(*k).min(params.len())].join(&ch(", ")[..])));
    }
    Ok(edit(source, &edits))
}

fn split_reused(source: &[char], name: &[char]) -> R<Text> {
    let Some(part) = view(source, name) else { return Ok(source.to_vec()) };
    if re(r"\b(?:if|else|for|while|do|switch|goto)\b").search(&part.clean[part.opening..part.end], 0).is_some() {
        return Ok(source.to_vec());
    }
    let clean = &part.clean;
    let at = rfind_text(clean, name, part.opening);
    let hs = (rfind_to(clean, '\n', at.max(0) as usize) + 1) as usize;
    let head = &clean[hs..part.end];
    let spans = statements(clean, part.opening + 1, part.end - 1);
    let assign = re(&format!(r"({IDENT})\s*=(?!=)"));
    let declish = re(&format!(r"(?:{IDENT}\s+)+\**\s*{IDENT}\s*;\Z"));
    let (mut names, mut seen, mut edits, mut declared): (Vec<(Text, Text)>, BTreeSet<Text>, Vec<Edit>, Vec<Text>) = (vec![], BTreeSet::new(), vec![], vec![]);
    for (a, b) in spans {
        let text = &clean[a..b];
        let found = assign.match_at(text, 0);
        let kind = match &found {
            Some(f) => {
                let v = group(text, f, 1);
                re(&format!(r"\b((?:unsigned\s+)?(?:char|short|int|long)|[su](?:8|16|32))\s+{}\s*[,;)]", st(v))).search(head, 0)
                    .map(|m| (m[2].unwrap(), m[3].unwrap(), m))
                    .map(|(s, e, _)| head[s..e].to_vec())
            }
            None => None,
        };
        let rhs = found.as_ref().map_or(0, |f| f[1].unwrap());
        let pat = if names.is_empty() { "(?!)".to_string() } else { names.iter().map(|n| esc(&n.0)).collect::<Vec<_>>().join("|") };
        for m in re(&format!(r"(?<![\w.>])(?:{pat})\b")).find_all(&text[rhs..]) {
            let hit = text[rhs + m[0].unwrap()..rhs + m[1].unwrap()].to_vec();
            let to = names.iter().find(|n| n.0 == hit).unwrap().1.clone();
            edits.push((a + rhs + m[0].unwrap(), a + rhs + m[1].unwrap(), to));
        }
        let v = found.as_ref().map(|f| group(text, f, 1).to_vec());
        if let (Some(kind), Some(v)) = (&kind, &v) {
            if seen.contains(v) {
                let new = cat(&[v, &fm(format!("_w{}", declared.len() + 2))]);
                if has(clean, &new) {
                    return Ok(source.to_vec());
                }
                if let Some(e) = names.iter_mut().find(|n| &n.0 == v) {
                    e.1 = new.clone();
                } else {
                    names.push((v.clone(), new.clone()));
                }
                declared.push(cat(&[&ch("\n    "), kind, &ch(" "), &new, &ch(";")]));
                edits.push((a, a + v.len(), new));
                if declish.match_at(text, 0).is_none() {
                    seen.extend(idents(&text[rhs..]));
                }
                continue;
            }
        }
        if let Some(v) = &v {
            if let Some(n) = names.iter().find(|n| &n.0 == v) {
                edits.push((a, a + v.len(), n.1.clone()));
            }
        }
        if declish.match_at(text, 0).is_none() {
            seen.extend(idents(&text[rhs..]));
        }
    }
    if declared.is_empty() {
        return Ok(source.to_vec());
    }
    edits.push((part.opening + 1, part.opening + 1, declared.concat()));
    Ok(edit(source, &edits))
}

fn parameter_cursor(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if has(source, &ch(PARAMETER_CURSOR)) {
        return Ok(vec![]);
    }
    let source = split_reused(source, name)?;
    let part = view(&source, name).ok_or(())?;
    let at = rfind_text(&part.clean, name, part.opening);
    let head = (rfind_to(&part.clean, '\n', at.max(0) as usize) + 1) as usize;
    let mut result = vec![];
    let pr = re(&format!(r"(?:void|s32|u32|int|Gfx)\s*\*\s*\*\s*({IDENT})\s*(?=[,)])"));
    for found in finditer(&pr, &part.clean, head, part.opening) {
        let param = group(&part.clean, &found, 1).to_vec();
        let deref = format!(r"\*\s*{}\b", esc(&param));
        let body = &part.clean[part.opening..part.end];
        if re(&format!(r"\b{IDENT}\s*=\s*{deref}\s*;")).search(body, 0).is_none() || re(&format!(r"{deref}\s*=(?!=)")).search(body, 0).is_none() {
            continue;
        }
        let mut edits: Vec<Edit> = re(&format!(r"(?<![\w)\]]){deref}|(?<=[=(,] ){deref}"))
            .find_all(body)
            .iter()
            .map(|m| (part.opening + m[0].unwrap(), part.opening + m[1].unwrap(), ch(PARAMETER_CURSOR)))
            .collect();
        edits.push((head, head, fm(format!("extern void *{PARAMETER_CURSOR};\n"))));
        let shadow = edit(&source, &edits);
        let found_variants = variants_inner(&shadow, name, header)?;
        for wanted in [&[LOCAL_FAMILY, LOCAL_RUN_FAMILY][..], &[FAMILY], &[RAW_FAMILY]] {
            for (family, text) in &found_variants {
                if !wanted.contains(&family.as_str()) {
                    continue;
                }
                let text = replace_all(text, &fm(format!("extern Gfx *{PARAMETER_CURSOR};\n")), &[]);
                result.push((PARAMETER_FAMILY.to_string(), replace_all(&text, &ch(PARAMETER_CURSOR), &cat(&[&ch("(*(Gfx **) "), &param, &ch(")")]))));
            }
        }
    }
    Ok(result)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let head = &part.clean[..part.opening];
    let records = records_of(head)?;
    let pointer = re_m(&format!(r"^[ \t]*extern\s+(void|char|s8|u8|s32|u32|int|unsigned|Gfx)\s*\*\s*(?:volatile\s+)?({IDENT})\s*;"));
    let pointers = finditer(&pointer, head, 0, head.len());
    let mut source = source.to_vec();
    for p in &pointers {
        let cursor = group(head, p, 2);
        source = entry_reads(&source, name, cursor)?;
        source = distribute(&source, name, cursor, &records)?;
        let armed = arm_stores(&source, name, &records)?;
        source = explicit_reads(&armed, name, cursor, group(head, p, 1))?;
    }
    let mut result = variants_inner(&source, name, header)?;
    for p in &pointers {
        let trimmed = trim_arguments(&source, name, group(head, p, 2))?;
        if trimmed != source {
            let room = LIMIT.saturating_sub(result.len());
            let more: Vec<(String, Text)> = variants_inner(&trimmed, name, header)?.into_iter().filter(|(f, _)| f == FAMILY).map(|(_, t)| (TRIM_FAMILY.to_string(), t)).take(room).collect();
            result.extend(more);
        }
    }
    let room = LIMIT.saturating_sub(result.len());
    let more: Vec<(String, Text)> = parameter_cursor(&source, name, header)?.into_iter().take(room).collect();
    result.extend(more);
    Ok(result)
}

pub fn variants_inner(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end - 1);
    let spans = statements(clean, start, end);
    let body = &clean[start..end];
    let depths = depths_of(clean, start, end);
    let head = &clean[..part.opening];
    let records = records_of(head)?;
    let masked = masked_for(body);
    let mut result: Vec<(String, Text)> = vec![];
    let pointer = re_m(&format!(r"^[ \t]*extern\s+(void|char|s8|u8|s32|u32|int|unsigned|Gfx)\s*\*\s*(?:volatile\s+)?({IDENT})\s*;"));
    for p in finditer(&pointer, head, 0, head.len()) {
        let cursor = group(head, &p, 2).to_vec();
        let size = match st(group(head, &p, 1)).as_str() {
            "s32" | "u32" | "int" | "unsigned" => 4,
            "Gfx" => 8,
            _ => 1,
        };
        let mut runs = vec![];
        for mut r in plan(clean, &spans, &cursor, size, &records, start)? {
            if movable(clean, &spans, &r, &cursor, &depths, start) {
                runs.push(r);
            } else if hoisted(clean, &spans, &r, &cursor, &depths, start) {
                r.hoisted = true;
                runs.push(r);
            } else if let Some(count) = guarded_tail(clean, &spans, &r, &cursor, &depths, start) {
                r.split = Some(count);
                runs.push(r);
            }
        }
        if runs.is_empty() {
            continue;
        }
        let all: Vec<&Resolved> = runs.iter().collect();
        let mut choices: Vec<(&str, Vec<&Resolved>, bool, bool)> = vec![(FAMILY, all.clone(), false, false), (LOCAL_FAMILY, all.clone(), false, true), (RAW_FAMILY, all.clone(), true, false)];
        if runs.len() > 1 {
            for r in &runs {
                choices.push((RUN_FAMILY, vec![r], false, false));
            }
            for r in &runs {
                choices.push((LOCAL_RUN_FAMILY, vec![r], false, true));
            }
        }
        let mut local = None;
        for n in ["gfx", "pkt", "gdl", "_gfx"] {
            if re(&format!(r"\b{n}\b")).search(clean, 0).is_none() {
                local = Some(n);
                break;
            }
        }
        let local = ch(local.ok_or(())?);
        for (family, chosen, raw, block) in choices {
            // a hoisted run already goes through a local, so it has no separate block-local form
            if !private(clean, &spans, &chosen, body, start) || (block && chosen.iter().any(|r| r.hoisted || r.split.is_some())) {
                continue;
            }
            let (mut edits, mut used): (Vec<Edit>, BTreeSet<&'static str>) = (vec![], BTreeSet::new());
            let others: BTreeSet<usize> = runs.iter().flat_map(|r| r.statements.iter().copied()).collect();
            for run in &chosen {
                let (commands, removed) = inline(clean, &spans, run, &others)?;
                let removed: BTreeSet<usize> = removed.into_iter().collect();
                for &index in &removed {
                    let (c, d) = whole_line(source, spans[index].0, spans[index].1);
                    edits.push((c, d, vec![]));
                }
                // a guarded tail's earlier packets are written where they stood, before the guard
                let split = run.split.unwrap_or(0);
                let head = split.checked_sub(1).map(|k| {
                    let at = run.written[k];
                    *run.statements.iter().rfind(|&&i| i <= at).unwrap()
                });
                if let Some(index) = head {
                    let ms = macros(&commands[..split], &masked, raw)?;
                    used.extend(ms.iter().map(|m| m.0));
                    let (a, b) = spans[index];
                    let line = (rfind_to(clean, '\n', a) + 1) as usize;
                    let indent = lead_blank(&clean[line..a]).to_vec();
                    let lines: Vec<Text> = ms.iter().map(|(m, args)| {
                        let mut parts = vec![cat(&[&cursor, &ch("++")])];
                        parts.extend(args.iter().cloned());
                        cat(&[&ch(m), &ch("("), &parts.join(&ch(", ")[..]), &ch(");")])
                    }).collect();
                    edits.push((a, b, lines.join(&cat(&[&ch("\n"), &indent])[..])));
                }
                let ms = macros(&commands[split..], &masked, raw)?;
                used.extend(ms.iter().map(|m| m.0));
                let last = *run.statements.last().unwrap();
                let (a, _) = spans[last];
                let line = (rfind_to(clean, '\n', a) + 1) as usize;
                let indent = lead_blank(&clean[line..a]).to_vec();
                let pkt = if block || run.hoisted { &local } else { &cursor };
                let mut lines: Vec<Text> = ms
                    .iter()
                    .map(|(m, args)| {
                        let mut parts = vec![cat(&[pkt, &ch("++")])];
                        parts.extend(args.iter().cloned());
                        cat(&[&ch(m), &ch("("), &parts.join(&ch(", ")[..]), &ch(");")])
                    })
                    .collect();
                if run.hoisted {
                    // what stood among the stores (a plain global's update) keeps its place among the packets
                    let declaration = re(&format!(r"(?:{IDENT}\s+)+\**\s*{IDENT}\s*;\Z"));
                    let mut inserted = 0;
                    for index in run.statements[1]..last {
                        let (c, d) = spans[index];
                        if run.statements.contains(&index) || removed.contains(&index) || declaration.match_at(&clean[c..d], 0).is_some() {
                            continue;
                        }
                        let at = run.written.iter().take_while(|&&w| w < index).count();
                        lines.insert(at + inserted, strip(&source[c..d]).to_vec());
                        inserted += 1;
                        let (c, d) = whole_line(source, c, d);
                        edits.push((c, d, vec![]));
                    }
                    lines.push(cat(&[&cursor, &ch(" = "), &local, &ch(";")]));
                } else if block {
                    lines = std::iter::once(cat(&[&ch("{ Gfx *"), &local, &ch(" = "), &cursor, &ch(";")]))
                        .chain(lines.into_iter().map(|l| cat(&[&ch("    "), &l])))
                        .chain(std::iter::once(cat(&[&ch("    "), &cursor, &ch(" = "), &local, &ch("; }")])))
                        .collect();
                }
                let text = lines.join(&cat(&[&ch("\n"), &indent])[..]);
                for &index in &run.statements {
                    if Some(index) == head {
                        continue;
                    }
                    let (mut c, mut d) = spans[index];
                    if index != last {
                        (c, d) = whole_line(source, c, d);
                    }
                    let new = if index == last {
                        text.clone()
                    } else if run.hoisted && index == run.statements[0] {
                        (c, d) = spans[index];
                        cat(&[&local, &ch(" = "), &cursor, &ch(";")])
                    } else {
                        vec![]
                    };
                    edits.push((c, d, new));
                }
            }
            if edits.is_empty() {
                continue;
            }
            if chosen.iter().any(|r| r.hoisted) {
                edits.push((start, start, cat(&[&ch("\nGfx *"), &local, &ch(";")])));
            }
            let used: Vec<&'static str> = used.into_iter().collect();
            let mut declaration = cat(&[&prelude(&used, header, head), &ch("extern Gfx *"), &cursor, &ch(";")]);
            let hc = cat(&[header, head]);
            if re(r"\bwords\b").search(&hc, 0).is_none() && re(r"\bGfx\b").search(&hc, 0).is_some() {
                declaration = replace_all(&declaration, &ch("->words."), &ch("->"));
            }
            edits.push((p[0].unwrap(), p[1].unwrap(), declaration));
            result.push((family.to_string(), edit(source, &edits)));
            if result.len() >= LIMIT {
                return Ok(result);
            }
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let header = |i: usize| if a.len() > i && a[i] != "none" { text(a[i]) } else { vec![] };
    let pairs = |r: Vec<(String, Text)>| list(&r, |(f, t)| tuple(&[s(&ch(f)), s(t)]));
    match name {
        "gbi_macro_commands.variants" => Some(pairs(variants(&text(a[0]), &text(a[1]), &header(2)).ok()?)),
        "gbi_macro_commands._variants" => Some(pairs(variants_inner(&text(a[0]), &text(a[1]), &header(2)).ok()?)),
        "gbi_macro_commands._parameter_cursor" => Some(pairs(parameter_cursor(&text(a[0]), &text(a[1]), &header(2)).ok()?)),
        "gbi_macro_commands._explicit_reads" => {
            let kind = if a.len() > 3 { text(a[3]) } else { ch("void") };
            Some(s(&explicit_reads(&text(a[0]), &text(a[1]), &text(a[2]), &kind).ok()?))
        }
        "gbi_macro_commands._trim_arguments" => Some(s(&trim_arguments(&text(a[0]), &text(a[1]), &text(a[2])).ok()?)),
        "gbi_macro_commands._split_reused" => Some(s(&split_reused(&text(a[0]), &text(a[1])).ok()?)),
        "gbi_macro_commands._distribute" | "gbi_macro_commands._arm_stores" => {
            let (src, nm) = (text(a[0]), text(a[1]));
            let part = view(&src, &nm)?;
            let records = records_of(&part.clean[..part.opening]).ok()?;
            if name.ends_with("_distribute") {
                Some(s(&distribute(&src, &nm, &text(a[2]), &records).ok()?))
            } else {
                Some(s(&arm_stores(&src, &nm, &records).ok()?))
            }
        }
        "gbi_macro_commands._number" => Some(opt(numeric(&text(a[0])).ok()?, i)),
        "gbi_macro_commands._strip" => Some(s(&cstrip(&text(a[0])))),
        _ => None,
    }
}

pub const DEFINITIONS: &[(&str, &str)] = &[
    ("_SHIFTL", r#"#define _SHIFTL(v, s, w) ((unsigned int)(((unsigned int)(v) & ((0x01 << (w)) - 1)) << (s)))"#),
    ("MIN", r#"#define MIN(a, b) ((a) < (b) ? (a) : (b))"#),
    ("gRawWords", r#"#define gRawWords(pkt, a, b) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = (a); _g->words.w1 = (b); }"#),
    ("gDPNoParam", r#"#define gDPNoParam(pkt, cmd) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = _SHIFTL(cmd, 24, 8); _g->words.w1 = 0; }"#),
    ("gImmp1", r#"#define gImmp1(pkt, c, p0) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = _SHIFTL((c), 24, 8); _g->words.w1 = (unsigned int)(p0); }"#),
    ("gDma1p", r#"#define gDma1p(pkt, c, s, l, p) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = (_SHIFTL((c), 24, 8) | _SHIFTL((p), 16, 8) | _SHIFTL((l), 0, 16)); _g->words.w1 = (unsigned int)(s); }"#),
    ("gDPLoadSync", r#"#define gDPLoadSync(pkt) gDPNoParam(pkt, 0xE6)"#),
    ("gDPPipeSync", r#"#define gDPPipeSync(pkt) gDPNoParam(pkt, 0xE7)"#),
    ("gDPTileSync", r#"#define gDPTileSync(pkt) gDPNoParam(pkt, 0xE8)"#),
    ("gDPFullSync", r#"#define gDPFullSync(pkt) gDPNoParam(pkt, 0xE9)"#),
    ("gSPDisplayList", r#"#define gSPDisplayList(pkt, dl) gDma1p(pkt, 0xDE, dl, 0, 0)"#),
    ("gSPBranchList", r#"#define gSPBranchList(pkt, dl) gDma1p(pkt, 0xDE, dl, 0, 1)"#),
    ("gSPEndDisplayList", r#"#define gSPEndDisplayList(pkt) gDPNoParam(pkt, 0xDF)"#),
    ("gSetImage", r#"#define gSetImage(pkt, cmd, fmt, siz, width, i) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = _SHIFTL(cmd, 24, 8) | _SHIFTL(fmt, 21, 3) | _SHIFTL(siz, 19, 2) | _SHIFTL((width) - 1, 0, 12); _g->words.w1 = (unsigned int)(i); }"#),
    ("gDPSetTextureImage", r#"#define gDPSetTextureImage(pkt, f, s, w, i) gSetImage(pkt, 0xFD, f, s, w, i)"#),
    ("gDPSetColorImage", r#"#define gDPSetColorImage(pkt, f, s, w, i) gSetImage(pkt, 0xFF, f, s, w, i)"#),
    ("gDPSetDepthImage", r#"#define gDPSetDepthImage(pkt, i) gSetImage(pkt, 0xFE, 0, 0, 1, i)"#),
    ("gDPSetColor", r#"#define gDPSetColor(pkt, c, d) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = _SHIFTL(c, 24, 8); _g->words.w1 = (unsigned int)(d); }"#),
    ("gDPSetFillColor", r#"#define gDPSetFillColor(pkt, d) gDPSetColor(pkt, 0xF7, d)"#),
    ("gDPFillRectangle", r#"#define gDPFillRectangle(pkt, ulx, uly, lrx, lry) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = (_SHIFTL(0xF6, 24, 8) | _SHIFTL((lrx), 14, 10) | _SHIFTL((lry), 2, 10)); _g->words.w1 = (_SHIFTL((ulx), 14, 10) | _SHIFTL((uly), 2, 10)); }"#),
    ("gDPSetCombine", r#"#define gDPSetCombine(pkt, muxs0, muxs1) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = _SHIFTL(0xFC, 24, 8) | _SHIFTL(muxs0, 0, 24); _g->words.w1 = (unsigned int)(muxs1); }"#),
    ("gSPSetOtherMode", r#"#define gSPSetOtherMode(pkt, cmd, sft, len, data) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = (_SHIFTL(cmd, 24, 8) | _SHIFTL(32 - (sft) - (len), 8, 8) | _SHIFTL((len) - 1, 0, 8)); _g->words.w1 = (unsigned int)(data); }"#),
    ("gDPSetTile", r#"#define gDPSetTile(pkt, fmt, siz, line, tmem, tile, palette, cmt, maskt, shiftt, cms, masks, shifts) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = _SHIFTL(0xF5, 24, 8) | _SHIFTL(fmt, 21, 3) | _SHIFTL(siz, 19, 2) | _SHIFTL(line, 9, 9) | _SHIFTL(tmem, 0, 9); _g->words.w1 = _SHIFTL(tile, 24, 3) | _SHIFTL(palette, 20, 4) | _SHIFTL(cmt, 18, 2) | _SHIFTL(maskt, 14, 4) | _SHIFTL(shiftt, 10, 4) | _SHIFTL(cms, 8, 2) | _SHIFTL(masks, 4, 4) | _SHIFTL(shifts, 0, 4); }"#),
    ("gDPLoadTileGeneric", r#"#define gDPLoadTileGeneric(pkt, c, tile, uls, ult, lrs, lrt) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = _SHIFTL(c, 24, 8) | _SHIFTL(uls, 12, 12) | _SHIFTL(ult, 0, 12); _g->words.w1 = _SHIFTL(tile, 24, 3) | _SHIFTL(lrs, 12, 12) | _SHIFTL(lrt, 0, 12); }"#),
    ("gDPSetTileSize", r#"#define gDPSetTileSize(pkt, t, uls, ult, lrs, lrt) gDPLoadTileGeneric(pkt, 0xF2, t, uls, ult, lrs, lrt)"#),
    ("gDPLoadTile", r#"#define gDPLoadTile(pkt, t, uls, ult, lrs, lrt) gDPLoadTileGeneric(pkt, 0xF4, t, uls, ult, lrs, lrt)"#),
    ("gDPLoadBlock", r#"#define gDPLoadBlock(pkt, tile, uls, ult, lrs, dxt) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = (_SHIFTL(0xF3, 24, 8) | _SHIFTL(uls, 12, 12) | _SHIFTL(ult, 0, 12)); _g->words.w1 = (_SHIFTL(tile, 24, 3) | _SHIFTL((MIN(lrs, 2047)), 12, 12) | _SHIFTL(dxt, 0, 12)); }"#),
    ("gDPLoadTLUTCmd", r#"#define gDPLoadTLUTCmd(pkt, tile, count) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = _SHIFTL(0xF0, 24, 8); _g->words.w1 = _SHIFTL((tile), 24, 3) | _SHIFTL((count), 14, 10); }"#),
    ("gDPSetPrimColor", r#"#define gDPSetPrimColor(pkt, m, l, r, g, b, a) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = (_SHIFTL(0xFA, 24, 8) | _SHIFTL(m, 8, 8) | _SHIFTL(l, 0, 8)); _g->words.w1 = (_SHIFTL(r, 24, 8) | _SHIFTL(g, 16, 8) | _SHIFTL(b, 8, 8) | _SHIFTL(a, 0, 8)); }"#),
    ("DPRGBColor", r#"#define DPRGBColor(pkt, cmd, r, g, b, a) gDPSetColor(pkt, cmd, (_SHIFTL(r, 24, 8) | _SHIFTL(g, 16, 8) | _SHIFTL(b, 8, 8) | _SHIFTL(a, 0, 8)))"#),
    ("gDPSetEnvColor", r#"#define gDPSetEnvColor(pkt, r, g, b, a) DPRGBColor(pkt, 0xFB, r, g, b, a)"#),
    ("gDPSetBlendColor", r#"#define gDPSetBlendColor(pkt, r, g, b, a) DPRGBColor(pkt, 0xF9, r, g, b, a)"#),
    ("gDPSetFogColor", r#"#define gDPSetFogColor(pkt, r, g, b, a) DPRGBColor(pkt, 0xF8, r, g, b, a)"#),
    ("gSPTexture", r#"#define gSPTexture(pkt, s, t, level, tile, on) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = (_SHIFTL(0xD7, 24, 8) | _SHIFTL(0, 16, 8) | _SHIFTL((level), 11, 3) | _SHIFTL((tile), 8, 3) | _SHIFTL((on), 1, 7)); _g->words.w1 = (_SHIFTL((s), 16, 16) | _SHIFTL((t), 0, 16)); }"#),
    ("gSPTextureRectangle", r#"#define gSPTextureRectangle(pkt, xl, yl, xh, yh, tile, s, t, dsdx, dtdy) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = (_SHIFTL(0xE4, 24, 8) | _SHIFTL(xh, 12, 12) | _SHIFTL(yh, 0, 12)); _g->words.w1 = (_SHIFTL(tile, 24, 3) | _SHIFTL(xl, 12, 12) | _SHIFTL(yl, 0, 12)); gImmp1(pkt, 0xE1, (_SHIFTL(s, 16, 16) | _SHIFTL(t, 0, 16))); gImmp1(pkt, 0xF1, (_SHIFTL(dsdx, 16, 16) | _SHIFTL(dtdy, 0, 16))); }"#),
    ("gSPTextureRectangleFlip", r#"#define gSPTextureRectangleFlip(pkt, xl, yl, xh, yh, tile, s, t, dsdx, dtdy) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = (_SHIFTL(0xE5, 24, 8) | _SHIFTL(xh, 12, 12) | _SHIFTL(yh, 0, 12)); _g->words.w1 = (_SHIFTL(tile, 24, 3) | _SHIFTL(xl, 12, 12) | _SHIFTL(yl, 0, 12)); gImmp1(pkt, 0xE1, (_SHIFTL(s, 16, 16) | _SHIFTL(t, 0, 16))); gImmp1(pkt, 0xF1, (_SHIFTL(dsdx, 16, 16) | _SHIFTL(dtdy, 0, 16))); }"#),
    ("gSPTextureRectangleF3D", r#"#define gSPTextureRectangleF3D(pkt, xl, yl, xh, yh, tile, s, t, dsdx, dtdy) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = (_SHIFTL(0xE4, 24, 8) | _SHIFTL(xh, 12, 12) | _SHIFTL(yh, 0, 12)); _g->words.w1 = (_SHIFTL(tile, 24, 3) | _SHIFTL(xl, 12, 12) | _SHIFTL(yl, 0, 12)); gImmp1(pkt, 0xB4, (_SHIFTL(s, 16, 16) | _SHIFTL(t, 0, 16))); gImmp1(pkt, 0xB3, (_SHIFTL(dsdx, 16, 16) | _SHIFTL(dtdy, 0, 16))); }"#),
    ("gSPTextureRectangleFlipF3D", r#"#define gSPTextureRectangleFlipF3D(pkt, xl, yl, xh, yh, tile, s, t, dsdx, dtdy) { Gfx *_g = (Gfx *)(pkt); _g->words.w0 = (_SHIFTL(0xE5, 24, 8) | _SHIFTL(xh, 12, 12) | _SHIFTL(yh, 0, 12)); _g->words.w1 = (_SHIFTL(tile, 24, 3) | _SHIFTL(xl, 12, 12) | _SHIFTL(yl, 0, 12)); gImmp1(pkt, 0xB4, (_SHIFTL(s, 16, 16) | _SHIFTL(t, 0, 16))); gImmp1(pkt, 0xB3, (_SHIFTL(dsdx, 16, 16) | _SHIFTL(dtdy, 0, 16))); }"#),
];
pub const NEEDS: &[(&str, &[&str])] = &[
    ("gDPLoadSync", &["gDPNoParam"]),
    ("gDPPipeSync", &["gDPNoParam"]),
    ("gDPTileSync", &["gDPNoParam"]),
    ("gDPFullSync", &["gDPNoParam"]),
    ("gSPEndDisplayList", &["gDPNoParam"]),
    ("gSPDisplayList", &["gDma1p"]),
    ("gSPBranchList", &["gDma1p"]),
    ("gDPSetTextureImage", &["gSetImage"]),
    ("gDPSetColorImage", &["gSetImage"]),
    ("gDPSetDepthImage", &["gSetImage"]),
    ("gDPSetFillColor", &["gDPSetColor"]),
    ("gDPSetTileSize", &["gDPLoadTileGeneric"]),
    ("gDPLoadTile", &["gDPLoadTileGeneric"]),
    ("gDPLoadBlock", &["MIN"]),
    ("gDPSetEnvColor", &["DPRGBColor"]),
    ("gDPSetBlendColor", &["DPRGBColor"]),
    ("gDPSetFogColor", &["DPRGBColor"]),
    ("DPRGBColor", &["gDPSetColor"]),
    ("gSPTextureRectangle", &["gImmp1"]),
    ("gSPTextureRectangleFlip", &["gImmp1"]),
    ("gSPTextureRectangleF3D", &["gImmp1"]),
    ("gSPTextureRectangleFlipF3D", &["gImmp1"]),
];
pub const GFX: &str = r#"typedef union { struct { unsigned int w0; unsigned int w1; } words; long long force_structure_alignment; } Gfx;"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn macros(source: &str) -> Vec<String> {
        variants(&ch(source), &ch("f"), &[]).unwrap().iter().map(|(_, t)| st(t)).collect()
    }

    #[test]
    fn reads_struct_view_member_stores_as_command_words() {
        let got = macros("typedef struct { s32 m0; s32 m4; } Rec_t;\nextern void *gCursor;\nvoid f(s32 w0, s32 w1) {\n    void *t;\n    t = gCursor;\n    gCursor = t + 8;\n    (((Rec_t *) t)->m0) = (s32) (w0);\n    (((Rec_t *) t)->m4) = (s32) (w1);\n}\n");
        assert!(got.iter().any(|t| t.contains("gRawWords")), "{got:?}");
    }

    #[test]
    fn a_run_in_a_guard_keeps_the_cursor_read_above_it() {
        let got = macros("extern void *gCursor;\nextern s32 gLast;\nvoid f(s32 a) {\n    void *t;\n    t = gCursor;\n    if (a != gLast) {\n        M2C_FIELD(t, s32 *, 0) = 0xE7000000;\n        M2C_FIELD(t, s32 *, 4) = 0;\n        gLast = a;\n        M2C_FIELD(t, s32 *, 8) = 0xE8000000;\n        M2C_FIELD(t, s32 *, 0xC) = 0;\n        gCursor = t + 0x10;\n    }\n}\n");
        let text = got.iter().find(|t| t.contains("gDPTileSync(gfx++)")).expect("a child");
        let at = |s: &str| text.find(s).unwrap_or_else(|| panic!("{s}: {text}"));
        assert!(at("gfx = gCursor;") < at("if (a != gLast)"), "{text}");
        assert!(at("gDPPipeSync(gfx++)") < at("gLast = a;") && at("gLast = a;") < at("gDPTileSync(gfx++)"), "{text}");
        assert!(at("gDPTileSync(gfx++)") < at("gCursor = gfx;"), "{text}");
    }

    #[test]
    fn a_run_ending_inside_a_guard_keeps_its_packets_on_each_side() {
        let got = macros("typedef union { struct { u32 w0; u32 w1; } words; } Gfx;\nextern Gfx *gCursor;\nextern s32 gReady;\nvoid f(void) {\n    Gfx *g;\n    g = gCursor;\n    gCursor = g + 1;\n    g->words.w0 = 0xE7000000;\n    g->words.w1 = 0;\n    if (gReady != 0) {\n        gCursor = g + 2;\n        g[1].words.w1 = 0;\n        g[1].words.w0 = 0xE8000000;\n    }\n}\n");
        let text = got.iter().find(|t| t.contains("gDPTileSync(gCursor++)")).expect("a child");
        let at = |s: &str| text.find(s).unwrap_or_else(|| panic!("{s}: {text}"));
        assert!(at("gDPPipeSync(gCursor++)") < at("if (gReady != 0)") && at("if (gReady != 0)") < at("gDPTileSync(gCursor++)"), "{text}");
    }

    #[test]
    fn a_run_from_a_pointer_the_caller_handed_over_counts_from_the_cursor() {
        let source = "typedef union { struct { unsigned int w0; unsigned int w1; } words; long long force_structure_alignment; } Gfx;\nextern Gfx *gCursor;\nvoid f(void **out, s32 a) {\n    Gfx *g;\n\n    g = (Gfx *) *out;\n    gCursor = g + 1;\n    g->words.w0 = 0xE7000000;\n    g->words.w1 = 0;\n}\n";
        let got = macros(source);
        assert!(got.iter().any(|t| t.contains("gCursor = (Gfx *) *out;\n    gDPPipeSync(gCursor++);\n}")), "{got:?}");
        // the write-back a `Gfx **` function ends with reads the cursor after the packets
        let back = macros(&source.replace("    g->words.w1 = 0;\n}", "    g->words.w1 = 0;\n    *out = gCursor;\n}"));
        assert!(back.iter().any(|t| t.contains("gDPPipeSync(gCursor++);\n    _cur1 = gCursor;\n    *out = _cur1;\n}")), "{back:?}");
        // a plain statement may stand before the publication, a call may not
        assert!(!macros(&source.replace("    gCursor = g + 1;\n", "    a = 1;\n    gCursor = g + 1;\n")).is_empty());
        assert!(macros(&source.replace("    gCursor = g + 1;\n", "    use(a);\n    gCursor = g + 1;\n")).is_empty());
    }

    #[test]
    fn a_literal_stored_twice_into_one_word_is_one_store() {
        let source = "typedef union { struct { unsigned int w0; unsigned int w1; } words; long long force_structure_alignment; } Gfx;\nextern Gfx *gCursor;\nvoid f(s32 a) {\n    Gfx *g;\n\n    g = gCursor;\n    gCursor = g + 1;\n    g->words.w0 = 0xE7000000;\n    gCursor = g + 2;\n    g[1].words.w0 = 0xE8000000;\n    g->words.w1 = 0;\n    g[1].words.w1 = 0;\n    g->words.w1 = 0;\n}\n";
        let got = macros(source);
        assert!(got.iter().any(|t| t.contains("gDPPipeSync(gCursor++);\n    gDPTileSync(gCursor++);")), "{got:?}");
        // two different values in one word are not one packet
        assert!(macros(&source.replace("    g[1].words.w1 = 0;\n    g->words.w1 = 0;", "    g[1].words.w1 = 0;\n    g->words.w1 = a;")).is_empty());
    }

    #[test]
    fn reads_a_word_stored_through_a_pointer_to_pointer_type() {
        let got = macros("extern void *gCursor;\nvoid f(void *a) {\n    void *t;\n    t = gCursor;\n    gCursor = t + 8;\n    M2C_FIELD(t, s32 *, 0) = 0xFD100000;\n    M2C_FIELD(t, M2C_UNK **, 4) = a;\n}\n");
        assert!(!got.is_empty());
    }
}
