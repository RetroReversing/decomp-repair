//! endian_word_load.py: m2c's C for a loader that byte swaps words from a table, written as the steps a macro leaves.
//! Public: [`variants`]`(source, name, header)`. Complete. `None` only where the Python raises (`_declare_cursor` finding no
//! blank line to put the cursor under, or `_hoist` hitting a c_scan walker that raises).
use super::csource::{sub, sub_with};
use super::guard_tail_return_hoist::hoist;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, span};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
/// `None`: Python raises; `Some(None)`: the rewrite answers `None`.
type R = Option<Option<Text>>;

const SPELL: &str = "byte_swap_spelled_out";
const INPLACE: &str = "byte_swap_word_in_place";
const ROUND: &str = "round_up_global_in_place";
const BASE: &str = "symbol_cursor_base";
const BOTH: &str = "endian_word_load";
const REUSE: &str = "rounded_buffer_reuse";
const FIRST: &str = "buffer_before_record_reads";
const WHOLE: &str = "endian_word_load_early";
const CURSOR: &str = "repair_base";
const GAP: &str = r";[ \t]*\n([ \t]*\n)(?=[ \t]*\S)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn replace_all(t: &[char], old: &[char], new: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if !old.is_empty() && t[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

fn low16() -> String {
    format!(r"\(\(\(({IDENT}) & 0xFF\) << 8\) \+ \((?:\(u32\)\s*)?\(\1 & 0xFF00\) >> 8\)\)")
}
fn short() -> String {
    format!(r"\({} << (?:0x10|16)\) \+ \(\(\(({IDENT}) & 0xFF\) << 8\) \+ \(\2 >> 8\)\)", low16())
}
fn long() -> String {
    format!(
        r"\({} << (?:0x10|16)\) \+ \(\(\(\(\1 >> (?:0x10|16)\) & 0xFF\) << 8\) \+ \(\(\(\1 >> (?:0x10|16)\) & 0xFF00\) >> 8\)\)",
        low16()
    )
}

fn count(text: &[char], name: &[char]) -> usize {
    re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(text).len()
}

/// `_declaration(body, name)`: the one plain declaration line of local `name`.
fn declaration(body: &[char], name: &[char]) -> Option<(usize, usize)> {
    let found = re_m(&format!(r"^[ \t]*(?:[su](?:8|16|32)|int|char|short|void)[ \t]+\**[ \t]*{};[ \t]*\n", esc(name))).find_all(body);
    if found.len() == 1 { Some((found[0][0].unwrap(), found[0][1].unwrap())) } else { None }
}

fn first_word(t: &[char]) -> Text {
    t.split(|c| py_isspace(*c)).find(|w| !w.is_empty()).map(|w| w.to_vec()).unwrap_or_default()
}

fn drop_declaration(text: &[char], name: &[char]) -> Text {
    if let Some((a, b)) = declaration(text, name) {
        if count(text, name) == 1 {
            return cat(&[&text[..a], &text[b..]]);
        }
    }
    text.to_vec()
}

fn rename(text: &[char], old: &[char], new: &[char]) -> Text {
    let mut text = text.to_vec();
    if new == &cs(CURSOR)[..] {
        text = sub(&re(&format!(r"\((?:s32|u32)\)\s*{}\b", esc(old))), &text, new);
    }
    sub(&re(&format!(r"(?<![\w.>]){}\b", esc(old))), &text, new)
}

fn body_span(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let part = view(source, name)?;
    if has(r"\b(?:for|while|do|goto|switch|asm|__asm__|volatile)\b", part.body()) {
        return None;
    }
    Some((part.opening + 1, part.end - 1))
}

fn apply(source: &[char], name: &[char], rewrite: &dyn Fn(&[char], &[char]) -> R) -> R {
    let Some((low, high)) = body_span(source, name) else { return Some(None) };
    let body = slice(source, low, high);
    let new = rewrite(body, source)?;
    Some(match new {
        Some(n) if n != body => Some(edit(source, &[(low, high, n)])),
        _ => None,
    })
}

