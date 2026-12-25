//! statement_slide.py: one simple statement of a straight-line run moved past the independent statements around it.
//! `variants(source, name, header)` answers `Err(())` where the Python raises (`int(offset, 0)` of a decimal with a
//! leading zero, an unmatched `}`) or the struct layout hands over (`field_offsets::Layouts`).
use super::csource::{strip, sub_with};
use super::field_offsets::Layouts;
use super::integer_repair_support::{view, View, IDENT};
use super::pattern_repairs::{re, re_m};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "statement_slide";
const FAR_FAMILY: &str = "statement_slide_far";
const LIMIT: usize = 40;
const FAR_LIMIT: usize = 80;
pub const REACH: usize = 4;
const GLOBAL: &str = "__global_";
const TYPES: &str = r"(?:s8|u8|s16|u16|s32|u32|f32|int|char|short|long|unsigned|signed)";
const BYTE: &str = r"(?:char|signed\s+char|unsigned\s+char|s8|u8)";
pub const FIELD_P: &str = r"M2C_FIELD\(\s*([A-Za-z_]\w*)\s*,\s*([^,*]+?)\s*\*\s*,\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)";
const FLOAT: &str = r"\b\d+\.\d*[fF]?|\B\.\d+[fF]?";

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Key {
    V(Text),
    F(Text, i128, i128),
}

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn g<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn gopt<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> Option<&'a [char]> {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}
fn full(p: &str, flags: u32, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], flags, t)
}
fn width(t: &[char]) -> i128 {
    match st(t).as_str() {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" => 2,
        "s32" | "u32" | "f32" | "int" => 4,
        _ => 4,
    }
}
fn is_width_name(w: &[char]) -> bool {
    ["s8", "u8", "char", "s16", "u16", "s32", "u32", "f32", "int"].contains(&st(w).as_str())
}
/// `int(text, 0)` for an offset the patterns admit.
fn offset(t: &[char]) -> R<i128> {
    int0(t)?.map(|v| v as i128).ok_or(())
}
fn words(t: &[char]) -> Vec<Text> {
    re(&format!(r"\b{IDENT}\b")).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

pub fn record_cells(text: &[char], layouts: &mut Layouts) -> R<Text> {
    let rx = re(&format!(r"\(\s*\(\s*((?:struct\s+)?{IDENT})\s*\*\s*\)\s*(?:\(\s*({IDENT})\s*\)|({IDENT}))\s*\)\s*->\s*({IDENT})(?!\s*(?:\.|\[|->))"));
    let mut failed = false;
    let out = sub_with(&rx, text, |t, m| {
        let whole = sl(t, m[0].unwrap(), m[1].unwrap()).to_vec();
        let record = match layouts.members(g(t, m, 1)) {
            None => {
                failed = true;
                return whole;
            }
            Some(r) => r,
        };
        let member = record.as_ref().and_then(|r| r.iter().find(|x| x.0 == g(t, m, 4)));
        match member {
            Some(x) if !x.1 && (x.2 == 1 || x.2 == 2 || x.2 == 4) => {
                let kind = match x.2 {
                    1 => "u8",
                    2 => "u16",
                    _ => "u32",
                };
                let base = gopt(t, m, 2).or_else(|| gopt(t, m, 3)).unwrap();
                cs(&format!("M2C_FIELD({}, {kind} *, {})", st(base), x.3))
            }
            _ => whole,
        }
    });
    if failed { Err(()) } else { Ok(out) }
}

pub fn cells(text: &[char]) -> Text {
    let t = sub_with(&re(&format!(r"(?<![\w.>])M2C_FIELD\(\s*&\s*({IDENT})\s*,")), text, |t, m| cs(&format!("M2C_FIELD({GLOBAL}{},", st(g(t, m, 1)))));
    let cast_field = re(&format!(
        r"\*\s*\(\s*\(\s*({TYPES}(?:\s+{TYPES})*)\s*\*\s*\)\s*\(\s*\(\s*\(\s*{BYTE}\s*\*\s*\)\s*({IDENT})\s*\)\s*\+\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)\s*\)"
    ));
    let t = sub_with(&cast_field, &t, |t, m| cs(&format!("M2C_FIELD({}, {} *, {})", st(g(t, m, 2)), st(g(t, m, 1)), st(g(t, m, 3)))));
    let deref_field = re(&format!(
        r"\*\s*\(\s*({TYPES}(?:\s+{TYPES})*)\s*\*\s*\)\s*\(\s*\(\s*{BYTE}\s*\*\s*\)\s*(?:\(\s*({IDENT})\s*\)|({IDENT}))\s*\+\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)"
    ));
    let t = sub_with(&deref_field, &t, |t, m| {
        let base = gopt(t, m, 2).or_else(|| gopt(t, m, 3)).unwrap();
        cs(&format!("M2C_FIELD({}, {} *, {})", st(base), st(g(t, m, 1)), st(g(t, m, 4))))
    });
    let t = sub_with(&re(r"(\w\s*)?\(\s*(M2C_FIELD\([^()]*\))\s*\)"), &t, |t, m| {
        if gopt(t, m, 1).is_some() { t[m[0].unwrap()..m[1].unwrap()].to_vec() } else { g(t, m, 2).to_vec() }
    });
    let cast_global = re(&format!(r"\*\s*\(\s*\(\s*({TYPES}(?:\s+{TYPES})*)\s*\*\s*\)\s*\(?\s*&\s*({IDENT})\s*\)?\s*\)"));
    sub_with(&cast_global, &t, |t, m| cs(&format!("M2C_FIELD({GLOBAL}{}, {} *, 0)", st(g(t, m, 2)), st(g(t, m, 1)))))
}

pub type Effects = (BTreeSet<Key>, BTreeSet<Key>);

pub fn call_re() -> Regex {
    re(&format!(r"\b(?!{TYPES}\b)[A-Za-z_]\w*\s*\("))
}
fn deref_re() -> Regex {
    re(r"(?:^|[-+*/&|^<>=?:(,!~])\s*\*")
}
fn other_re() -> Regex {
    re(r"\[|->|\.|\+\+|--|\bvolatile\b")
}

fn field_keys(part: &[char]) -> R<BTreeSet<Key>> {
    let mut out = BTreeSet::new();
    let field = re(FIELD_P);
    for f in field.find_all(part) {
        let low = offset(g(part, &f, 3))?;
        out.insert(Key::F(g(part, &f, 1).to_vec(), low, low + width(strip(g(part, &f, 2)))));
        out.insert(Key::V(g(part, &f, 1).to_vec()));
    }
    let rest = sub_with(&field, part, |_, _| vec![' ']);
    for ident in words(&rest) {
        let s = st(&ident);
        if !is_width_name(&ident) && !["unsigned", "signed", "short", "long", "void", "M2C_FIELD"].contains(&s.as_str()) {
            out.insert(Key::V(ident));
        }
    }
    Ok(out)
}

pub fn effects(text: &[char]) -> R<Option<Effects>> {
    let text = cells(text);
    let mut depth = 0i64;
    let mut split = None;
    for (pos, &c) in text.iter().enumerate() {
        depth += ("([".contains(c)) as i64 - (")]".contains(c)) as i64;
        if c == '=' && depth == 0 && (pos == 0 || !"=!<>+-*/&|^%".contains(text[pos - 1])) && text.get(pos + 1) != Some(&'=') {
            split = Some(pos);
            break;
        }
    }
    let floats = re(FLOAT);
    let zero = cs("0");
    let Some(split) = split else {
        let Some(compound) = rx(&[&cs(&format!(r"\s*({IDENT})\s*(?:[-+*/%&|^]|<<|>>)=(?!=)\s*(.+?)\s*;?\s*$"))], DOTALL).match_at(&text, 0) else { return Ok(None) };
        let value = crate::modules::wave3_m_util::sub(&floats, &zero, g(&text, &compound, 2), 0);
        if call_re().search(&value, 0).is_some() || deref_re().search(&value, 0).is_some() || other_re().search(&value, 0).is_some() || value.contains(&'&') {
            return Ok(None);
        }
        let target = g(&text, &compound, 1).to_vec();
        let mut names: BTreeSet<Key> = words(&value).into_iter().filter(|i| !is_width_name(i)).map(Key::V).collect();
        names.insert(Key::V(target.clone()));
        return Ok(Some(([Key::V(target)].into_iter().collect(), names)));
    };
    let left = &text[..split];
    let right = crate::modules::wave3_m_util::sub(&floats, &zero, &text[split + 1..], 0);
    let mut joined = left.to_vec();
    joined.extend(cs(" = "));
    joined.extend_from_slice(&right);
    let field = re(FIELD_P);
    let no_fields = sub_with(&field, &joined, |_, _| vec![' ']);
    let stripped = sub_with(&re(&format!(r"\(\s*(?:{TYPES}\s*)+\*+\s*\)")), &no_fields, |_, _| vec![' ']);
    if call_re().search(&stripped, 0).is_some() || deref_re().search(&stripped, 0).is_some() || other_re().search(&stripped, 0).is_some() || left.contains(&'&') {
        return Ok(None);
    }
    let lhs = full(FIELD_P, 0, strip(left));
    let (writes, mut reads);
    match &lhs {
        Some(m) => {
            let l = strip(left);
            let low = offset(g(l, m, 3))?;
            writes = [Key::F(g(l, m, 1).to_vec(), low, low + width(strip(g(l, m, 2))))].into_iter().collect();
            reads = field_keys(&right)?;
            reads.insert(Key::V(g(l, m, 1).to_vec()));
        }
        None => {
            writes = field_keys(left)?;
            reads = field_keys(&right)?;
        }
    }
    Ok(Some((writes, reads)))
}

fn global_cell(cell: &Key, name: &[char]) -> bool {
    let Key::F(base, lo, hi) = cell else { return false };
    let base = st(base);
    let Some(symbol) = base.strip_prefix(GLOBAL) else { return false };
    if symbol == st(name) {
        return true;
    }
    let (b, o) = (full(r"D_([0-9A-Fa-f]{8})", 0, &cs(symbol)), full(r"D_([0-9A-Fa-f]{8})", 0, name));
    let (Some(b), Some(o)) = (b, o) else { return false };
    let bv = i128::from_str_radix(&st(g(&cs(symbol), &b, 1)), 16).unwrap();
    let ov = i128::from_str_radix(&st(g(name, &o, 1)), 16).unwrap();
    let low = bv + lo;
    low - 7 <= ov && ov < bv + hi
}

pub fn clash(a: &BTreeSet<Key>, b: &BTreeSet<Key>) -> bool {
    for x in a {
        for y in b {
            match (x, y) {
                (Key::V(p), Key::V(q)) if p == q => return true,
                (Key::V(n), cell @ Key::F(..)) | (cell @ Key::F(..), Key::V(n)) if global_cell(cell, n) => return true,
                (Key::F(xb, xl, xh), Key::F(yb, yl, yh)) => {
                    if xb == yb && xl < yh && yl < xh {
                        return true;
                    }
                    if xb != yb && (st(xb).starts_with(GLOBAL) != st(yb).starts_with(GLOBAL)) {
                        return true;
                    }
                }
                _ => {}
            }
        }
    }
    false
}

fn union(a: &BTreeSet<Key>, b: &BTreeSet<Key>) -> BTreeSet<Key> {
    a.union(b).cloned().collect()
}

pub fn commutes(one: &[char], two: &[char]) -> R<bool> {
    let (Some(first), Some(second)) = (effects(one)?, effects(two)?) else { return Ok(false) };
    Ok(!(clash(&first.0, &union(&second.0, &second.1)) || clash(&second.0, &first.1)))
}

fn commutes_past_call(one: &[char], two: &[char], locals: &BTreeSet<Text>) -> R<bool> {
    let Some(first) = effects(one)? else { return Ok(false) };
    let lead = {
        let mut i = 0;
        while i < two.len() && py_isspace(two[i]) {
            i += 1;
        }
        &two[i..]
    };
    if ["return", "goto", "break", "continue"].iter().any(|k| lead.starts_with(&cs(k))) {
        return Ok(false);
    }
    let all = union(&first.0, &first.1);
    if all.iter().any(|k| !matches!(k, Key::V(_))) {
        return Ok(false);
    }
    let names: BTreeSet<Text> = all.iter().map(|k| match k { Key::V(n) => n.clone(), Key::F(n, ..) => n.clone() }).collect();
    if !names.is_subset(locals) {
        return Ok(false);
    }
    let mentioned: BTreeSet<Text> = words(two).into_iter().collect();
    Ok(names.is_disjoint(&mentioned))
}

pub fn locals_of(part: &View) -> BTreeSet<Text> {
    let body = sl(&part.clean, part.opening, part.end);
    let mut declared: Vec<Text> = re_m(&format!(
        r"^[ \t]*(?:register\s+)?(?:unsigned\s+)?(?:s8|u8|s16|u16|s32|u32|f32|f64|int|char|short|long|float|double)[ \t]+({IDENT})[ \t]*;"
    ))
    .find_all(body)
    .iter()
    .map(|m| g(body, m, 1).to_vec())
    .collect();
    let signature = sl(&part.clean, 0, part.opening);
    let open = signature.iter().rposition(|&c| c == '(').map_or(0, |p| p + 1);
    let close = signature.iter().rposition(|&c| c == ')').unwrap_or(signature.len().saturating_sub(1));
    let head = sl(signature, open, close);
    for piece in head.split(|&c| c == ',') {
        if let Some(f) = re(&format!(r"({IDENT})\s*$")).search(piece, 0) {
            let many = piece.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).count() > 1;
            if many && !st(piece).contains("volatile") {
                declared.push(g(piece, &f, 1).to_vec());
            }
        }
    }
    declared
        .into_iter()
        .filter(|n| re(&format!(r"(?&)\s*{}\b", st(n))).search(body, 0).is_none())
        .collect()
}

