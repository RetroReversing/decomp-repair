//! float_role_twins.py: one float constant local split into a twin per call-argument role, and toggles between twins that
//! hold the same literal. `variants(source, name)` is complete.
use super::integer_repair_support::{split_args, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice};
use super::{cs, escape};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "float_role_twins";
const TOGGLE: &str = "float_twin_toggle";
const LIMIT: usize = 6;
const TOGGLE_LIMIT: usize = 64;
const FLOAT: &str = r"(?:\d+\.\d*|\.\d+)(?:[eE][+-]?\d+)?[fF]?";
const KEYWORDS: [&str; 9] = ["if", "while", "for", "switch", "return", "sizeof", "else", "do", "case"];
const TYPES: [&str; 20] = [
    "f32", "f64", "float", "double", "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "int", "char", "short", "long", "unsigned", "signed", "void", "const",
];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn decl_re() -> crate::pyre::Regex {
    re(&format!(r"(?m)(^[ \t]*)(f32|float)[ \t]+({IDENT})[ \t]*=[ \t]*({FLOAT})[ \t]*;[ \t]*\n"))
}

type Call = (Text, usize);

/// `_enclosing_call`: (callee, argument index) of the innermost call whose argument list holds `at`.
fn enclosing_call(clean: &[char], at: usize, low: usize) -> Option<Call> {
    let mut depth = 0i64;
    let mut pos = at;
    while pos > low {
        pos -= 1;
        let c = clean[pos];
        if ")]}".contains(c) {
            depth += 1;
        } else if "([{".contains(c) {
            if depth > 0 {
                depth -= 1;
                continue;
            }
            if c != '(' {
                return None;
            }
            let region = slice(clean, low, pos);
            if let Some(head) = re(&format!(r"({IDENT})\s*$")).search(region, 0) {
                let h = st(group(region, &head, 1));
                if !KEYWORDS.contains(&h.as_str()) && !TYPES.contains(&h.as_str()) {
                    let end = match close(clean, pos, '(', ')') {
                        Some(e) if e != 0 => e,
                        _ => return None,
                    };
                    let args = split_args(slice(clean, pos + 1, end - 1));
                    for (index, (start, stop)) in args.iter().enumerate() {
                        if pos + 1 + start <= at && at < pos + 1 + stop {
                            return Some((group(region, &head, 1).to_vec(), index));
                        }
                    }
                    return None;
                }
            }
        } else if c == ';' {
            return None;
        }
    }
    None
}

fn reads(clean: &[char], name: &[char], low: usize, high: usize, declared: (usize, usize)) -> Vec<(usize, usize)> {
    let region = slice(clean, low, high);
    let mut found = vec![];
    for hit in re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(region) {
        let start = low + hit[0].unwrap();
        if declared.0 <= start && start < declared.1 {
            continue;
        }
        found.push((start, low + hit[1].unwrap()));
    }
    found
}

/// The checks `_candidates` and `_twin_groups` share: one declaration of the name, never assigned, stepped or address-taken.
fn plain_local(clean: &[char], decl: &Caps, name: &[char], low: usize, high: usize) -> bool {
    let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
    let prefix = rstrip(slice(clean, low, ds));
    if let Some(&c) = prefix.last() {
        if !";{}".contains(c) {
            return false;
        }
    }
    let n = esc(name);
    let body = slice(clean, low, high);
    if re(&format!(r"\b(?:f32|float|f64|double|{IDENT})\s*\**\s*{n}\s*[;=,\[]")).find_all(body).len() != 1 {
        return false;
    }
    let assign = re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)|(?&)\s*{n}\b"
    ));
    assign.search(slice(clean, de, high), 0).is_none()
}

struct Candidate {
    name: Text,
    kind: Text,
    value: Text,
    span: (usize, usize),
    uses: Vec<(usize, usize, Option<Call>)>,
    indent: Text,
}

fn candidates(part: &View) -> Vec<Candidate> {
    let clean = &part.clean;
    let (low, high) = (part.opening + 1, part.end - 1);
    let mut result = vec![];
    for decl in finditer(&decl_re(), clean, low, high) {
        let name = group(clean, &decl, 3).to_vec();
        if !plain_local(clean, &decl, &name, low, high) {
            continue;
        }
        let mut uses = vec![];
        for (start, end) in reads(clean, &name, decl[1].unwrap(), high, (decl[0].unwrap(), decl[1].unwrap())) {
            uses.push((start, end, enclosing_call(clean, start, low)));
        }
        let mut by_callee: Vec<(Text, Vec<usize>)> = vec![];
        for (_, _, key) in &uses {
            if let Some((callee, index)) = key {
                match by_callee.iter_mut().find(|b| &b.0 == callee) {
                    Some(b) => {
                        if !b.1.contains(index) {
                            b.1.push(*index)
                        }
                    }
                    None => by_callee.push((callee.clone(), vec![*index])),
                }
            }
        }
        if !by_callee.iter().any(|b| b.1.len() >= 2) {
            continue;
        }
        result.push(Candidate {
            name,
            kind: group(clean, &decl, 2).to_vec(),
            value: group(clean, &decl, 4).to_vec(),
            span: (decl[0].unwrap(), decl[1].unwrap()),
            uses,
            indent: group(clean, &decl, 1).to_vec(),
        });
    }
    result
}

