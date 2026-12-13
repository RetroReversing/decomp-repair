//! argument_above_store.py: a call argument worked out of a global before the stores in front of the call, not after them.
//! Complete.
use super::cs;
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::wave24a_util::fullmatch;
use super::escape;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Span = (usize, usize);

const HOIST: &str = "call_argument_above_store";
const DERIVE: &str = "derived_local_reread";
const LIMIT: usize = 6;
const TYPE: &str = r"(?:(?:unsigned|signed)\s+(?:char|short|int|long)|[su](?:8|16|32)|char|short|int|long)";
const WORDS: [&str; 12] = ["char", "short", "int", "long", "unsigned", "signed", "s8", "u8", "s16", "u16", "s32", "u32"];
const KEYWORDS: [&str; 6] = ["if", "for", "while", "switch", "return", "sizeof"];

fn ch(s: &str) -> Text {
    s.chars().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn is_word(t: &[char]) -> bool {
    WORDS.contains(&st(t).as_str())
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn calls_something(text: &[char]) -> bool {
    re(&format!(r"({IDENT})\s*\(")).find_all(text).iter().any(|m| !is_word(group(text, m, 1)))
}

fn pure(text: &[char]) -> bool {
    !(calls_something(text) || re(r"\+\+|--|(?<![=!<>])=(?!=)").search(text, 0).is_some())
}

fn globals(context: &[char]) -> (BTreeSet<Text>, BTreeSet<Text>) {
    let scalars = re(&format!(r"\bextern\s+{TYPE}\s+({IDENT})\s*;")).find_all(context).iter().map(|m| group(context, m, 1).to_vec()).collect();
    let arrays = re(&format!(r"\bextern\s+[A-Za-z_][\w \t*]*?\b({IDENT})\s*\[[^;]*;")).find_all(context).iter().map(|m| group(context, m, 1).to_vec()).collect();
    (scalars, arrays)
}

fn store_target(text: &[char], scalars: &BTreeSet<Text>, arrays: &BTreeSet<Text>) -> Option<Text> {
    let t = strip(text);
    let hit = fullmatch(&format!(r"({IDENT})((?:\s*\[[^\[\]]*(?:\[[^\[\]]*\])?[^\[\]]*\]|\s*\.\s*{IDENT})*)\s*=(?!=)(.*)"), t)?;
    let (base, path, value) = (group(t, &hit, 1), group(t, &hit, 2), group(t, &hit, 3));
    if !pure(value) || !pure(path) {
        return None;
    }
    let path = strip(path);
    if (arrays.contains(base) && path.first() == Some(&'[')) || (scalars.contains(base) && path.is_empty()) {
        Some(base.to_vec())
    } else {
        None
    }
}

fn arguments(clean: &[char], opening: usize) -> (Vec<Span>, usize) {
    let (mut spans, mut depth, mut start) = (vec![], 0i64, opening + 1);
    for index in opening..clean.len() {
        let c = clean[index];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
            if depth == 0 {
                if !strip(slice(clean, start, index)).is_empty() {
                    spans.push((start, index));
                }
                return (spans, index + 1);
            }
        } else if c == ',' && depth == 1 {
            spans.push((start, index));
            start = index + 1;
        }
    }
    (vec![], 0)
}

fn trim(clean: &[char], span: Span) -> Span {
    let text = slice(clean, span.0, span.1);
    let lead = text.iter().take_while(|&&c| py_isspace(c)).count();
    let trail = text.iter().rev().take_while(|&&c| py_isspace(c)).count();
    (span.0 + lead, span.0 + text.len() - trail)
}

struct Line {
    start: usize,
    end: usize,
    indent: Text,
    text: Text,
    text_start: usize,
    text_end: usize,
}

fn lines_of(clean: &[char], pos: usize, endpos: usize) -> Vec<Line> {
    let r = re_m(r"^([ \t]*)([^;{}\n]+);[ \t]*$");
    finditer(&r, clean, pos, endpos)
        .iter()
        .map(|m| Line {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            indent: group(clean, m, 1).to_vec(),
            text: group(clean, m, 2).to_vec(),
            text_start: m[4].unwrap(),
            text_end: m[5].unwrap(),
        })
        .collect()
}

fn call(clean: &[char], line: &Line) -> Vec<Span> {
    let Some(hit) = re(&format!(r"(?:{IDENT}\s*=\s*)?({IDENT})\s*\(")).match_at(clean, line.text_start) else { return vec![] };
    let callee = group(clean, &hit, 1);
    if KEYWORDS.contains(&st(callee).as_str()) || st(callee) == "do" || is_word(callee) {
        return vec![];
    }
    let (spans, stop) = arguments(clean, hit[1].unwrap() - 1);
    if stop == 0 || !strip(slice(clean, stop, line.text_end)).is_empty() {
        return vec![];
    }
    spans.into_iter().map(|s| trim(clean, s)).collect()
}

fn arithmetic(text: &[char]) -> bool {
    pure(text)
        && re(r"[\w\])]\s*(?:[*+|^&-]|<<|>>)\s*[\w(]").search(text, 0).is_some()
        && re(r"&\s*&|(?<![\w\])\s])\s*&|->|\[|\.[A-Za-z_]").search(text, 0).is_none()
}

const DECLARATION: &str = r"(?!(?:return|goto|else)\b)[A-Za-z_]\w*(?:\s+|\s*\*+\s*)+(?:[A-Za-z_]\w*(?:\s+|\s*\*+\s*))*[A-Za-z_]\w*\s*(?:\[[^\]]*\])?\s*(?:=(?!=).*)?";

fn declarations_end(clean: &[char], opening: usize, end: usize) -> usize {
    let mut at = opening + 1;
    for line in lines_of(clean, opening + 1, end) {
        if !strip(slice(clean, at, line.start)).is_empty() || fullmatch(DECLARATION, strip(&line.text)).is_none() {
            break;
        }
        at = line.end + 1;
    }
    at
}

fn names_of(text: &[char]) -> BTreeSet<Text> {
    let stripped = super::csource::sub(&re(&format!(r"\b{NUMBER}\b")), text, &[]);
    re(&format!(r"(?<![\w.]){IDENT}")).find_all(&stripped).iter().map(|m| stripped[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn hoists(source: &[char], part: &View, scalars: &BTreeSet<Text>, arrays: &BTreeSet<Text>) -> Vec<(String, Text)> {
    let clean = &part.clean;
    let mut out = vec![];
    let lines = lines_of(clean, part.opening + 1, part.end);
    let window = slice(clean, part.opening, part.end);
    let declared: BTreeSet<Text> = re_m(&format!(r"^[ \t]*{TYPE}\s+({IDENT})\b")).find_all(window).iter().map(|m| group(window, m, 1).to_vec()).collect();
    let mut held = ch("held");
    while re(&format!(r"\b{}\b", st(&held))).search(clean, 0).is_some() {
        held.push('_');
    }
    for (number, line) in lines.iter().enumerate() {
        let args = call(clean, line);
        if args.is_empty() {
            continue;
        }
        let mut stores: Vec<(usize, Text)> = vec![];
        let mut first = number;
        while first > 0 && strip(slice(clean, lines[first - 1].end, lines[first].start)).is_empty() {
            let before = &lines[first - 1];
            let target = store_target(&before.text, scalars, arrays);
            let Some(target) = target else { break };
            if before.indent != line.indent {
                break;
            }
            stores.push((first - 1, target));
            first -= 1;
        }
        if stores.is_empty() {
            continue;
        }
        for &(begin, stop) in &args {
            let text = slice(clean, begin, stop);
            let names = names_of(text);
            let read = names.iter().any(|n| scalars.contains(n));
            if !read || !arithmetic(text) || names.iter().any(|n| !scalars.contains(n) && !declared.contains(n) && !is_word(n)) {
                continue;
            }
            let mut counts = vec![stores.len()];
            if stores.len() != 1 {
                counts.push(1);
            }
            for count in counts {
                if stores[..count].iter().any(|(_, t)| names.contains(t)) {
                    continue;
                }
                let at = lines[stores[count - 1].0].start;
                let top = declarations_end(clean, part.opening, part.end);
                if top > at {
                    continue;
                }
                let declare = cat(&[&line.indent, &ch("s32 "), &held, &ch(";\n")]);
                let assign = cat(&[&line.indent, &held, &ch(" = "), slice(source, begin, stop), &ch(";\n")]);
                let mut edits: Vec<Edit> = if top == at { vec![(top, top, cat(&[&declare, &assign]))] } else { vec![(top, top, declare), (at, at, assign)] };
                edits.push((begin, stop, held.clone()));
                out.push((HOIST.to_string(), edit(source, &edits)));
            }
        }
    }
    out
}

fn derived(source: &[char], part: &View, scalars: &BTreeSet<Text>, arrays: &BTreeSet<Text>) -> Vec<(String, Text)> {
    let clean = &part.clean;
    let mut out = vec![];
    let lines = lines_of(clean, part.opening + 1, part.end);
    let copies = format!(r"(?:({TYPE})\s+)?({IDENT})\s*=\s*({IDENT})");
    for (number, line) in lines.iter().enumerate() {
        let t = strip(&line.text);
        let Some(hit) = fullmatch(&copies, t) else { continue };
        let (local, symbol) = (group(t, &hit, 2).to_vec(), group(t, &hit, 3).to_vec());
        if !scalars.contains(&symbol) || scalars.contains(&local) {
            continue;
        }
        let l = esc(&local);
        let word = re(&format!(r"(?<![\w.]){l}\b(?!\s*\()"));
        let body = slice(clean, part.opening + 1, part.end);
        if re(&format!(r"\b{TYPE}\s+{l}\b")).search(body, 0).is_none() || re(&format!(r"(?&)\s*{l}\b")).search(body, 0).is_some() {
            continue;
        }
        let mut uses: Vec<usize> = word.find_all(body).iter().map(|m| part.opening + 1 + m[0].unwrap()).collect();
        let first_eq = line.text.windows(local.len()).position(|w| w == &local[..]).unwrap();
        let initial = line.text_start + first_eq;
        let before_type = re(&format!(r"{TYPE}\s+$"));
        if uses.is_empty() || uses.iter().any(|&at| at < initial && before_type.search(&clean[..at], 0).is_none()) {
            continue;
        }
        uses.retain(|&at| at > initial);
        let mut arguments: Vec<Span> = vec![];
        let mut later = None;
        let mut broke = false;
        for l2 in &lines[number + 1..] {
            later = Some(l2);
            arguments = call(clean, l2);
            if !arguments.is_empty() {
                broke = true;
                break;
            }
            let text = strip(&l2.text);
            let target = store_target(text, scalars, arrays);
            let decl = fullmatch(DECLARATION, text).is_some() && pure(match text.iter().position(|&c| c == '=') {
                Some(p) => &text[p + 1..],
                None => &text[0..0],
            });
            let local_start = re(&format!(r"{l}\b")).match_at(text, 0).is_some();
            if !decl && (target.is_none() || target.as_ref() == Some(&symbol) || local_start) {
                arguments = vec![];
                broke = true;
                break;
            }
        }
        if !broke {
            continue;
        }
        let later = later.unwrap();
        let between = slice(clean, line.end, later.end);
        if arguments.is_empty() || between.iter().any(|&c| c == '{' || c == '}') || (!uses.is_empty() && *uses.last().unwrap() >= later.end) {
            continue;
        }
        for &(begin, stop) in &arguments {
            let inside: Vec<usize> = uses.iter().copied().filter(|&at| begin <= at && at < stop).collect();
            let text = slice(clean, begin, stop);
            if inside.len() != 1 || !arithmetic(text) {
                continue;
            }
            if uses.iter().any(|&at| at >= later.start && at != inside[0] && !arguments.iter().any(|&(a, b)| a <= at && at < b)) {
                continue;
            }
            let offset = inside[0] - begin;
            let src = slice(source, begin, stop);
            let value = cat(&[slice(src, 0, offset), &symbol, slice(src, offset + local.len(), src.len())]);
            let eq = line.text.iter().position(|&c| c == '=').unwrap();
            let start = line.text_start + eq + 1;
            let mut edits: Vec<Edit> = vec![(start, line.text_end, cat(&[&ch(" "), &value])), (begin, stop, local.clone())];
            for &at in &uses {
                if at != inside[0] {
                    edits.push((at, at + local.len(), symbol.clone()));
                }
            }
            out.push((DERIVE.to_string(), edit(source, &edits)));
        }
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let (scalars, arrays) = globals(&context);
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut all = derived(source, &part, &scalars, &arrays);
    all.extend(hoists(source, &part, &scalars, &arrays));
    for (family, child) in all {
        if !seen.contains(&child) {
            seen.push(child.clone());
            result.push((family, child));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "argument_above_store.variants" => {
            let header = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