fn unsigned(body: &[char], names: &[&[char]]) -> bool {
    names.iter().all(|n| declaration(body, n).map_or(false, |(a, b)| first_word(&body[a..b]) == cs("u32")))
}

struct Swap {
    start: usize,
    end: usize,
    x: Text,
    t: Text,
}

fn swaps(body: &[char]) -> Vec<Swap> {
    let mut out: Vec<Swap> = vec![];
    for m in finditer(&re(&short()), body, 0, body.len()) {
        out.push(Swap { start: m[0].unwrap(), end: m[1].unwrap(), x: group(body, &m, 1).to_vec(), t: group(body, &m, 2).to_vec() });
    }
    for m in finditer(&re(&long()), body, 0, body.len()) {
        out.push(Swap { start: m[0].unwrap(), end: m[1].unwrap(), x: group(body, &m, 1).to_vec(), t: vec![] });
    }
    out.sort_by_key(|s| s.start);
    out
}

fn spell_one(body: &[char]) -> Option<Text> {
    for m in finditer(&re(&short()), body, 0, body.len()) {
        let (hs, he) = span(&m, 0);
        let (x, t) = (group(body, &m, 1), group(body, &m, 2));
        let (xs, ts) = (st(x), st(t));
        let Some(setter) = re_m(&format!(r"^[ \t]*{ts} = (?:\(u32\) )?{xs} >> (?:0x10|16);[ \t]*\n")).search(body, 0) else { continue };
        if setter[1].unwrap() > hs || count(body, t) != 4 || !unsigned(body, &[t, x]) {
            continue;
        }
        let high = format!("({xs} >> 0x10)");
        let old = cs(&format!("((({ts} & 0xFF) << 8) + ({ts} >> 8))"));
        let new = cs(&format!("((({high} & 0xFF) << 8) + (({high} & 0xFF00) >> 8))"));
        let text = replace_all(&body[hs..he], &old, &new);
        let body2 = cat(&[&body[..hs], &text, &body[he..]]);
        let (s0, s1) = (setter[0].unwrap(), setter[1].unwrap());
        let body3 = cat(&[&body2[..s0], &body2[s1..]]);
        return Some(drop_declaration(&body3, t));
    }
    None
}

fn repeat(step: &dyn Fn(&[char]) -> Option<Text>, body: &[char]) -> Text {
    let mut body = body.to_vec();
    for _ in 0..16 {
        match step(&body) {
            Some(n) => body = n,
            None => break,
        }
    }
    body
}

fn line_of(body: &[char], at: usize) -> (usize, usize) {
    let start = body[..at].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
    let end = body[at..].iter().position(|c| *c == '\n').map_or(body.len(), |p| at + p);
    (start, end)
}

