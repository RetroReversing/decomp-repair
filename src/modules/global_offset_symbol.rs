//! global_offset_symbol.py: a field read through a global's address and an offset, written as the global the game
//! declared at that address (the inverse of `global_read_via_base`). A base that has been renamed is
//! `global_offset_renamed`'s.
use super::csource::sub;
use super::global_offset_renamed::volatile_read;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::HashMap;

type Text = Vec<char>;

const FAMILY: &str = "global_offset_symbol";
const LIMIT: usize = 8;
const REACH: i128 = 0x1000;
const SCALARS: [&str; 10] = ["s8", "u8", "s16", "u16", "s32", "u32", "int", "char", "short", "long"];
const NUMBER: &str = r"-?\s*(?:0[xX][0-9A-Fa-f]+|\d+)";
const BASE: &str = r"(?&)?\s*(?P<base>D_[0-9A-Fa-f]{8})";

fn type_pat() -> String {
    format!(r"(?P<type>(?:unsigned\s+|signed\s+)?(?:{}))", SCALARS.join("|"))
}

fn cast() -> Regex {
    re(&(r"\(\s*\*\s*\(\s*".to_string()
        + &type_pat()
        + r"\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*"
        + BASE
        + r"\s*\+\s*(?P<k>\(?\s*"
        + NUMBER
        + r"\s*\)?)\s*\)\s*\)"))
}

fn field() -> Regex {
    re(&(r"M2C_FIELD\(\s*".to_string() + BASE + r"\s*,\s*" + &type_pat() + r"\s*\*\s*,\s*(?P<k>\(?\s*" + NUMBER + r"\s*\)?)\s*\)"))
}

fn external() -> Regex {
    re_m(&format!(
        r"(?m)^[ \t]*(?:extern[ \t]+)?(?P<type>(?:(?:const|volatile|unsigned|signed)[ \t]+)*{IDENT})[ \t]+(?P<name>D_[0-9A-Fa-f]{{8}})[ \t]*(?P<array>\[[^\]\n]*\])?[ \t]*;"
    ))
}

/// `_canon`.
fn canon(kind: &[char]) -> Text {
    let words: Vec<&[char]> = kind.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
    let mut joined: Text = vec![];
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            joined.push(' ');
        }
        joined.extend_from_slice(w);
    }
    let s: String = joined.iter().collect();
    let alias = match s.as_str() {
        "int" => "s32",
        "char" => "s8",
        "short" => "s16",
        "unsigned char" => "u8",
        "unsigned short" => "u16",
        "unsigned int" => "u32",
        "unsigned" => "u32",
        "signed char" => "s8",
        "signed short" => "s16",
        "signed int" => "s32",
        "long" => "s32",
        _ => return joined,
    };
    alias.chars().collect()
}

fn named(r: &Regex, m: &[Option<usize>], t: &[char], n: &str) -> Option<Text> {
    let g = r.names[n];
    Some(t[m[2 * g]?..m[2 * g + 1]?].to_vec())
}

type Known = HashMap<Text, (Text, bool)>;

/// `_declared`.
fn declared(text: &[char], out: &mut Known) {
    let r = external();
    for m in finditer(&r, text, 0, text.len()) {
        let ty = named(&r, &m, text, "type").unwrap();
        let ts: String = ty.iter().collect();
        if ts == "return" || ts == "goto" || ts == "typedef" {
            continue;
        }
        out.insert(named(&r, &m, text, "name").unwrap(), (canon(&ty), named(&r, &m, text, "array").is_some_and(|a| !a.is_empty())));
    }
}

/// `_number`: `None` where Python's `int(.., 0)` raises (a decimal with a leading zero).
fn number(t: &[char]) -> Option<i128> {
    let t: Text = t.iter().filter(|&&c| !(c == '(' || c == ')' || py_isspace(c))).copied().collect();
    let (neg, digits) = match t.first() {
        Some('-') => (true, &t[1..]),
        _ => (false, &t[..]),
    };
    let v = if digits.len() >= 2 && digits[0] == '0' && (digits[1] == 'x' || digits[1] == 'X') {
        super::pattern_repairs::py_int(digits, 16)?
    } else {
        if !digits.iter().all(|c| c.is_ascii_digit()) || (digits.len() > 1 && digits[0] == '0' && digits.iter().any(|&c| c != '0')) {
            return None;
        }
        super::pattern_repairs::py_int(digits, 10)?
    };
    Some(if neg { -v } else { v })
}