fn split(source: &[char], chosen: &[&Candidate], rest_low: bool) -> Text {
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut declarations: Vec<(usize, Text, Text)> = vec![];
    for c in chosen {
        let mut by_callee: Vec<(Text, Vec<usize>)> = vec![];
        for (_, _, key) in &c.uses {
            if let Some((callee, index)) = key {
                match by_callee.iter_mut().find(|b| &b.0 == callee) {
                    Some(b) => {
                        if !b.1.contains(index) {
                            b.1.push(*index)
                        }
                    }
                    None => by_callee.push((callee.clone(), vec![*index])),
                }
            }
        }
        // max by (distinct positions, earlier first)
        let mut best = 0;
        for (i, b) in by_callee.iter().enumerate() {
            if b.1.len() > by_callee[best].1.len() {
                best = i;
            }
        }
        let callee = by_callee[best].0.clone();
        let mut indexes = by_callee[best].1.clone();
        indexes.sort();
        let name_of = |index: usize| cs(&format!("{}_r{}", st(&c.name), index));
        let anchor = if rest_low { *indexes.first().unwrap() } else { *indexes.last().unwrap() };
        for (start, end, key) in &c.uses {
            match key {
                Some((k, i)) if *k == callee => edits.push((*start, *end, name_of(*i))),
                _ => edits.push((*start, *end, name_of(anchor))),
            }
        }
        for &index in &indexes {
            let mut line = c.indent.clone();
            line.extend_from_slice(&c.kind);
            line.push(' ');
            line.extend_from_slice(&name_of(index));
            line.extend_from_slice(&cs(" = "));
            line.extend_from_slice(&c.value);
            line.extend_from_slice(&cs(";\n"));
            declarations.push((index, c.name.clone(), line));
        }
        edits.push((c.span.0, c.span.1, vec![]));
    }
    let first = chosen.iter().map(|c| c.span.0).min().unwrap();
    declarations.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let text: Text = declarations.into_iter().flat_map(|d| d.2).collect();
    edits.push((first, first, text));
    edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    let mut out = source.to_vec();
    for (start, end, replacement) in edits {
        let mut n = slice(&out, 0, start).to_vec();
        n.extend_from_slice(&replacement);
        n.extend_from_slice(super::pattern_repairs::slice_from(&out, end));
        out = n;
    }
    out
}

fn twin_groups(part: &View) -> Vec<Vec<(Text, usize, usize)>> {
    let clean = &part.clean;
    let (low, high) = (part.opening + 1, part.end - 1);
    let mut groups: Vec<(Text, Vec<(Text, usize, usize)>)> = vec![];
    for decl in finditer(&decl_re(), clean, low, high) {
        let name = group(clean, &decl, 3).to_vec();
        if !plain_local(clean, &decl, &name, low, high) {
            continue;
        }
        let value = group(clean, &decl, 4).to_vec();
        let item = (name, decl[0].unwrap(), decl[1].unwrap());
        match groups.iter_mut().find(|g| g.0 == value) {
            Some(g) => g.1.push(item),
            None => groups.push((value, vec![item])),
        }
    }
    groups.into_iter().filter(|g| g.1.len() >= 2).map(|g| g.1).collect()
}

fn toggles(source: &[char], part: &View) -> Vec<(String, Text)> {
    let mut found: Vec<(usize, usize, Text)> = vec![];
    for names in twin_groups(part) {
        for (name, start, end) in &names {
            for (us, ue) in reads(&part.clean, name, *end, part.end - 1, (*start, *end)) {
                for (other, _, _) in &names {
                    if other != name {
                        found.push((us, ue, other.clone()));
                    }
                }
            }
        }
    }
    found.sort();
    if found.len() > TOGGLE_LIMIT {
        let step = found.len() as f64 / TOGGLE_LIMIT as f64;
        found = (0..TOGGLE_LIMIT).map(|i| found[(i as f64 * step) as usize].clone()).collect();
    }
    found
        .into_iter()
        .map(|(start, end, other)| {
            let mut t = slice(source, 0, start).to_vec();
            t.extend_from_slice(&other);
            t.extend_from_slice(super::pattern_repairs::slice_from(source, end));
            (TOGGLE.to_string(), t)
        })
        .collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let found = candidates(&part);
    let tog = toggles(source, &part);
    if found.is_empty() {
        return tog;
    }
    let all: Vec<&Candidate> = found.iter().collect();
    let mut result: Vec<(String, Text)> = vec![];
    for rest_low in [true, false] {
        result.push((FAMILY.to_string(), split(source, &all, rest_low)));
    }
    if found.len() > 1 {
        for one in &found {
            result.push((FAMILY.to_string(), split(source, &[one], true)));
        }
    }
    let mut unique: Vec<(String, Text)> = vec![];
    for (family, text) in result {
        if text != source && unique.iter().all(|(_, o)| *o != text) {
            unique.push((family, text));
        }
    }
    unique.truncate(LIMIT);
    unique.extend(tog);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_role_twins.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
