//! offset_store_order.py: a run of stores to one record, written in an order the target does not have, put in order of their offsets.
//! `dispatch` answers `ni` for a `None`/non-string argument and where the Python's `int(text, 0)` raises (an offset like `010`).
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, re, re_m, rstrip, slice, slice_from, span};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "offset_store_order";
const FAMILY_HOISTED: &str = "offset_store_order_hoisted";
const FAMILY_DESCENDING: &str = "offset_store_order_descending";
const FAMILY_VALUES: &str = "offset_store_order_values";
const LIMIT: usize = 24;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|\d+";
const TYPE: &str = r"(?:(?:unsigned|signed|const|volatile)\s+)*(?:unsigned|double|float|short|long|char|f32|s32|u32|int|f64|s64|u64|s16|u16|s8|u8)";

fn size_of(word: &[char]) -> i128 {
    match word.iter().collect::<String>().as_str() {
        "f64" | "double" | "s64" | "u64" => 8,
        "s16" | "u16" | "short" => 2,
        "s8" | "u8" | "char" => 1,
        _ => 4,
    }
}
fn is_size_name(word: &[char]) -> bool {
    matches!(
        word.iter().collect::<String>().as_str(),
        "f32" | "float" | "s32" | "u32" | "int" | "unsigned" | "long" | "f64" | "double" | "s64" | "u64" | "s16" | "u16" | "short" | "s8" | "u8" | "char"
    )
}

fn base_re() -> String {
    format!(r"\(?\s*({IDENT})\s*\)?")
}

struct Res {
    offset: Regex,
    index: Regex,
    local: Regex,
    union: Regex,
    keyword: Regex,
    call: Regex,
    memory: Regex,
    cast: Regex,
}

fn res() -> &'static Res {
    static R: OnceLock<Res> = OnceLock::new();
    R.get_or_init(|| {
        let base = base_re();
        let compile = |p: String, flags: u32| rx(&[&cs(&p)], flags);
        Res {
            offset: compile(
                format!(r"\(?\s*\*\s*\(\s*({TYPE})\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*{base}\s*(?:\+\s*({NUMBER})\s*)?\)\s*\)?\s*=(?!=)\s*(.+?)\s*;\Z"),
                DOTALL,
            ),
            index: compile(format!(r"({IDENT})\s*\[\s*({NUMBER})\s*\]\s*=(?!=)\s*(.+?)\s*;\Z"), DOTALL),
            local: compile(format!(r"({IDENT})\s*(\+|-|\*|/)?=(?!=)\s*(.+?)\s*;\Z"), DOTALL),
            union: compile(
                format!(
                    r"\{{\s*union\s*\{{\s*({TYPE})\s+({IDENT})\s*;\s*({TYPE})\s+({IDENT})\s*;\s*\}}\s*({IDENT})\s*;\s*\5\s*\.\s*(\2|\4)\s*=(?!=)\s*(.+?)\s*;\s*\*\s*\(\s*({TYPE})\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*{base}\s*(?:\+\s*({NUMBER})\s*)?\)\s*=(?!=)\s*\5\s*\.\s*(\2|\4)\s*;\s*\}}"
                ),
                DOTALL,
            ),
            keyword: compile(
                r"(?:if|else|for|while|do|switch|case|default|return|goto|break|continue|typedef|struct|union|enum|static|extern|volatile|register|unsigned|signed|const|void|char|short|int|long|float|double|f32|f64|[su](?:8|16|32|64))\b".to_string(),
                0,
            ),
            call: compile(r"\w\s*\(".to_string(), 0),
            memory: compile(r"\[|->|(?<=[\w)\]])\.(?=[A-Za-z_])|&|(?:^|[(=+\-*/,<>!&|^?:])\s*\*".to_string(), 0),
            cast: compile(format!(r"\(\s*{TYPE}\s*\)"), 0),
        }
    })
}

fn uncast(text: &[char]) -> Text {
    super::csource::sub(&res().cast, text, &[' '])
}

