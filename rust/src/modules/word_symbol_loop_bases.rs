//! word_symbol_loop_bases.py: byte-offset stores to word-declared symbols in a loop, with the bases and the stored constant
//! held in locals. `variants` is complete for every argument.
use super::frame_padding_repairs::declaration_ends;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::wave3_m_util::{grp, lstrip, rfind_ch};
use super::cs;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "word_symbol_loop_bases";
const PLAIN_FAMILY: &str = "word_symbol_loop_bases_plain";
const WORDS: &str = r"(?:M2C_UNK|M2C_UNK32|s32|u32|int)";
const LITERAL: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_loop_start(clean, low, position)`.
fn loop_start(clean: &[char], low: usize, position: usize) -> Option<usize> {
    let (mut stack, mut boundary, mut depth): (Vec<(usize, usize)>, usize, i64) = (vec![], low, 0);
    for at in low..position {
        match clean[at] {
            '(' => depth += 1,
            ')' => depth -= 1,
            '{' => {
                stack.push((boundary, at));
                boundary = at + 1;
            }
            '}' => {
                stack.pop();
                boundary = at + 1;
            }
            ';' if depth == 0 => boundary = at + 1,
            _ => {}
        }
    }
    let head = re(r"\s*(?:do|for\b[^{}]*|while\b[^{}]*)\s*$");
    for (start, at) in stack {
        let header = &clean[start..at];
        if head.match_at(header, 0).is_some() {
            return Some(start + header.len() - lstrip(header).len());
        }
    }
    None
}

/// The leading spaces and tabs of `clean[line:]`.
fn indent_of(clean: &[char], line: usize) -> Text {
    clean[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

struct Site {
    found: Caps,
    symbol: Text,
    start: usize,
}

/// `_narrowing(clean, low, end, sites, store)`.
fn narrowing(clean: &[char], low: usize, end: usize, sites: &[Site], store: &Option<Caps>) -> Vec<Edit> {
    let Some(store) = store else { return vec![] };
    let kind = grp(clean, store, 1).unwrap().to_vec();
    let mut edits = vec![];
    let upto = &clean[..end.min(clean.len())];
    let assign = re(&format!(r"({IDENT})\s*=\s*\(\s*({WORDS})\s*\*\s*\)\s*(\([^;]*\))\s*;"));
    for found in finditer(&assign, upto, 0, upto.len()) {
        let (ss, se) = (found[6].unwrap(), found[7].unwrap());
        if found[0].unwrap() < low || !sites.iter().any(|s| ss <= s.found[0].unwrap() && s.found[0].unwrap() < se) {
            continue;
        }
        let local = st(grp(clean, &found, 1).unwrap());
        let Some(declaration) = re_m(&format!(r"^[ \t]*({WORDS})\s*\*\s*{local}\s*;")).search(upto, 0) else { continue };
        let region = &clean[low.min(upto.len())..upto.len()];
        let uses = re(&format!(r"(?<![\w.>]){local}\b")).find_all(region).len();
        let stores = re_m(&format!(r"^[ \t]*\*\s*{local}\s*=\s*{LITERAL}\s*;")).find_all(region).len();
        if uses != 2 + stores {
            continue;
        }
        edits.push((declaration[2].unwrap(), declaration[3].unwrap(), kind.clone()));
        edits.push((found[4].unwrap(), found[5].unwrap(), kind.clone()));
    }
    edits
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, low) = (&part.clean, part.opening + 1);
    let decl = re_m(&format!(r"^[ \t]*extern\s+{WORDS}\s+({IDENT})\s*;"));
    let words: Vec<Text> = decl.find_all(clean).iter().map(|m| clean[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    if words.is_empty() {
        return vec![];
    }
    let upto = &clean[..part.end.min(clean.len())];
    let sum = re(&format!(
        r"\(\s*([^()&;=]+?)\s*\+\s*&\s*({IDENT})\s*\)|\(\s*&\s*({IDENT})\s*\+\s*([^()&;=]+?)\s*\)"
    ));
    let mut sites: Vec<Site> = vec![];
    for found in finditer(&sum, upto, 0, upto.len()) {
        let symbol = grp(clean, &found, 2).or_else(|| grp(clean, &found, 3)).unwrap().to_vec();
        if found[0].unwrap() < low || !words.contains(&symbol) {
            continue;
        }
        let Some(start) = loop_start(clean, low, found[0].unwrap()) else { continue };
        sites.push(Site { found, symbol, start });
    }
    if sites.is_empty() {
        return vec![];
    }
    let loop_at = sites.iter().map(|s| s.start).min().unwrap();
    sites.retain(|s| s.start == loop_at);
    let mut order: Vec<Text> = vec![];
    for s in &sites {
        if !order.contains(&s.symbol) {
            order.push(s.symbol.clone());
        }
    }
    let names: Vec<String> = (0..order.len()).map(|k| format!("base{}", k + 1)).collect();
    let name_of = |sym: &Text| names[order.iter().position(|o| o == sym).unwrap()].clone();
    let body = &clean[low..part.end.min(clean.len())];
    if names.iter().any(|n| re(&format!(r"\b{n}\b")).search(body, 0).is_some()) || re(r"\bval\b").search(body, 0).is_some() {
        return vec![];
    }
    let mut edits: Vec<Edit> = vec![];
    for s in &sites {
        let (fs, fe) = (s.found[0].unwrap(), s.found[1].unwrap());
        let (at, amp) = if grp(clean, &s.found, 2).is_some() {
            (s.found[4].unwrap(), rfind_ch(clean, '&', fs, fe).unwrap())
        } else {
            (s.found[6].unwrap(), (fs..clean.len()).find(|&i| clean[i] == '&').unwrap())
        };
        edits.push((amp, at + s.symbol.len(), cs(&name_of(&s.symbol))));
    }
    let store_re = re(&format!(r"\*\s*\(\s*(s8|u8|char|s16|u16)\s*\*\s*\)\s*(\([^;]*\))\s*=\s*({LITERAL})\s*;"));
    let store = finditer(&store_re, upto, 0, upto.len())
        .into_iter()
        .find(|m| sites.iter().any(|s| m[4].unwrap() <= s.found[0].unwrap() && s.found[0].unwrap() < m[5].unwrap()));
    let narrow = narrowing(clean, low, part.end, &sites, &store);
    let line = rfind_ch(clean, '\n', 0, loop_at).map_or(0, |p| p + 1);
    let indent = st(&indent_of(clean, line));
    let ends = declaration_ends(&part);
    let Some(&last) = ends.last() else { return vec![] };
    let mut children = vec![];
    for (family, constant) in [(FAMILY, store.clone()), (PLAIN_FAMILY, None)] {
        if family == FAMILY && store.is_none() {
            continue;
        }
        let mut lines: Vec<String> = order.iter().map(|sym| format!("{indent}{} = (s32)&{};\n", name_of(sym), st(sym))).collect();
        let mut declarations: Vec<String> = order.iter().map(|sym| format!("s32 {};", name_of(sym))).collect();
        let mut more = edits.clone();
        if let Some(c) = &constant {
            let value = st(grp(clean, c, 3).unwrap());
            lines.insert(1.min(lines.len()), format!("{indent}val = {value};\n"));
            declarations.push(format!("{} val;", st(grp(clean, c, 1).unwrap())));
            more.push((c[6].unwrap(), c[7].unwrap(), cs("val")));
        }
        let ind = st(&indent_of(clean, rfind_ch(clean, '\n', 0, last).map_or(0, |p| p + 1)));
        let decls: String = declarations.iter().map(|d| format!("\n{ind}{d}")).collect();
        more.push((last, last, cs(&decls)));
        more.push((line, line, cs(&lines.concat())));
        more.extend(narrow.iter().cloned());
        children.push((cs(family), edit(&part.source, &more)));
    }
    children
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_symbol_loop_bases.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