fn in_place_one(body: &[char]) -> Option<Text> {
    for hit in swaps(body) {
        let x = &hit.x;
        let (start, end) = line_of(body, hit.start);
        let line = &body[start..end];
        let lead = line.iter().take_while(|c| py_isspace(**c)).count();
        let indent = st(&line[..lead]);
        let (before, after) = (&body[start..hit.start], &body[hit.end..end]);
        let later = &body[end..];
        let (xs, whole) = (st(x), st(&body[hit.start..hit.end]));
        if count(later, x) > 0 || declaration(body, x).is_none() {
            continue;
        }
        let rounded = full(&format!(r"[ \t]*({IDENT}) = \(\(u32\) \("), before);
        let summed = full(&format!(r"[ \t]*({IDENT}) = (?:\({CURSOR} \+ )?"), before);
        if let Some(r) = &rounded {
            if full(r" \+ 0xF\) >> 4\) \* 0x10;", after).is_some() {
                let y = group(before, r, 1);
                if y == &x[..] || count(&body[..start], y) != 1 || declaration(body, y).is_none() {
                    continue;
                }
                let text = cs(&format!("{indent}{xs} = {whole};\n{indent}{xs} = ((u32) ({xs} + 0xF) >> 4) << 4;"));
                let new = cat(&[&body[..start], &text, &rename(later, y, x)]);
                return Some(drop_declaration(&new, y));
            }
        }
        let added = full(r" \+ (&?[A-Za-z_]\w*);", after);
        let copied = full(&format!(r"[ \t]*({IDENT}) = "), before);
        if let Some(c) = &copied {
            if after == &cs(";")[..] {
                let p = group(before, c, 1);
                if p != &x[..] && count(&body[..start], p) == 1 && declaration(body, p).is_some() && !has(&format!(r"\b{}\s*>>", st(p)), later) {
                    let new = cat(&[&body[..start], &cs(&format!("{indent}{xs} = {whole};")), &rename(later, p, x)]);
                    return Some(drop_declaration(&new, p));
                }
            }
        }
        if let (Some(s), Some(a)) = (&summed, &added) {
            let (p, base) = (group(before, s, 1), group(after, a, 1));
            if p == &x[..] || p == base || count(&body[..start], p) != 1 || declaration(body, p).is_none() {
                continue;
            }
            if base == &cs(CURSOR)[..] {
                if count(later, &cs(CURSOR)) > 0 {
                    continue;
                }
                let new = cat(&[&body[..start], &cs(&format!("{indent}{xs} = {whole};\n{indent}{CURSOR} += {xs};")), &rename(later, p, &cs(CURSOR))]);
                return Some(drop_declaration(&new, p));
            }
            let text = cs(&format!("{indent}{xs} = {whole};\n{indent}{} = {xs} + {};", st(p), st(base)));
            return Some(cat(&[&body[..start], &text, later]));
        }
    }
    None
}

fn is_array(source: &[char], symbol: &[char]) -> bool {
    has(&format!(r"\bextern\b[^;()]*\b{}\s*\[", esc(symbol)), source)
}

fn round_step(body: &[char], source: &[char]) -> R {
    let pattern = re_m(&format!(r"^([ \t]*)({IDENT}) = \(\(u32\) \((&?D_[0-9A-Fa-f]{{8}}) \+ 0xF\) >> 4\) \* 0x10;"));
    Some(Some(sub_with(&pattern, body, |t, m| {
        let (indent, y, value) = (st(group(t, m, 1)), group(t, m, 2), group(t, m, 3));
        let ys = st(y);
        let symbol: Text = value.iter().copied().skip_while(|c| *c == '&').collect();
        if declaration(body, y).is_none() {
            return t[m[0].unwrap()..m[1].unwrap()].to_vec();
        }
        let v = if value[0] == '&' || is_array(source, &symbol) { format!("(s32) {}", st(value)) } else { st(value) };
        cs(&format!("{indent}{ys} = {v};\n{indent}{ys} = ((u32) ({ys} + 0xF) >> 4) * 0x10;"))
    })))
}

fn declare_cursor(body: &[char], address: &str) -> Option<Text> {
    let gap = re(GAP).search(body, 0)?;
    let ge = gap[1].unwrap();
    let blank = gap[2].unwrap();
    let pad_len = body[ge..].iter().take_while(|c| **c == ' ' || **c == '\t').count();
    let pad = st(&body[ge..ge + pad_len]);
    Some(cat(&[&body[..blank], &cs(&format!("{pad}s32 {CURSOR};\n")), &body[blank..ge], &cs(&format!("{pad}{CURSOR} = {address};\n")), &body[ge..]]))
}

