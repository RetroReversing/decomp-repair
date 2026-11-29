//! switch_arm_return_helpers.py: switch arms that each do their work and return, written as a `static inline` helper per arm.
//! `variants(source, name)` answers `Err(())` (`ni`) where the Python raises (an `.end()` of a missing match on a
//! `>`-preceded local, a `KeyError` on a moved declaration) or `switch_arm_helper::arms_of` hands back (a `case` with no colon).
use super::csource::{find, rfind_char, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, group, lstrip, re, rstrip, slice, slice_from, Edit};
use super::switch_arm_helper::arms_of;
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "switch_arm_return_helpers";
const SINGLES: usize = 8;
const NOT_CALLS: [&str; 6] = ["if", "while", "for", "switch", "return", "sizeof"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}

/// `(type text, start, stop, is a lone `type name;`)`.
pub type Entry = (Text, usize, usize, bool);

/// `_declared(text)`: `name -> entries`.
pub fn declared(text: &[char]) -> BTreeMap<Text, Vec<Entry>> {
    let pattern = re(&format!(
        r"(?:^|(?<=[;{{}}]))\s*(?P<type>(?:(?:register|unsigned|signed|struct|union|enum|const|volatile)\s+)*(?!(?:return|goto|else|case|do)\b){IDENT}(?:\s+|\s*\*[\s*]*))(?P<name>{IDENT})\s*(?=[;=\[,])"
    ));
    let (gt, gn) = (pattern.names["type"], pattern.names["name"]);
    let semicolon = re(r"\s*;");
    let mut found: BTreeMap<Text, Vec<Entry>> = BTreeMap::new();
    for hit in pattern.find_all(text) {
        let end = hit[1].unwrap();
        let semi = semicolon.match_at(slice_from(text, end), 0);
        let stop = end + semi.as_ref().map_or(0, |m| m[1].unwrap());
        let (ts, te) = (hit[2 * gt].unwrap(), hit[2 * gt + 1].unwrap());
        let name = text[hit[2 * gn].unwrap()..hit[2 * gn + 1].unwrap()].to_vec();
        found.entry(name).or_default().push((strip(&text[ts..te]).to_vec(), ts, stop, semi.is_some()));
    }
    found
}

/// `_returns`: the arm's statements as (start, stop) without a block around all of them, or `None`.
fn returns(clean: &[char], mut start: usize, mut stop: usize) -> Option<(usize, usize)> {
    while start < stop && py_isspace(clean[start]) {
        start += 1;
    }
    while stop > start && py_isspace(clean[stop - 1]) {
        stop -= 1;
    }
    if start < stop && clean[start] == '{' && close(clean, start, '{', '}') == Some(stop) {
        start += 1;
        stop -= 1;
    }
    let text = slice(clean, start, stop);
    if re(r"(?:^|[;{}])\s*return\b[^;{}]*;\s*$").search(text, 0).is_none()
        || re(r"\b(?:break|continue|goto|case|default|switch|static)\b").search(text, 0).is_some()
        || re(&format!(r"(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)")).search(text, 0).is_some()
        || count(text, '{') != count(text, '}')
    {
        return None;
    }
    let calls = re(&format!(r"({IDENT})\s*\("));
    if !calls.find_all(text).iter().any(|m| !NOT_CALLS.contains(&st(group(text, m, 1)).as_str())) {
        return None;
    }
    Some((start, stop))
}

fn declaration(kind: &[char], word: &[char]) -> Text {
    let mut out = kind.to_vec();
    if kind.last() != Some(&'*') {
        out.push(' ');
    }
    out.extend_from_slice(word);
    out
}

struct Function {
    clean: Text,
    at: usize,
}

struct Made {
    definition: Text,
    call: Text,
    moved: Vec<Text>,
}

