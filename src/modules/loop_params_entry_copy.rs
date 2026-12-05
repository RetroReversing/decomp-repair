//! loop_params_entry_copy.py: every parameter the loops read copied into a local at the top, all of them at once.
//! Complete for every argument.
use super::integer_repair_support::{address_taken, edit, view, View};
use super::pattern_repairs::{close, group, re, rstrip, slice, slice_from};
use super::wave3_m_util::{find_ch, fullmatch, lstrip, strip};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "loop_params_entry_copy";
const STACK: &str = "stack_params_entry_copy";
const IDENT: &str = r"[A-Za-z_]\w*";
const CONSTANT: &str = r"(?:-?(?:0x[0-9A-Fa-f]+|\d+(?:\.\d*)?)[uUfFlL]*|NULL)";
const NARROW: &str = r"(?:u8|s8|u16|s16|char|short|(?:unsigned|signed)\s+(?:char|short))";
const TYPE: &str = r"(?:(?:unsigned|signed|const|struct)\s+)*[A-Za-z_]\w*(?:\s*\*+)?";

fn txt(t: &[char]) -> String { t.iter().collect() }

/// `_parameters(part)`: `(offset, length, name, type)` of each parameter.
fn parameters(part: &View) -> Vec<(usize, usize, Text, Text)> {
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = re(r"\(([^()]*)\)\s*$").search(head, 0) else { return vec![] };
    let (s1, e1) = (sig[2].unwrap(), sig[3].unwrap());
    let inner = &head[s1..e1];
    let st = strip(inner);
    if st.is_empty() || txt(st) == "void" { return vec![]; }
    let mut found = vec![];
    let mut position = s1;
    let pat = cs(&format!(r"(\s*)({TYPE})\s*(?<=[\s*])({IDENT})(\s*)"));
    for piece in inner.split(|&c| c == ',') {
        let Some(m) = fullmatch(&[&pat], 0, piece) else { return vec![] };
        let l1 = m[3].unwrap() - m[2].unwrap();
        let l4 = m[9].unwrap() - m[8].unwrap();
        found.push((position + l1, piece.len() - l1 - l4, group(piece, &m, 3).to_vec(), strip(group(piece, &m, 2)).to_vec()));
        position += piece.len() + 1;
    }
    found
}

/// `_loops(clean, opening, end)`.
fn loops(clean: &[char], opening: usize, end: usize) -> Text {
    let mut spans: Vec<Text> = vec![];
    for lp in re(r"\b(for|while|do)\b").find_all(slice(clean, opening, end)) {
        let mut at = opening + lp[1].unwrap();
        if txt(&clean[opening + lp[2].unwrap()..opening + lp[3].unwrap()]) != "do" {
            match find_ch(clean, '(', at, end) {
                Some(p) => match close(clean, p, '(', ')') { Some(c) => at = c, None => continue },
                None => continue,
            }
        }
        let rest = slice(clean, at, end);
        let stripped = rest.len() - lstrip(rest).len();
        let stop = if lstrip(rest).first() == Some(&'{') {
            close(clean, at + stripped, '{', '}')
        } else {
            Some(find_ch(clean, ';', at, end).map_or(0, |p| p + 1))
        };
        if let Some(stop) = stop {
            if stop != 0 { spans.push(clean[opening + lp[0].unwrap()..stop].to_vec()); }
        }
    }
    spans.join(&'\n')
}

fn after_declarations(clean: &[char], mut cursor: usize, end: usize) -> usize {
    let pat = re(&format!(r"\s*(?!return\b|goto\b){TYPE}\s*(?<=[\s*]){IDENT}\s*(?:\[[^\];]*\])?\s*;"));
    loop {
        match pat.match_at(slice(clean, cursor, end), 0) {
            None => return cursor,
            Some(m) => cursor += m[1].unwrap(),
        }
    }
}

type Chosen = (usize, usize, Text, Text, bool);

fn word_in(name: &[char], t: &[char]) -> bool { re(&format!(r"(?<![\w.>]){}\b", txt(name))).search(t, 0).is_some() }

/// `_child(source, part, chosen)`.
fn child(source: &[char], part: &View, chosen: &[Chosen]) -> Option<Text> {
    let top = after_declarations(&part.clean, part.opening + 1, part.end);
    let (mut edits, mut declarations, mut copies): (Vec<(usize, usize, Text)>, String, String) = (vec![], String::new(), String::new());
    for (offset, length, name, kind, narrow) in chosen {
        let (n, k) = (txt(name), txt(kind));
        edits.push((*offset, offset + length, cs(&format!("{} {n}_in", if *narrow { "s32" } else { &k }))));
        declarations.push_str(&format!("\n    {k} {n};"));
        copies.push_str(&format!("\n    {n} = {n}_in;"));
    }
    if chosen.iter().any(|c| word_in(&c.2, slice(&part.clean, part.opening + 1, top))) { return None; }
    if top == part.opening + 1 {
        edits.push((top, top, cs(&format!("{declarations}{copies}"))));
    } else {
        edits.push((part.opening + 1, part.opening + 1, cs(&declarations)));
        edits.push((top, top, cs(&copies)));
    }
    Some(edit(source, &edits))
}