fn summed_argument(body: &[char], symbol: &str, passed: &[Caps], hit: &Caps) -> R {
    let offset = group(body, hit, 1);
    if declaration(body, offset).is_none() {
        return Some(None);
    }
    let start = body[..hit[0].unwrap()].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
    let lead = body[start..].iter().take_while(|c| **c == ' ' || **c == '\t').count();
    let indent = st(&body[start..start + lead]);
    let Some(first) = re(GAP).search(body, 0) else { return Some(None) };
    if first[1].unwrap() > passed[0][0].unwrap() || passed.last().unwrap()[0].unwrap() > start {
        return Some(None);
    }
    let set_ = re_m(&format!(r"^[ \t]*{} = [^\n;]*;\n", st(offset))).find_all(&body[..start]);
    let at = set_.last().map_or(start, |m| m[1].unwrap());
    let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
    let tail0 = &body[at..];
    let tail = cat(&[slice(tail0, 0, hs.wrapping_sub(at)), &cs(CURSOR), slice_from(tail0, he.wrapping_sub(at))]);
    let mut head = body[..at].to_vec();
    for one in passed.iter().rev() {
        head = cat(&[slice(&head, 0, one[0].unwrap()), &cs(CURSOR), slice_from(&head, one[1].unwrap())]);
    }
    let text = cat(&[&head, &cs(&format!("{indent}{CURSOR} += {};\n", st(offset))), &tail]);
    Some(Some(declare_cursor(&text, &format!("(s32) &{symbol}"))?))
}

fn base_step(body: &[char], source: &[char]) -> R {
    if has(CURSOR, source) {
        return Some(None);
    }
    let found: BTreeSet<Text> = re(r"\bD_[0-9A-Fa-f]{8}\b").find_all(body).iter().map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    for symbol in &found {
        let sy = st(symbol);
        let word = format!(r"(?:\(s32\) )?(?&)?{sy}\b");
        let passed = finditer(
            &re(&format!(r"(?<=[(,] )\(s32\) &?{sy}\b(?=[,)])|(?<=\()\(s32\) &?{sy}\b(?=[,)])")),
            body,
            0,
            body.len(),
        );
        let added = finditer(&re(&format!(r"\+ (&?{sy});")), body, 0, body.len());
        let summed = finditer(&re(&format!(r"(?<=[(,] )(?:\(s32\) )?\(&{sy} \+ ({IDENT})\)(?=[,)])")), body, 0, body.len());
        if passed.len() < 2 || added.len() + summed.len() != 1 || re(&word).find_all(body).len() != passed.len() + 1 {
            continue;
        }
        if !summed.is_empty() {
            if let Some(new) = summed_argument(body, &sy, &passed, &summed[0])? {
                return Some(Some(new));
            }
            continue;
        }
        let (start, end) = line_of(body, added[0][0].unwrap());
        let line = &body[start..end];
        let Some(sum) = full(&format!(r"([ \t]*)({IDENT}) = (.+) \+ &?{sy};"), line) else { continue };
        if count(&body[end..], symbol) > 0 || passed.last().unwrap()[0].unwrap() > start || swaps(line).is_empty() {
            continue;
        }
        let (indent, p, offset) = (st(group(line, &sum, 1)), group(line, &sum, 2), group(line, &sum, 3));
        if count(&body[..start], p) != 1 || declaration(body, p).is_none() {
            continue;
        }
        let Some(first) = re(GAP).search(body, 0) else { continue };
        if first[1].unwrap() > passed[0][0].unwrap() {
            continue;
        }
        let address = format!("(s32) {}", st(group(body, &added[0], 1)));
        let swap = swaps(offset);
        let word_name = if swap.len() == 1 && swap[0].start == 0 && swap[0].end == offset.len() { Some(swap[0].x.clone()) } else { None };
        let total = match &word_name {
            Some(w) if declaration(body, w).is_some() && count(&body[end..], w) == 0 => {
                format!("{indent}{0} = {1};\n{indent}{CURSOR} += {0};", st(w), st(offset))
            }
            _ => format!("{indent}{CURSOR} += {};", st(offset)),
        };
        let later = rename(&body[end..], p, &cs(CURSOR));
        let mut head = body[..start].to_vec();
        for hit in passed.iter().rev() {
            head = cat(&[slice(&head, 0, hit[0].unwrap()), &cs(CURSOR), slice_from(&head, hit[1].unwrap())]);
        }
        let new = cat(&[&head, &cs(&total), &later]);
        let new = drop_declaration(&new, p);
        return Some(Some(declare_cursor(&new, &address)?));
    }
    Some(None)
}