/// `_parameters`, in the dict's insertion order (a repeated name keeps its first place and takes the last type).
pub fn parameters(clean: &[char], start: usize, opening: usize, name: &[char]) -> Vec<(Text, Text)> {
    let head = slice(clean, start, opening);
    let Some(found) = re(&format!(r"\b{}\s*\((?P<list>[^)]*)\)\s*$", esc(name))).search(head, 0) else { return vec![] };
    let list = group(head, &found, 1);
    let tail = re(&format!(r"({IDENT})\s*$"));
    let mut params: Vec<(Text, Text)> = vec![];
    for piece in list.split(|&c| c == ',') {
        let piece = strip(piece);
        let Some(hit) = tail.search(piece, 0) else { continue };
        let word = group(piece, &hit, 1);
        if piece == cs("void").as_slice() || word == piece {
            continue;
        }
        let kind = strip(&piece[..hit[0].unwrap()]).to_vec();
        match params.iter_mut().find(|(k, _)| k.as_slice() == word) {
            Some(slot) => slot.1 = kind,
            None => params.push((word.to_vec(), kind)),
        }
    }
    params
}

#[allow(clippy::too_many_arguments)]
fn helper(
    source: &[char],
    clean: &[char],
    name: &[char],
    kind: &[char],
    label: &[char],
    arm: (usize, usize),
    params: &[(Text, Text)],
    function: &Function,
    taken: &mut BTreeSet<Text>,
) -> R<Option<Made>> {
    let (start, stop) = arm;
    let text = slice(clean, start, stop);
    let mut used: Vec<Text> = vec![];
    for hit in re(IDENT).find_all(text) {
        let before = rstrip(&text[..hit[0].unwrap()]);
        let word = text[hit[0].unwrap()..hit[1].unwrap()].to_vec();
        if !(before.ends_with(&['.']) || before.ends_with(&['-', '>'])) && !used.contains(&word) {
            used.push(word);
        }
    }
    let own = declared(text);
    let locals = declared(&function.clean);
    let mut rest = slice(&function.clean, 0, start.saturating_sub(function.at)).to_vec();
    rest.extend_from_slice(slice_from(&function.clean, stop.saturating_sub(function.at)));
    let mut moved: Vec<Text> = vec![];
    for word in &used {
        if own.contains_key(word) || params.iter().any(|(k, _)| k == word) || !locals.contains_key(word) {
            continue;
        }
        let entries = &locals[word];
        let w = st(word);
        let Some(first) = re(&format!(r"(?<![\w.>]){w}\b")).search(text, 0) else { return Err(()) };
        let (fs, fe) = (first[0].unwrap(), first[1].unwrap());
        let assigned = re(r"\s*=(?!=)").match_at(slice_from(text, fe), 0).is_some()
            && re(r"(?:^|[;{}])\s*$").search(&text[..fs], 0).is_some();
        let semicolon = (fe..text.len()).find(|&i| text[i] == ';');
        let upto = match semicolon {
            Some(p) => p,
            None => text.len().saturating_sub(1),
        };
        if entries.len() != 1
            || !entries[0].3
            || !assigned
            || re(&format!(r"(?<!&)&\s*{w}\b")).search(&rest, 0).is_some()
            || re(&format!(r"\b{w}\b")).find_all(&text[..upto]).len() != 1
        {
            return Ok(None);
        }
        moved.push(word.clone());
    }
    let passed: Vec<&(Text, Text)> = params.iter().filter(|(p, _)| used.contains(p) && !own.contains_key(p)).collect();
    let spaced: Text = {
        let mut out = vec![];
        let mut i = 0;
        let c = &function.clean;
        while i < c.len() {
            if i + 1 < c.len() && c[i] == '&' && c[i + 1] == '&' {
                out.extend([' ', ' ']);
                i += 2;
            } else {
                out.push(c[i]);
                i += 1;
            }
        }
        out
    };
    for (p, _) in &passed {
        if re(&format!(r"&\s*{}\b(?!\s*[\[.])", st(p))).search(&spaced, 0).is_some() {
            return Ok(None);
        }
    }
    let base = format!("{}_case_{}", st(name), st(label));
    let (mut helper_name, mut n) = (base.clone(), 2);
    while taken.contains(&cs(&helper_name)) || re(&format!(r"\b{helper_name}\b")).search(source, 0).is_some() {
        helper_name = format!("{base}_{n}");
        n += 1;
    }
    taken.insert(cs(&helper_name));
    let mut signature: Text = vec![];
    for (i, (p, k)) in passed.iter().enumerate() {
        if i > 0 {
            signature.extend(cs(", "));
        }
        signature.extend(declaration(k, p));
    }
    if signature.is_empty() {
        signature = cs("void");
    }
    let mut body: Vec<Text> = vec![];
    for word in &moved {
        let mut line = cs("  ");
        line.extend(declaration(&locals[word][0].0, word));
        line.push(';');
        body.push(line);
    }
    let raw = slice(source, start, stop);
    let trimmed: &[char] = {
        let mut a = 0;
        let mut b = raw.len();
        while a < b && raw[a] == '\n' {
            a += 1;
        }
        while b > a && raw[b - 1] == '\n' {
            b -= 1;
        }
        rstrip(&raw[a..b])
    };
    let lines: Vec<&[char]> = trimmed.split(|&c| c == '\n').collect();
    let indent = lines[1..].iter().filter(|l| !strip(l).is_empty()).map(|l| l.len() - lstrip(l).len()).min().unwrap_or(0);
    let mut first_line = cs("  ");
    first_line.extend_from_slice(strip(lines[0]));
    body.push(first_line);
    for line in &lines[1..] {
        if strip(line).is_empty() {
            body.push(vec![]);
        } else {
            let mut l = cs("  ");
            l.extend_from_slice(slice_from(line, indent));
            body.push(l);
        }
    }
    let mut definition = cs("static inline ");
    definition.extend_from_slice(kind);
    definition.push(' ');
    definition.extend(cs(&helper_name));
    definition.push('(');
    definition.extend(signature);
    definition.extend(cs(")\n{\n"));
    for (i, l) in body.iter().enumerate() {
        if i > 0 {
            definition.push('\n');
        }
        definition.extend_from_slice(l);
    }
    definition.extend(cs("\n}\n\n"));
    let mut call = cs(&helper_name);
    call.push('(');
    for (i, (p, _)) in passed.iter().enumerate() {
        if i > 0 {
            call.extend(cs(", "));
        }
        call.extend_from_slice(p);
    }
    call.push(')');
    Ok(Some(Made { definition, call, moved }))
}