/// `_runs`: maximal runs of consecutive simple `...;` statements, at one block level.
pub fn runs(clean: &[char], start: usize, end: usize) -> R<Vec<Vec<(usize, usize)>>> { runs_min(clean, start, end, 3) }

/// `_runs(clean, start, end, minimum)`.
pub fn runs_min(clean: &[char], start: usize, end: usize, minimum: usize) -> R<Vec<Vec<(usize, usize)>>> {
    let mut runs: Vec<Vec<(usize, usize)>> = vec![];
    let mut stack: Vec<Vec<(usize, usize)>> = vec![vec![]];
    let control = re(r"(?:if|for|while|do|else|switch|return|goto|case|default)\b");
    let decl = format!(r"(?:(?:register|static|const|volatile|unsigned|signed|struct|union)\s+)*[A-Za-z_]\w*(?:\s*\*+\s*|\s+)[A-Za-z_]\w*(?:\s*\[[^\]]*\])?");
    let mut i = start;
    while i < end {
        let c = clean[i];
        if c == '{' {
            // A bare block ends the run around it: a statement must not slide across the block's own writes.
            runs.push(std::mem::take(stack.last_mut().ok_or(())?));
            stack.push(vec![]);
            i += 1;
        } else if c == '}' {
            runs.push(stack.pop().ok_or(())?);
            i += 1;
        } else if py_isspace(c) {
            i += 1;
        } else {
            let mut stop = i;
            let mut depth = 0i64;
            while stop < end {
                let ch = clean[stop];
                depth += ("([".contains(ch)) as i64 - (")]".contains(ch)) as i64;
                if depth == 0 && ";{}".contains(ch) {
                    break;
                }
                stop += 1;
            }
            if stop < end && clean[stop] == ';' {
                let text = &clean[i..stop];
                let stripped: Text = text.iter().filter(|&&x| x != '?').copied().collect();
                let colon = st(&stripped).replace("::", "").contains(':');
                if control.match_at(text, 0).is_some() || colon || full(&decl, 0, strip(text)).is_some() {
                    runs.push(std::mem::take(stack.last_mut().ok_or(())?));
                } else {
                    stack.last_mut().ok_or(())?.push((i, stop + 1));
                }
                i = stop + 1;
            } else {
                runs.push(std::mem::take(stack.last_mut().ok_or(())?));
                i = if stop > i { stop } else { i + 1 };
            }
        }
    }
    runs.push(stack.first().ok_or(())?.clone());
    Ok(runs.into_iter().filter(|r| r.len() >= minimum).collect())
}