/// `_after_clears(clean, cursor, end)`.
fn after_clears(clean: &[char], mut cursor: usize, end: usize) -> (usize, usize) {
    let declarator = format!(r"{IDENT}\s*(?:\[[^\];]*\])?\s*(?:=\s*{CONSTANT}\s*)?");
    let declaration = re(&format!(r"\s*(?!return\b|goto\b){TYPE}\s*(?<=[\s*]){declarator}(?:,\s*\**\s*{declarator})*;"));
    while let Some(m) = declaration.match_at(slice(clean, cursor, end), 0) { cursor += m[1].unwrap(); }
    let declared = cursor;
    let set = re(&format!(r"\s*{IDENT}\s*=\s*{CONSTANT}\s*;"));
    while let Some(m) = set.match_at(slice(clean, cursor, end), 0) { cursor += m[1].unwrap(); }
    (declared, cursor)
}

/// `_stack_child(source, part)`.
fn stack_child(source: &[char], part: &View) -> Option<Text> {
    let (declared, top) = after_clears(&part.clean, part.opening + 1, part.end);
    let body = slice(&part.clean, part.opening + 1, part.end);
    let params = parameters(part);
    let chosen: Vec<&(usize, usize, Text, Text)> = params.iter().skip(4).filter(|(_, _, param, _)| {
        let p = txt(param);
        re(&format!(r"(?<![\w.>]){p}\s*(?:=(?!=)|[-+*/&|^]=|<<=|>>=|\+\+|--)")).search(body, 0).is_some()
            && !address_taken(part.body(), param)
            && re(&format!(r"\b{p}_in\b")).search(&part.clean, 0).is_none()
            && !word_in(param, slice(&part.clean, part.opening + 1, top))
    }).collect();
    if chosen.is_empty() { return None; }
    let mut edits: Vec<(usize, usize, Text)> = chosen.iter().map(|(o, l, p, k)| (*o, o + l, cs(&format!("{} {}_in", txt(k), txt(p))))).collect();
    let declarations: String = chosen.iter().map(|(_, _, p, k)| format!("\n    {} {};", txt(k), txt(p))).collect();
    let copies: String = chosen.iter().map(|(_, _, p, _)| format!("\n    {} = {}_in;", txt(p), txt(p))).collect();
    if declared == top {
        edits.push((top, top, cs(&format!("{declarations}{copies}"))));
    } else {
        edits.push((declared, declared, cs(&declarations)));
        edits.push((top, top, cs(&copies)));
    }
    Some(edit(source, &edits))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|setjmp|longjmp)\b").search(part.body(), 0).is_some() { return vec![]; }
    let lp = loops(&part.clean, part.opening, part.end);
    let (mut words, mut narrows): (Vec<Chosen>, Vec<Chosen>) = (vec![], vec![]);
    let narrow = cs(NARROW);
    for (index, (offset, length, param, kind)) in parameters(&part).into_iter().enumerate() {
        if !word_in(&param, &lp) || address_taken(part.body(), &param) || re(&format!(r"\b{}_in\b", txt(&param))).search(&part.clean, 0).is_some() { continue; }
        if fullmatch(&[&narrow], 0, &kind).is_some() {
            narrows.push((offset, length, param, kind, true));
        } else if index < 4 {
            words.push((offset, length, param, kind, false));
        }
    }
    let mut result: Vec<Text> = vec![];
    let both: Vec<Chosen> = if narrows.is_empty() { vec![] } else { words.iter().cloned().chain(narrows.iter().cloned()).collect() };
    for mut chosen in [words.clone(), both] {
        if chosen.len() > 1 {
            chosen.sort();
            if let Some(t) = child(source, &part, &chosen) {
                if t.as_slice() != source && !result.contains(&t) { result.push(t); }
            }
        }
    }
    let stack = stack_child(source, &part);
    let mut out: Vec<(Text, Text)> = result.into_iter().map(|t| (cs(FAMILY), t)).collect();
    if let Some(s) = stack { out.push((cs(STACK), s)); }
    let _ = (rstrip, slice_from);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_params_entry_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