struct Item {
    body: usize,
    stop: usize,
    made: Made,
}

fn apply(source: &[char], clean: &[char], span: (usize, usize), opening: usize, kind: &[char], chosen: &[&Item]) -> R<Text> {
    let mut definitions: Text = vec![];
    for item in chosen {
        definitions.extend_from_slice(&item.made.definition);
    }
    let mut edits: Vec<Edit> = vec![(span.0, span.0, definitions)];
    let is_void = kind == cs("void").as_slice();
    for item in chosen {
        let mut call: Text = if is_void { cs(" ") } else { cs(" return ") };
        call.extend_from_slice(&item.made.call);
        call.extend(cs(if is_void { ";\n      return;" } else { ";" }));
        let tail = slice(source, item.body, item.stop);
        let kept = rstrip(tail).len();
        call.extend_from_slice(slice_from(tail, kept));
        edits.push((item.body, item.stop, call));
    }
    let mut kept: Text = slice(clean, opening, span.1).to_vec();
    for item in chosen {
        let (low, high) = (item.body - opening, item.stop - opening);
        let mut next = kept[..low.min(kept.len())].to_vec();
        next.extend(std::iter::repeat(' ').take(high - low));
        next.extend_from_slice(slice_from(&kept, high));
        kept = next;
    }
    let declarations = declared(slice(clean, opening, span.1));
    let words: BTreeSet<Text> = chosen.iter().flat_map(|i| i.made.moved.iter().cloned()).collect();
    for word in words {
        if re(&format!(r"\b{}\b", st(&word))).find_all(&kept).len() == 1 {
            let entry = declarations.get(&word).ok_or(())?;
            let (low, high) = (opening + entry[0].1, opening + entry[0].2);
            let line = (rfind_char(source, '\n', low) + 1) as usize;
            let end = (line_end(source, high)) as isize;
            let between = {
                // `source[high:end]` with `end == -1` is `source[high:-1]`
                let stop = if end < 0 { source.len() as isize - 1 } else { end };
                if stop <= high as isize { &source[0..0] } else { &source[high..stop as usize] }
            };
            if strip(slice(source, line, low)).is_empty() && strip(between).is_empty() {
                edits.push((line, (end + 1) as usize, vec![]));
            } else {
                edits.push((low, high, vec![]));
            }
        }
    }
    Ok(edit(source, &edits))
}

