//! store_copy_arm_split.py: an indexed byte store written as a pointer copy plus an index add in the two identical arms of a
//! guard. Complete.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, re, slice};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Kinds = Vec<(Text, (Text, &'static str))>;

const FAMILY: &str = "store_copy_arm_split";
const PLAIN: &str = "store_copy_arm_split_plain";
const POINTER: &str = "q_as";
const GUARDS: usize = 4;
const LIMIT: usize = 40;
const CAST: &str = r"(?:\(\s*(?:unsigned\s+char|u8)\s*\)\s*)?";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn put(found: &mut Kinds, name: Text, value: (Text, &'static str)) {
    match found.iter_mut().find(|(k, _)| *k == name) {
        Some(e) => e.1 = value,
        None => found.push((name, value)),
    }
}

fn get<'a>(found: &'a Kinds, name: &[char]) -> Option<&'a (Text, &'static str)> {
    found.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn is_scalar_kind(t: &[char]) -> bool {
    re(r"\b(?:float|double|f32|f64|volatile)\b").search(t, 0).is_some()
}

fn wrap(text: &[char], depth: usize) -> Text {
    let mut out: Text = cs(&"do { ".repeat(depth));
    out.extend_from_slice(strip(text));
    out.extend(cs(&" } while (0);".repeat(depth)));
    out
}

fn declarations(part: &View) -> (Kinds, Option<usize>) {
    let decl = re(&format!(
        r"^[ \t]*((?:(?:unsigned|signed|const|struct|union)\s+)*{IDENT})([ \t]*\*+[ \t]*|[ \t]+)({IDENT})(\s*\[\s*\w+\s*\])?\s*;[ \t]*$"
    ));
    let (mut found, mut at, mut last) = (vec![], part.opening + 1, None);
    for line in slice(&part.clean, part.opening + 1, part.end).split(|&c| c == '\n') {
        let stop = at + line.len();
        match decl.match_at(line, 0) {
            None => {
                if !strip(line).is_empty() {
                    break;
                }
            }
            Some(m) => {
                let kind = if m[8].is_some() {
                    "array"
                } else if line[m[4].unwrap()..m[5].unwrap()].contains(&'*') {
                    "ptr"
                } else {
                    "scalar"
                };
                put(&mut found, line[m[6].unwrap()..m[7].unwrap()].to_vec(), (line[m[2].unwrap()..m[3].unwrap()].to_vec(), kind));
                last = Some(stop + 1);
            }
        }
        at = stop + 1;
    }
    (found, last)
}

fn parameters(part: &View) -> Kinds {
    let head = &part.clean[..part.opening];
    let (open, shut) = (head.iter().rposition(|&c| c == '('), head.iter().rposition(|&c| c == ')'));
    let signature: &[char] = match (open, shut) {
        (Some(o), Some(s)) if o + 1 <= s => &head[o + 1..s],
        _ => &[],
    };
    let piece_re = re(&format!(r"\s*((?:(?:unsigned|signed|const|struct|union)\s+)*{IDENT})([\s*]+)({IDENT})\s*$"));
    let mut found: Kinds = vec![];
    for piece in signature.split(|&c| c == ',') {
        if let Some(m) = piece_re.match_at(piece, 0) {
            let kind = if piece[m[4].unwrap()..m[5].unwrap()].contains(&'*') { "ptr" } else { "scalar" };
            put(&mut found, piece[m[6].unwrap()..m[7].unwrap()].to_vec(), (piece[m[2].unwrap()..m[3].unwrap()].to_vec(), kind));
        }
    }
    found
}

fn loops(clean: &[char], part: &View) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    let brace = re(r"\s*\{");
    for hit in re(r"\bdo\s*\{|\b(?:for|while)\s*\(").find_all(slice(clean, part.opening, part.end)) {
        let mut at = part.opening + hit[1].unwrap() - 1;
        if clean[at] == '(' {
            let Some(stop) = close(clean, at, '(', ')').filter(|&s| s != 0) else { continue };
            let Some(tail) = brace.match_at(&clean[stop..], 0) else { continue };
            at = stop + tail[1].unwrap() - 1;
        }
        if let Some(end) = close(clean, at, '{', '}').filter(|&e| e != 0) {
            spans.push((at, end));
        }
    }
    spans
}

fn guards(clean: &[char], part: &View, span: (usize, usize), names: &[Text], avoid: &[&[char]]) -> Vec<Text> {
    let text = slice(clean, span.0, span.1);
    let region = slice(clean, part.opening, part.end);
    let mut found: Vec<(isize, Text)> = vec![];
    for n in names {
        if avoid.contains(&n.as_slice()) {
            continue;
        }
        let e = esc(n);
        if re(&format!(r"(?<![\w.>]){e}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{e}\b|\b{e}\s*(?:\+\+|--)")).search(text, 0).is_some() {
            continue;
        }
        let mentions: Vec<usize> = re(&format!(r"(?<![\w.>]){e}\b")).find_all(region).iter().map(|m| m[0].unwrap()).collect();
        if mentions.len() >= 2 {
            found.push((mentions[0] as isize - *mentions.last().unwrap() as isize, n.clone()));
        }
    }
    found.sort();
    found.into_iter().map(|(_, n)| n).take(GUARDS).collect()
}

fn address(clean: &[char], span: (usize, usize), store: usize, pointer: &[char], index: &[char], names: &Kinds) -> Option<(usize, usize)> {
    let text = slice(clean, span.0, store);
    let hits = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*{}\s*\+\s*{}\s*;", esc(pointer), esc(index))).find_all(text);
    let last = hits.last()?;
    if get(names, &text[last[2].unwrap()..last[3].unwrap()]).is_none() {
        return None;
    }
    Some((span.0 + last[0].unwrap(), span.0 + last[1].unwrap()))
}