type Site = (usize, usize, Text, Text, i128);

/// `_sites`; `None` where Python raises.
fn sites(clean: &[char], opening: usize, end: usize) -> Option<Vec<Site>> {
    let mut found: Vec<Site> = vec![];
    for r in [cast(), field()] {
        for m in finditer(&r, clean, opening, end) {
            let base = named(&r, &m, clean, "base").unwrap();
            let ty = canon(&named(&r, &m, clean, "type").unwrap());
            found.push((m[0].unwrap(), m[1].unwrap(), base, ty, number(&named(&r, &m, clean, "k").unwrap())?));
        }
    }
    found.sort();
    Some(found)
}

fn declaration_point(clean: &[char], name: &[char], opening: usize) -> Option<usize> {
    let esc: String = super::escape(name).iter().collect();
    let heads = re(&format!(r"\b{esc}\s*\(")).find_all(&clean[..opening]);
    let last = heads.last()?[0].unwrap();
    Some(clean[..last].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1))
}

/// `variants(source, name, header='')`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut known: Known = HashMap::new();
    declared(&clean[..part.opening], &mut known);
    let comments = rx(&[&cs(r"/\*.*?\*/|//[^\n]*")], DOTALL);
    declared(&sub(&comments, header, &[]), &mut known);
    let scalars: Vec<Text> = SCALARS.iter().map(|t| canon(&cs(t))).collect();
    let mut groups: Vec<((Text, Text), Vec<(usize, usize)>)> = vec![];
    for (start, end, base, kind, offset) in sites(clean, part.opening, part.end)? {
        if !known.contains_key(&base) || offset == 0 || offset.abs() > REACH {
            continue;
        }
        let (kt, arr) = &known[&base];
        if !scalars.contains(&canon(kt)) && !arr {
            continue;
        }
        let basestr: String = base[2..].iter().collect();
        let address = i128::from_str_radix(&basestr, 16).unwrap() + offset;
        if !(0..=0xFFFF_FFFF).contains(&address) {
            continue;
        }
        let symbol: Text = format!("D_{address:08X}").chars().collect();
        if let Some(k) = known.get(&symbol) {
            if *k != (kind.clone(), false) {
                continue;
            }
        }
        let key = (symbol, kind);
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push((start, end)),
            None => groups.push((key, vec![(start, end)])),
        }
    }
    let mut result = vec![];
    for ((symbol, kind), uses) in &groups {
        let point = if known.contains_key(symbol) { None } else { declaration_point(clean, name, part.opening) };
        if !known.contains_key(symbol) && point.is_none() {
            continue;
        }
        let mut choices: Vec<Vec<(usize, usize)>> = vec![uses.clone()];
        if uses.len() > 1 {
            choices.extend(uses.iter().map(|&u| vec![u]));
        }
        for choice in choices {
            let mut edits: Vec<(usize, usize, Text)> = choice.iter().map(|&(a, b)| (a, b, symbol.clone())).collect();
            if let Some(p) = point {
                let mut r: Text = "extern ".chars().collect();
                r.extend_from_slice(kind);
                r.push(' ');
                r.extend_from_slice(symbol);
                r.extend(";\n".chars());
                edits.push((p, p, r));
            }
            result.push((FAMILY.to_string(), edit(source, &edits)));
            // `lbu; sll; sra` off a symbol: only a volatile byte keeps its sign extension apart from the load.
            if let Some(p) = point.filter(|_| choice.iter().all(|&(a, _)| volatile_read(clean, a, kind))) {
                let mut with = edits.clone();
                for e in with.iter_mut().filter(|e| e.0 == p && e.1 == p) {
                    e.2.splice("extern ".len().."extern ".len(), "volatile ".chars());
                }
                result.push((FAMILY.to_string(), edit(source, &with)));
            }
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_offset_symbol.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