fn line_end(source: &[char], from: usize) -> i64 {
    (from..source.len()).find(|&i| source[i] == '\n').map_or(-1, |i| i as i64)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let part = view(source, name);
    let span = find(source, name);
    let (Some(part), Some(span)) = (part, span) else { return Ok(vec![]) };
    let clean = &part.clean;
    let head_re = re(&format!(r"\b{}\s*\(", esc(name)));
    let Some(head) = head_re.search(slice(clean, span.0, part.opening), 0) else { return Ok(vec![]) };
    let lead = slice(clean, span.0, span.0 + head[0].unwrap());
    let spaced: Text = lead.iter().flat_map(|&c| if c == '*' { vec![' ', '*', ' '] } else { vec![c] }).collect();
    let words: Vec<String> = spaced
        .split(|&c| py_isspace(c))
        .filter(|w| !w.is_empty())
        .map(st)
        .filter(|w| !["static", "inline", "extern"].contains(&w.as_str()))
        .collect();
    let kind = cs(&words.join(" "));
    if kind.is_empty() || fullmatch(&[&cs(r"[\w\s*]+")], 0, &kind).is_none() {
        return Ok(vec![]);
    }
    let params = parameters(clean, span.0, part.opening, name);
    let function = Function { clean: slice(clean, part.opening, part.end).to_vec(), at: part.opening };
    let mut results: Vec<(String, Text)> = vec![];
    let switch_re = re(r"\bswitch\s*\(");
    for switch in switch_re.find_all(&function.clean) {
        let Some(after) = close_paren(clean, part.opening + switch[1].unwrap() - 1).filter(|&a| a != 0) else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice_from(clean, after), 0) else { continue };
        let opening = after + brace[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        let (mut found, mut taken): (Vec<Item>, BTreeSet<Text>) = (vec![], BTreeSet::new());
        for arm in arms_of(clean, opening, end).ok_or(())? {
            let Some((start, body, stop)) = arm else { continue };
            let Some(statements) = returns(clean, body, stop) else { continue };
            let raw = slice(clean, start + 4, body.saturating_sub(1));
            let label: Text = {
                // `re.sub(r'\W+', '', ...)`: drop every non-word character
                raw.iter().copied().filter(|&c| c.is_alphanumeric() || c == '_').collect()
            };
            let label = if label.is_empty() { cs("value") } else { label };
            if let Some(made) = helper(source, clean, name, &kind, &label, statements, &params, &function, &mut taken)? {
                found.push(Item { body, stop, made });
            }
        }
        if found.is_empty() {
            continue;
        }
        let mut groups: Vec<Vec<&Item>> = vec![found.iter().collect()];
        if found.len() > 1 {
            groups.extend(found.iter().take(SINGLES).map(|i| vec![i]));
        }
        for group in groups {
            results.push((FAMILY.to_string(), apply(source, clean, span, part.opening, &kind, &group)?));
        }
    }
    Ok(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_arm_return_helpers.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