fn split_fence(clean: &[char], span: (usize, usize), before: usize) -> Option<(usize, usize, Text)> {
    let fence = re(r"do\s*\{([^{}]*)\}\s*while\s*\(\s*0\s*\)\s*;");
    let mut found: Option<((usize, usize), Vec<Text>)> = None;
    for hit in finditer(&fence, clean, span.0, before) {
        let body = &clean[hit[2].unwrap()..hit[3].unwrap()];
        let statements: Vec<Text> = body.split(|&c| c == ';').map(|s| strip(s).to_vec()).filter(|s| !s.is_empty()).collect();
        if statements.len() >= 2 {
            found = Some(((hit[0].unwrap(), hit[1].unwrap()), statements));
        }
    }
    let (span, statements) = found?;
    let mut first = statements[0].clone();
    first.push(';');
    let mut parts: Vec<Text> = vec![wrap(&first, 1)];
    for s in &statements[1..] {
        let mut t = s.clone();
        t.push(';');
        parts.push(t);
    }
    Some((span.0, span.1, parts.join(&' ')))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if re(&format!(r"\b{POINTER}\b")).search(clean, 0).is_some() {
        return vec![];
    }
    let (locals, where_) = declarations(&part);
    let Some(where_) = where_ else { return vec![] };
    let mut known = parameters(&part);
    for (k, v) in &locals {
        put(&mut known, k.clone(), v.clone());
    }
    let scalars: Vec<Text> = known.iter().filter(|(_, (kind, shape))| *shape != "array" && !is_scalar_kind(kind)).map(|(n, _)| n.clone()).collect();
    let store_re = re(&format!(r"(?<![\w\]\)])({IDENT})\s*\[\s*{CAST}({IDENT})\s*\]\s*=\s*({IDENT})\s*;"));
    let mut result: Vec<(&'static str, Text)> = vec![];
    for span in loops(clean, &part) {
        for hit in finditer(&store_re, clean, span.0, span.1) {
            let (pointer, index, value) = (
                &clean[hit[2].unwrap()..hit[3].unwrap()],
                &clean[hit[4].unwrap()..hit[5].unwrap()],
                &clean[hit[6].unwrap()..hit[7].unwrap()],
            );
            let hs = hit[0].unwrap();
            match get(&locals, pointer) {
                Some((ty, shape)) if (*shape == "ptr" || *shape == "array") && !is_scalar_kind(ty) => {}
                _ => continue,
            }
            let plain_scalar = |n: &[char]| matches!(get(&known, n), Some((ty, "scalar")) if !is_scalar_kind(ty));
            if !plain_scalar(index) || !plain_scalar(value) {
                continue;
            }
            let prefix = &clean[..hs];
            let mut e = prefix.len();
            while e > 0 && py_isspace(prefix[e - 1]) {
                e -= 1;
            }
            if e > 0 && ![';', '{', '}'].contains(&prefix[e - 1]) {
                continue;
            }
            let line = source[..hs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let indent: Text = if strip(&source[line..hs]).is_empty() { source[line..hs].to_vec() } else { vec![] };
            let element = get(&locals, pointer).unwrap().0.clone();
            let addr = address(clean, span, hs, pointer, index, &locals);
            let split = split_fence(clean, span, hs);
            for guard in guards(clean, &part, span, &scalars, &[pointer, index, value]) {
                let arms = format!("if ({}) {{ {POINTER} += {}; }} else {{ {POINTER} += {}; }}", st(&guard), st(index), st(index));
                for copy_depth in 0..3usize {
                    let mut store = wrap(&cs(&format!("{POINTER} = {};", st(pointer))), copy_depth);
                    store.push('\n');
                    store.extend_from_slice(&indent);
                    store.extend(cs(&arms));
                    store.push('\n');
                    store.extend_from_slice(&indent);
                    store.extend(cs(&format!("*{POINTER} = {};", st(value))));
                    let mut decl = cs("  ");
                    decl.extend_from_slice(&element);
                    decl.extend(cs(&format!(" *{POINTER};\n")));
                    let base = vec![(hs, hit[1].unwrap(), store), (where_, where_, decl)];
                    if copy_depth == 0 {
                        result.push((PLAIN, edit(source, &base)));
                        continue;
                    }
                    for first_depth in 1..=2usize {
                        for splitting in if split.is_some() { vec![false, true] } else { vec![false] } {
                            let mut edits = base.clone();
                            if let Some((a0, a1)) = addr {
                                edits.push((a0, a1, wrap(&source[a0..a1], first_depth)));
                            } else if first_depth > 1 {
                                continue;
                            }
                            if splitting {
                                edits.push(split.clone().unwrap());
                            }
                            if addr.is_some() || splitting {
                                result.push((FAMILY, edit(source, &edits)));
                            }
                        }
                    }
                }
            }
        }
    }
    result.sort_by_key(|(f, t)| (*f != PLAIN, t.len()));
    let mut ordered: Vec<(&'static str, Text)> = vec![];
    for (f, t) in result {
        if !ordered.iter().any(|(_, o)| *o == t) {
            ordered.push((f, t));
        }
    }
    let mut out: Vec<(String, Text)> = ordered.iter().filter(|(f, _)| *f == PLAIN).take(GUARDS).map(|(f, t)| (f.to_string(), t.clone())).collect();
    out.extend(ordered.iter().filter(|(f, _)| *f == FAMILY).map(|(f, t)| (f.to_string(), t.clone())));
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_copy_arm_split.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