fn pair(name: &str) -> String {
    format!(
        r"^[ \t]*(?P<{name}>{IDENT}) = D_[0-9A-Fa-f]{{8}};\n[ \t]*(?P={name}) = \(\(u32\) \((?P={name}) \+ 0xF\) >> 4\) \* 0x10;\n"
    )
}

fn buffer(body: &[char], _source: &[char]) -> R {
    let pairs = finditer(&re_m(&pair("y")), body, 0, body.len());
    if pairs.len() != 2 {
        return Some(None);
    }
    let (first, second) = (group(body, &pairs[0], 1), group(body, &pairs[1], 1));
    let (one, other) = (declaration(body, first), declaration(body, second));
    let (Some(one), Some(other)) = (one, other) else { return Some(None) };
    if first == second || first_word(&body[one.0..one.1]) != first_word(&body[other.0..other.1]) {
        return Some(None);
    }
    let at = pairs[1][0].unwrap();
    if count(&body[at..], first) > 0 || count(&body[..at], second) != 1 {
        return Some(None);
    }
    let text = cat(&[&body[..at], &rename(&body[at..], second, first)]);
    Some(Some(drop_declaration(&text, second)))
}

fn buffer_first(body: &[char], _source: &[char]) -> R {
    let reads = format!(r"(?:^[ \t]*{IDENT} = M2C_FIELD\({IDENT}, u32 \*, \w+\);\n)+");
    let pattern = re_m(&format!(r"({reads})({})", pair("b")));
    let Some(hit) = pattern.search(body, 0) else { return Some(None) };
    let (reads_t, pair_t) = (group(body, &hit, 1), group(body, &hit, 2));
    if count(reads_t, group(body, &hit, 3)) > 0 {
        return Some(None);
    }
    Some(Some(cat(&[&body[..hit[0].unwrap()], pair_t, reads_t, &body[hit[1].unwrap()..]])))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Option<Vec<(String, Text)>> {
    if source.len() > 128000 || !has("0xFF00", source) {
        return Some(vec![]);
    }
    type Step = &'static dyn Fn(&[char], &[char]) -> R;
    let spell: Step = &|b, _| Some(Some(repeat(&spell_one, b)));
    let inplace: Step = &|b, _| Some(Some(repeat(&in_place_one, b)));
    let steps: [(&str, Step); 4] = [(SPELL, spell), (BASE, &base_step), (INPLACE, inplace), (ROUND, &round_step)];
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut offer = |family: &str, text: Option<Text>| {
        if let Some(t) = text {
            if !seen.contains(&t) {
                seen.push(t.clone());
                out.push((family.to_string(), t));
            }
        }
    };
    let (mut combined, mut used) = (source.to_vec(), 0);
    for (_, step) in &steps {
        if let Some(new) = apply(&combined, name, step)? {
            combined = new;
            used += 1;
        }
    }
    if used > 1 {
        let mut whole = combined.clone();
        for step in [&buffer as &dyn Fn(&[char], &[char]) -> R, &buffer_first] {
            if let Some(n) = apply(&whole, name, step)?.filter(|t| !t.is_empty()) {
                whole = n;
            }
        }
        let hoisted = hoist(&whole, name)?.filter(|t| !t.is_empty());
        offer(WHOLE, Some(hoisted.unwrap_or(whole)));
        offer(BOTH, Some(combined));
    }
    for (family, step) in steps.iter().map(|(f, s)| (*f, *s)).chain([(REUSE, &buffer as Step), (FIRST, &buffer_first as Step)]) {
        offer(family, apply(source, name, step)?);
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "endian_word_load.variants" => {
            if a.len() != 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