/// The members and constant elements of a local record or array, each read as a variable of its own, so that stores to
/// different ones may pass each other. Only for a local that, up to the end of the run, is never used whole or has its
/// address taken: then nothing else can reach its storage.
fn split_aggregates(read: &mut [Text], before: &[char]) {
    let member = re(&format!(r"(?<![\w.>&])({IDENT})\s*(?:\.\s*({IDENT})|\[\s*(\d+|0[xX][0-9a-fA-F]+)\s*\])"));
    let mut names: BTreeSet<Text> = BTreeSet::new();
    for text in read.iter() {
        for m in member.find_all(text) {
            names.insert(g(text, &m, 1).to_vec());
        }
    }
    for name in names {
        let x = st(&name);
        let declaration = re(&format!(r"[;{{]\s*(?:struct\s+)?{IDENT}\s+{x}\s*(?:\[[^\]]*\])?\s*;"));
        let Some(declared) = declaration.search(before, 0) else { continue };
        // what is between the declaration and the run, and what the run does outside its calls: a call that takes the
        // address is never slid across anyway
        let mut rest: Text = before[declared[1].unwrap()..].to_vec();
        for text in read.iter().filter(|t| call_re().search(t, 0).is_none()) {
            rest.push(';'); // not a space: after a name, a `&` that starts the next piece would read as a bitwise and
            rest.extend_from_slice(text);
        }
        if re(&format!(r"(?&)\s*\(?\s*{x}\b|(?<![\w.>]){x}\b(?!\s*[.\[])")).search(&rest, 0).is_some() {
            continue;
        }
        let one = re(&format!(r"(?<![\w.>]){x}\s*(?:\.\s*({IDENT})|\[\s*(\d+|0[xX][0-9a-fA-F]+)\s*\])"));
        for text in read.iter_mut() {
            *text = sub_with(&one, text, |t, m| {
                let part = if m[2].is_some() { g(t, m, 1) } else { g(t, m, 2) };
                cs(&format!("{x}__part_{}", st(part)))
            });
        }
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let safe = locals_of(&part);
    let mut layouts = if part.clean.windows(2).any(|w| w == ['-', '>']) { Some(Layouts::new(source, header)) } else { None };
    let last = part.clean[part.opening..part.end.min(part.clean.len())].iter().rposition(|&c| c == '}').ok_or(())? + part.opening;
    let mut found: Vec<(usize, Text)> = vec![];
    for run in runs(&part.clean, part.opening + 1, last)? {
        let texts: Vec<Text> = run.iter().map(|&(s, e)| sl(source, s, e).to_vec()).collect();
        let mut read: Vec<Text> = vec![];
        for t in &texts {
            read.push(match layouts.as_mut() {
                Some(l) => record_cells(t, l)?,
                None => t.clone(),
            });
        }
        let plain = read.clone();
        split_aggregates(&mut read, &part.clean[part.opening..run[0].0]);
        for index in 0..texts.len() {
            // a store to a member often has the whole record's initialisation to cross
            let reach = if plain[index] != read[index] { REACH * 2 } else { REACH };
            for step in 1..=reach {
                for sign in [1i64, -1] {
                    let target = index as i64 + sign * step as i64;
                    if target < 0 || target >= texts.len() as i64 {
                        continue;
                    }
                    let target = target as usize;
                    let (lo, hi) = (index.min(target), index.max(target));
                    let mut ok = true;
                    for k in lo..=hi {
                        if k == index {
                            continue;
                        }
                        if !(commutes(&read[index], &read[k])? || commutes_past_call(&read[index], &read[k], &safe)?) {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        let mut order: Vec<usize> = (0..texts.len()).collect();
                        let moved = order.remove(index);
                        order.insert(target, moved);
                        let mut child: Text = source[..run[0].0].to_vec();
                        for (k, &o) in order.iter().enumerate() {
                            if k > 0 {
                                child.extend_from_slice(sl(source, run[k - 1].1, run[k].0));
                            }
                            child.extend_from_slice(sl(source, run[o].0, run[o].1));
                        }
                        child.extend_from_slice(sl(source, run[run.len() - 1].1, source.len()));
                        found.push((step, child));
                    }
                }
            }
        }
    }
    found.sort_by_key(|f| f.0);
    let mut result: Vec<Text> = vec![];
    for (_, child) in found {
        if child != source && !result.contains(&child) {
            result.push(child);
        }
        if result.len() >= LIMIT + FAR_LIMIT {
            break;
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (k, c) in result.into_iter().enumerate() {
        out.push((if k < LIMIT { FAMILY } else { FAR_FAMILY }.to_string(), c));
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "statement_slide.variants" => Some(match variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] }) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod bare_block_tests {
    use super::*;

    #[test]
    fn slides_member_stores_of_a_local_record_that_nothing_else_reaches() {
        let source = cs("void f(void) {\n    Cfg cfg;\n    cfg.a = 1;\n    cfg.b = 2;\n    cfg.c = 3;\n    g(&cfg);\n}\n");
        let got = variants(&source, &cs("f"), &[]).unwrap();
        assert!(got.iter().any(|(_, t)| st(t).contains("cfg.c = 3;\n    cfg.a = 1;")), "{}", got.len());
        let aliased = cs("void f(void) {\n    Cfg cfg;\n    p = &cfg;\n    cfg.a = 1;\n    M2C_FIELD(p, s32 *, 0) = 2;\n    cfg.c = 3;\n}\n");
        assert!(variants(&aliased, &cs("f"), &[]).unwrap().iter().all(|(_, t)| !st(t).contains("cfg.c = 3;\n    cfg.a")));
    }

    #[test]
    fn a_member_is_split_unless_the_record_has_its_address_taken() {
        let split = |read: &[&str]| {
            let mut read: Vec<Text> = read.iter().map(|t| cs(t)).collect();
            split_aggregates(&mut read, &cs("{ Cfg cfg;"));
            read.iter().any(|t| st(t).contains("__part_"))
        };
        assert!(split(&["flags & cfg.a", "ok && cfg.b"])); // a bitwise and a logical and, not addresses
        assert!(!split(&["p = &cfg.a", "cfg.b"]));
        assert!(!split(&["x", "&cfg.a", "cfg.b"])); // an address that starts its own piece, after a name
    }

    #[test]
    fn never_slides_a_statement_across_a_bare_block() {
        // `t <<= 2` must stay after the block that assigns `t`
        let src = "void f(s32 y, s32 k) {\n    s32 t;\n    s32 a;\n    s32 b;\n    a = y + 1;\n    b = y + 2;\n    {\n        s32 p = y + 16;\n        t = k - p;\n    }\n    t <<= 2;\n    a = a + 3;\n    b = b + 4;\n    g(a, b, t);\n}\n";
        let kids = variants(&cs(src), &cs("f"), &[]).unwrap();
        for (_, k) in &kids {
            let k = st(k);
            let shift = k.find("t <<= 2;").unwrap();
            assert!(shift > k.find("t = k - p;").unwrap(), "{k}");
        }
    }
}
