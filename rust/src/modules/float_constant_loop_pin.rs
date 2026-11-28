//! float_constant_loop_pin.py: a float constant the target loads inside a loop, pinned in a local so loop.c cannot hoist it.
//! Complete for every argument (`asm` may be absent: `None`).
use super::csource::{blank, find};
use super::loop_address_hoist_repairs::loops_of;
use super::pattern_repairs::{close, finditer, re};
use super::cs;
use crate::scan::{py_isalnum, py_isspace};

const FAMILY: &str = "float_constant_loop_pin";
const LIMIT: usize = 6;
const PREFIX: &str = "__repair_pin_";
const RELATIONAL: [&str; 6] = ["<=", ">=", "==", "!=", "<", ">"];
const COMPOUND: [&str; 4] = ["+=", "-=", "*=", "/="];

type Text = Vec<char>;
type Places = Vec<(usize, usize)>;

fn ends(t: &[char], suffix: &str) -> bool {
    t.ends_with(&cs(suffix))
}

/// `_left_operator`: the operator just before `at` when it makes a literal a plain operand, else empty.
fn left_operator(clean: &[char], at: usize) -> bool {
    let mut i = at;
    while i > 0 && py_isspace(clean[i - 1]) {
        i -= 1;
    }
    let head = &clean[..i];
    if COMPOUND.iter().any(|c| ends(head, c)) {
        return true;
    }
    for op in RELATIONAL {
        if ends(head, op) && !((op == "<" || op == ">") && (ends(head, "<<") || ends(head, ">>") || ends(head, "->"))) {
            return true;
        }
    }
    if i > 0 && (clean[i - 1] == '*' || clean[i - 1] == '/') {
        return true;
    }
    if i > 0 && (clean[i - 1] == '+' || clean[i - 1] == '-') && !["++", "--", "+=", "-=", "->"].iter().any(|s| ends(head, s)) {
        let before = super::wave3_m_util::rstrip(&clean[..i - 1]);
        if let Some(&c) = before.last() {
            if py_isalnum(c) || c == '_' || c == ')' || c == ']' {
                return true;
            }
        }
    }
    false
}

fn right_operator(clean: &[char], at: usize) -> bool {
    let mut i = at;
    while i < clean.len() && py_isspace(clean[i]) {
        i += 1;
    }
    let rest = &clean[i.min(clean.len())..(i + 2).min(clean.len())];
    let starts = |p: &str| rest.starts_with(&cs(p));
    for op in RELATIONAL {
        if starts(op) && !(starts("<<") || starts(">>")) {
            return true;
        }
    }
    let first = rest.first().copied();
    let second = rest.get(1).copied();
    if matches!(first, Some('*') | Some('/')) && second != Some('=') {
        return true;
    }
    if matches!(first, Some('+') | Some('-')) && !(second == Some('=') || second == first || second == Some('>')) {
        return true;
    }
    false
}

fn occurrences(clean: &[char], spans: &[(usize, usize)]) -> Vec<(Text, Places)> {
    let float = re(r"(?<![\w.])(?:\d+\.\d*|\.\d+)(?:[eE][+-]?\d+)?[fF]?(?![\w.])");
    let mut found: Vec<(Text, Places)> = vec![];
    for &(start, end) in spans {
        for m in finditer(&float, clean, start, end) {
            let (s, e) = (m[0].unwrap(), m[1].unwrap());
            if !(left_operator(clean, s) || right_operator(clean, e)) {
                continue;
            }
            let text = clean[s..e].to_vec();
            match found.iter_mut().find(|(t, _)| *t == text) {
                Some((_, places)) => places.push((s, e)),
                None => found.push((text, vec![(s, e)])),
            }
        }
    }
    for (_, places) in found.iter_mut() {
        places.sort();
        places.dedup();
    }
    found
}

fn kind(text: &[char]) -> &'static str {
    if matches!(text.last(), Some('f') | Some('F')) { "f32" } else { "f64" }
}

fn build(source: &[char], opening: usize, chosen: &[(Text, Places)], initial: bool) -> Text {
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut declarations: Vec<Text> = vec![];
    for (number, (text, places)) in chosen.iter().enumerate() {
        let name = format!("{PREFIX}{number}");
        let mut d = cs(&format!("{} {name}", kind(text)));
        if initial {
            d.extend(cs(" = "));
            d.extend_from_slice(text);
        }
        d.push(';');
        declarations.push(d);
        for &(s, e) in places {
            let mut n = cs(&format!("({name} = "));
            n.extend_from_slice(text);
            n.push(')');
            edits.push((s, e, n));
        }
    }
    edits.sort_by(|a, b| b.cmp(a));
    let mut src = source.to_vec();
    for (s, e, n) in &edits {
        let mut t = src[..(*s).min(src.len())].to_vec();
        t.extend_from_slice(n);
        t.extend_from_slice(&src[(*e).min(src.len())..]);
        src = t;
    }
    let shift: isize = edits.iter().filter(|x| x.0 < opening).map(|(s, e, n)| n.len() as isize - (*e as isize - *s as isize)).sum();
    let point = ((opening as isize + shift + 1).max(0) as usize).min(src.len());
    let mut out = src[..point].to_vec();
    out.extend(cs("\n    "));
    for (k, d) in declarations.iter().enumerate() {
        if k > 0 {
            out.extend(cs("\n    "));
        }
        out.extend_from_slice(d);
    }
    out.extend_from_slice(&src[point..]);
    out
}

/// `variants(source, name, asm=None)`.
pub fn variants(source: &[char], name: &[char], asm: Option<&[char]>) -> Vec<(String, Text)> {
    let none = vec![];
    let Some(sp) = find(source, name) else { return none };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return none };
    let Some(end) = close(&clean, opening, '{', '}') else { return none };
    if re(&regex_lit(PREFIX)).search(&clean, 0).is_some() {
        return none;
    }
    if let Some(a) = asm {
        if re(r"\bmtc1\b").search(a, 0).is_none() {
            return none;
        }
    }
    let loops = loops_of(&clean, opening, end);
    if loops.is_empty() {
        return none;
    }
    let found = occurrences(&clean, &loops);
    let repeated: Vec<(Text, Places)> = found.iter().filter(|(_, p)| p.len() >= 2).cloned().collect();
    let mut results: Vec<(String, Text)> = vec![];
    let mut add = |chosen: &[(Text, Places)], initial: bool| {
        if chosen.is_empty() {
            return;
        }
        let text = build(source, opening, chosen, initial);
        let item = (FAMILY.to_string(), text);
        if item.1 != source && !results.contains(&item) {
            results.push(item);
        }
    };
    add(&repeated, false);
    add(&found, true);
    if repeated.len() > 1 {
        for x in &repeated {
            add(std::slice::from_ref(x), false);
        }
    }
    if found.len() > 1 {
        for x in &found {
            if !repeated.iter().any(|(t, _)| *t == x.0) {
                add(std::slice::from_ref(x), true);
            }
        }
    }
    results.truncate(LIMIT);
    results
}

/// A plain substring search written as a pattern (`PREFIX in clean`).
fn regex_lit(s: &str) -> String {
    s.to_string()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_constant_loop_pin.variants" => {
            let asm = a.get(2).filter(|x| **x != "none").map(|x| text(x));
            Some(list(&variants(&text(a[0]), &text(a[1]), asm.as_deref()), |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}