/// `_pure(text)`.
fn pure(text: &[char]) -> bool {
    let r = res();
    r.call.search(&uncast(text), 0).is_none()
        && r.memory.search(text, 0).is_none()
        && !text.windows(2).any(|w| w == ['+', '+'])
        && !text.windows(2).any(|w| w == ['-', '-'])
}

/// `_names(text)`.
fn names(text: &[char]) -> Vec<Text> {
    let t = uncast(text);
    let mut out: Vec<Text> = vec![];
    for m in re(&format!(r"(?<![\w.>]){IDENT}\b")).find_all(&t) {
        let w = slice(&t, m[0].unwrap(), m[1].unwrap()).to_vec();
        if !is_size_name(&w) && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

fn strip(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

/// `_simple(value)`.
fn simple(value: &[char]) -> bool {
    let mut text = strip(&uncast(value)).to_vec();
    while text.first() == Some(&'(') && close(&text, 0, '(', ')') == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    re(&format!(r"-?\s*(?:{IDENT}|(?:{NUMBER})[fFuUlL]*|\d+\.\d*[fF]?|\.\d+[fF]?)\Z")).match_at(&text, 0).is_some()
}

/// `_number(text)`: `int(text, 0)`; `None` when Python raises.
fn number(text: Option<&[char]>) -> Option<i128> {
    let Some(t) = text else { return Some(0) };
    if t.is_empty() {
        return Some(0);
    }
    if t.len() > 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return super::pattern_repairs::py_int(&t[2..], 16);
    }
    if t.iter().all(|&c| c == '0') {
        return Some(0);
    }
    if t[0] == '0' {
        return None;
    }
    super::pattern_repairs::py_int(t, 10)
}

struct Unit {
    begin: usize,
    stop: usize,
    reads: Vec<Text>,
    local: Option<Text>,
    base: Option<Text>,
    offset: i128,
    size: i128,
    simple: bool,
}
impl Unit {
    fn is_store(&self) -> bool {
        self.base.is_some()
    }
}

fn with(mut names: Vec<Text>, extra: Text) -> Vec<Text> {
    if !names.contains(&extra) {
        names.push(extra);
    }
    names
}

fn last_word(kind: &[char]) -> Text {
    kind.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).last().map(|w| w.to_vec()).unwrap_or_default()
}

/// `_unit(source, clean, pos)`: `(unit or None, next)`; outer `None`: Python raises.
fn unit(source: &[char], clean: &[char], pos: usize) -> Option<(Option<Unit>, usize)> {
    let r = res();
    if clean[pos] == '{' {
        if let Some(m) = r.union.match_at(source, pos) {
            let (written, read) = (group(source, &m, 6), group(source, &m, 11));
            let value = group(source, &m, 7);
            if written != read && pure(value) {
                let base = group(source, &m, 9).to_vec();
                let offset = number(m[20].map(|_| group(source, &m, 10)))?;
                let size = size_of(&last_word(group(source, &m, 8)));
                let end = m[1].unwrap();
                return Some((
                    Some(Unit { begin: pos, stop: end, reads: with(names(value), base.clone()), local: None, base: Some(base), offset, size, simple: false }),
                    end,
                ));
            }
        }
        return Some((None, pos + 1));
    }
    if clean[pos] == '}' {
        return Some((None, pos + 1));
    }
    let stop = clean[pos..].iter().position(|&c| c == ';').map(|p| pos + p);
    let brace = stop.and_then(|s| re(r"[{}]").search(slice(clean, pos, s + 1), 0));
    let Some(stop) = stop.filter(|_| brace.is_none()) else {
        let nxt = match brace {
            Some(b) if b[0].unwrap() != 0 => pos + b[0].unwrap(),
            _ => pos + 1,
        };
        return Some((None, nxt));
    };
    let text = slice(clean, pos, stop + 1);
    if r.keyword.match_at(text, 0).is_some() {
        return Some((None, stop + 1));
    }
    if let Some(m) = r.offset.match_at(text, 0) {
        let (kind, base, value) = (group(text, &m, 1), group(text, &m, 2).to_vec(), group(text, &m, 4));
        if pure(value) {
            let offset = number(m[6].map(|_| group(text, &m, 3)))?;
            return Some((
                Some(Unit { begin: pos, stop: stop + 1, reads: with(names(value), base.clone()), local: None, base: Some(base), offset, size: size_of(&last_word(kind)), simple: simple(value) }),
                stop + 1,
            ));
        }
        return Some((None, stop + 1));
    }
    if let Some(m) = r.index.match_at(text, 0) {
        let (base, index, value) = (group(text, &m, 1).to_vec(), group(text, &m, 2), group(text, &m, 3));
        if pure(value) {
            let offset = number(Some(index))?;
            return Some((
                Some(Unit { begin: pos, stop: stop + 1, reads: with(names(value), base.clone()), local: None, base: Some(base), offset, size: 1, simple: simple(value) }),
                stop + 1,
            ));
        }
        return Some((None, stop + 1));
    }
    if let Some(m) = r.local.match_at(text, 0) {
        let starts = {
            let l = super::pattern_repairs::lstrip(text);
            l.first() == Some(&'*') || l.first() == Some(&'(')
        };
        if !starts && pure(group(text, &m, 3)) {
            let name = group(text, &m, 1).to_vec();
            let mut reads = names(group(text, &m, 3));
            if m[4].is_some() {
                reads = with(reads, name.clone());
            }
            return Some((Some(Unit { begin: pos, stop: stop + 1, reads, local: Some(name), base: None, offset: 0, size: 0, simple: false }), stop + 1));
        }
    }
    Some((None, stop + 1))
}

/// `_runs(source, clean, start, end)`.
fn runs(source: &[char], clean: &[char], start: usize, end: usize) -> Option<Vec<Vec<Unit>>> {
    let (mut out, mut run, mut pos): (Vec<Vec<Unit>>, Vec<Unit>, usize) = (vec![], vec![], start);
    while pos < end {
        if py_isspace(clean[pos]) {
            pos += 1;
            continue;
        }
        let (u, nxt) = unit(source, clean, pos)?;
        match u {
            None => out.push(std::mem::take(&mut run)),
            Some(u) => run.push(u),
        }
        pos = nxt.max(pos + 1);
    }
    out.push(run);
    Some(out)
}

fn conflict(a: &Unit, b: &Unit) -> bool {
    if a.is_store() && b.is_store() {
        return a.base == b.base && a.offset < b.offset + b.size && b.offset < a.offset + a.size;
    }
    if a.local.is_some() && b.local.is_some() && a.local == b.local {
        return true;
    }
    if let Some(l) = &a.local {
        if b.reads.contains(l) {
            return true;
        }
    }
    if let Some(l) = &b.local {
        if a.reads.contains(l) {
            return true;
        }
    }
    false
}

fn closure(before: &[Vec<usize>], i: usize) -> Vec<usize> {
    let (mut seen, mut todo): (Vec<usize>, Vec<usize>) = (vec![], before[i].clone());
    while let Some(p) = todo.pop() {
        if !seen.contains(&p) {
            seen.push(p);
            todo.extend(before[p].iter().copied());
        }
    }
    seen
}

fn emit(i: usize, before: &[Vec<usize>], placed: &mut Vec<bool>, order: &mut Vec<usize>) {
    for &p in &before[i] {
        if !placed[p] {
            emit(p, before, placed, order);
        }
    }
    if !placed[i] {
        placed[i] = true;
        order.push(i);
    }
}

/// `_order(units, mode)`.
fn order(units: &[Unit], mode: &str) -> Vec<usize> {
    let count = units.len();
    let before: Vec<Vec<usize>> = (0..count).map(|j| (0..j).filter(|&i| conflict(&units[i], &units[j])).collect()).collect();
    let mut stores: Vec<usize> = (0..count).filter(|&i| units[i].is_store()).collect();
    let key = |i: usize| -> (i128, i128) {
        match mode {
            "descending" => (-units[i].offset, 0),
            "values" => {
                if units[i].simple {
                    (0, i as i128)
                } else {
                    (1, units[i].offset)
                }
            }
            _ => (units[i].offset, 0),
        }
    };
    let (mut placed, mut out) = (vec![false; count], vec![]);
    if mode == "hoisted" || mode == "values" {
        for i in 0..count {
            if !units[i].is_store() {
                emit(i, &before, &mut placed, &mut out);
            }
        }
    } else {
        let mut needed: Vec<usize> = vec![];
        for &s in &stores {
            for c in closure(&before, s) {
                if !needed.contains(&c) {
                    needed.push(c);
                }
            }
        }
        for i in 0..count {
            if !units[i].is_store() && !needed.contains(&i) {
                emit(i, &before, &mut placed, &mut out);
            }
        }
    }
    stores.sort_by_key(|&i| key(i));
    for s in stores {
        emit(s, &before, &mut placed, &mut out);
    }
    for i in 0..count {
        emit(i, &before, &mut placed, &mut out);
    }
    out
}

/// `_text(source, units, order, indent)`.
fn text_of(source: &[char], units: &[Unit], order: &[usize], indent: &[char]) -> Text {
    let (first, last) = (units[0].begin, units[units.len() - 1].stop);
    let gaps: Vec<&[char]> = (0..units.len() - 1).map(|i| slice(source, units[i].stop, units[i + 1].begin)).collect();
    let mut body = slice(source, units[order[0]].begin, units[order[0]].stop).to_vec();
    for k in 1..order.len() {
        if gaps[k - 1].contains(&'\n') {
            body.extend_from_slice(gaps[k - 1]);
        } else {
            body.push('\n');
            body.extend_from_slice(indent);
        }
        body.extend_from_slice(slice(source, units[order[k]].begin, units[order[k]].stop));
    }
    let mut out = source[..first].to_vec();
    out.extend(body);
    out.extend_from_slice(&source[last..]);
    out
}

/// `_eligible(units)`.
fn eligible(units: &[Unit]) -> bool {
    let stores: Vec<&Unit> = units.iter().filter(|u| u.is_store()).collect();
    if stores.len() < 3 || stores.len() > LIMIT {
        return false;
    }
    if stores.iter().any(|u| u.base != stores[0].base) {
        return false;
    }
    let mut ranges: Vec<(i128, i128)> = stores.iter().map(|u| (u.offset, u.offset + u.size)).collect();
    ranges.sort();
    (0..ranges.len() - 1).all(|i| ranges[i].1 <= ranges[i + 1].0)
}

/// `variants(source, name)`. `None`: Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let region = slice(&clean, part.0, part.1);
    let Some(definition) = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*{{", st(&escape(name)))).search(region, 0) else { return Some(vec![]) };
    if re_m(r"\b(?:asm|__asm__|goto|setjmp|longjmp|switch|volatile)\b|^\s*#").search(region, 0).is_some() {
        return Some(vec![]);
    }
    let opening = part.0 + definition[1].unwrap() - 1;
    let end = close(&clean, opening, '{', '}').unwrap_or(part.1);
    let mut result: Vec<(String, Text)> = vec![];
    for units in runs(source, &clean, opening + 1, end.saturating_sub(1))? {
        if !eligible(&units) {
            continue;
        }
        let line = source[..units[0].begin].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = slice(source, line, units[0].begin).iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        for (mode, family) in [("lazy", FAMILY), ("hoisted", FAMILY_HOISTED), ("descending", FAMILY_DESCENDING), ("values", FAMILY_VALUES)] {
            let ord = order(&units, mode);
            if ord.iter().copied().eq(0..units.len()) {
                continue;
            }
            let text = text_of(source, &units, &ord, &indent);
            if text != source && !result.iter().any(|(_, t)| *t == text) {
                result.push((family.to_string(), text));
            }
        }
    }
    let _ = (rstrip, slice_from, span);
    Some(result)
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "offset_store_order.variants" => {
            let ffi = is_ffi(a);
            if a.len() != 2 {
                return Some("ni".into());
            }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            Some(match variants(&source, &fname) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
