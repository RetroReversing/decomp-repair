//! statement_across_call.py: a one-line store or initialiser moved across the call beside it, and a test's call taken out first.
//! Public: [`variants`]`(source, name, header)`, [`LIMIT`]. Complete. `None` (`ni`) where the Python raises
//! (`_insert_declaration` with no indented line) or would never end (a `do {} while` with no `;` after it).
use super::integer_repair_support::{edit, view, View, IDENT};
use super::local_split_reuse::{balanced, insert_declaration, return_type};
use super::pattern_repairs::{finditer, group, lstrip, re, slice, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;
type R<T> = Option<T>;

const FAMILY_HOIST: &str = "statement_hoist_over_call";
const FAMILY_SINK: &str = "statement_sink_past_call";
const FAMILY_CONDITION: &str = "condition_call_before_store";
pub const LIMIT: usize = 8;
const REACH: usize = 2;
const KEYWORDS: [&str; 20] = [
    "break", "case", "continue", "default", "do", "else", "enum", "extern", "for", "goto", "if", "register", "return", "sizeof", "static", "struct",
    "switch", "typedef", "union", "while",
];
const SIMPLE: &str = r"(?:([^;{}=!<()]*(?:M2C_FIELD\s*\([^;{}=]*\)|\*\s*\([^;{}=]*\)[^;{}=]*)?[^;{}=!<()]*?)\s*=(?!=)\s*(-?\s*(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d*)?[fFuU]*))\s*;)\Z";

fn call_re() -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>])(?!(?:{})\b)({IDENT})\s*\(", KEYWORDS.join("|")))
}

fn rfind(t: &[char], c: char, hi: usize) -> isize {
    t[..hi.min(t.len())].iter().rposition(|&x| x == c).map_or(-1, |p| p as isize)
}

/// `_statements(clean, lo, hi)`: `(start, end, compound)`.
pub fn statements(clean: &[char], lo: usize, hi: usize) -> R<Vec<(usize, usize, bool)>> {
    let mut out = vec![];
    let mut at = lo;
    let hi_len = hi.min(clean.len());
    while at < hi {
        while at < hi && matches!(clean.get(at), Some(' ' | '\t' | '\r' | '\n')) {
            at += 1;
        }
        if at >= hi {
            break;
        }
        let start = at;
        let (mut depth, mut brace) = (0i64, false);
        while at < hi {
            let c = *clean.get(at)?;
            if c == '(' {
                depth += 1;
            } else if c == ')' {
                depth -= 1;
            } else if c == '{' && depth == 0 {
                brace = true;
                let mut level = 0i64;
                while at < hi {
                    level += match clean.get(at) {
                        Some('{') => 1,
                        Some('}') => -1,
                        _ => 0,
                    };
                    at += 1;
                    if level == 0 {
                        break;
                    }
                }
                let rest = lstrip(slice(clean, at, hi));
                if rest.starts_with(&cs("else")) {
                    at = hi_len - rest.len() + 4;
                    continue;
                }
                if re(r"\s*while\b").match_at(rest, 0).is_some() && re(r"\s*do\b").match_at(slice(clean, start, start + 8), 0).is_some() {
                    let semi = clean.iter().skip(at).position(|&x| x == ';')?;
                    at += semi + 1;
                }
                break;
            } else if c == ';' && depth == 0 {
                at += 1;
                break;
            }
            at += 1;
        }
        let compound = brace || re(r"(?:if|for|while|switch|do)\b").match_at(slice(clean, start, at), 0).is_some();
        out.push((start, at, compound));
    }
    Some(out)
}

/// `_blocks(clean, lo, hi)`.
pub fn blocks(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut stack = vec![];
    let mut found = vec![(lo, hi.wrapping_sub(1))];
    for at in lo..hi.min(clean.len()) {
        if clean[at] == '{' {
            stack.push(at);
        } else if clean[at] == '}' {
            if let Some(o) = stack.pop() {
                found.push((o + 1, at));
            }
        }
    }
    found
}

fn line_span(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let begin = (rfind(source, '\n', start) + 1) as usize;
    let stop = source.iter().skip(end).position(|&c| c == '\n').map_or(source.len(), |p| end + p);
    let blank = |t: &[char]| t.iter().all(|&c| py_isspace(c));
    if blank(slice(source, begin, start)) && blank(slice(source, end, stop)) {
        return (begin, (stop + 1).min(source.len()));
    }
    (start, end)
}

/// `_simple(clean, start, end)`: the left side of a plain literal assignment (`None` for no match or a compound assignment).
fn simple(clean: &[char], start: usize, end: usize) -> Option<Text> {
    let text = super::csource::strip(slice(clean, start, end));
    let m = re(SIMPLE).match_at(text, 0)?;
    let lhs = group(text, &m, 1);
    if matches!(super::pattern_repairs::rstrip(lhs).last(), Some('+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '<' | '>')) {
        return None;
    }
    Some(lhs.to_vec())
}

pub fn has_call(clean: &[char], start: usize, end: usize) -> bool {
    let t = slice(clean, start, end);
    let mut text: Text = vec![];
    let word = cs("M2C_FIELD");
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(&word) {
            i += word.len();
        } else {
            text.push(t[i]);
            i += 1;
        }
    }
    call_re().search(&text, 0).is_some()
}

fn squeeze(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn indent_at(source: &[char], start: usize) -> Text {
    let from = (rfind(source, '\n', start) + 1) as usize;
    source[from..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()
}

fn move_children(source: &[char], name: &[char], part: &View) -> Out {
    let mut out: Out = vec![];
    let clean = &part.clean;
    for (lo, hi) in blocks(clean, part.opening + 1, part.end) {
        let Some(items) = statements(clean, lo, hi) else { return out };
        for (index, &(start, end, compound)) in items.iter().enumerate() {
            let Some(lhs) = (if compound { None } else { simple(clean, start, end) }) else { continue };
            if has_call(clean, start, end) {
                continue;
            }
            for direction in [-1i64, 1] {
                for reach in 1..=REACH {
                    let passed: Vec<(usize, usize, bool)> = if direction < 0 {
                        if index < reach {
                            continue;
                        }
                        items[index - reach..index].to_vec()
                    } else {
                        items.iter().skip(index + 1).take(reach).copied().collect()
                    };
                    if passed.len() != reach {
                        continue;
                    }
                    if passed.iter().any(|i| i.2) || !passed.iter().any(|&(a, b, _)| has_call(clean, a, b)) {
                        continue;
                    }
                    let mut between: Text = vec![];
                    for &(a, b, _) in &passed {
                        between.extend(squeeze(slice(clean, a, b)));
                    }
                    let place = squeeze(&lhs);
                    let plain = re(&format!(r"(?:{IDENT})\Z")).match_at(&place, 0).is_some();
                    let hit = if plain {
                        re(&format!(r"(?<![\w.>]){}\b", escape(&place).iter().collect::<String>())).search(&between, 0).is_some()
                    } else {
                        place.is_empty() || between.windows(place.len()).any(|w| w == &place[..])
                    };
                    if hit {
                        continue;
                    }
                    let text = slice(source, start, end).to_vec();
                    let cut = line_span(source, start, end);
                    let indent = indent_at(source, start);
                    let (child, family) = if direction < 0 {
                        let first = passed[0].0;
                        let at = (rfind(source, '\n', first) + 1) as usize;
                        let mut ins = indent.clone();
                        ins.extend_from_slice(&text);
                        ins.push('\n');
                        let edits: Vec<Edit> = vec![(cut.0, cut.1, vec![]), (at, at, ins)];
                        (edit(source, &edits), FAMILY_HOIST)
                    } else {
                        let last = passed[passed.len() - 1].1;
                        let mut ins = vec!['\n'];
                        ins.extend_from_slice(&indent);
                        ins.extend_from_slice(&text);
                        let edits: Vec<Edit> = vec![(cut.0, cut.1, vec![]), (last, last, ins)];
                        (edit(source, &edits), FAMILY_SINK)
                    };
                    if view(&child, name).is_some() {
                        out.push((family.to_string(), child));
                    }
                }
            }
        }
    }
    out
}

fn condition_children(source: &[char], name: &[char], part: &View, header: &[char]) -> R<Out> {
    let mut out: Out = vec![];
    let clean = &part.clean;
    let mut used: BTreeSet<Text> =
        re(IDENT).find_all(slice(clean, part.opening, part.end)).iter().map(|m| clean[part.opening + m[0].unwrap()..part.opening + m[1].unwrap()].to_vec()).collect();
    let calls = call_re();
    for (lo, hi) in blocks(clean, part.opening + 1, part.end) {
        let items = statements(clean, lo, hi)?;
        for pair in items.windows(2) {
            let ((start, end, compound), (nstart, nend, ncompound)) = (pair[0], pair[1]);
            if compound || !ncompound || simple(clean, start, end).is_none() || has_call(clean, start, end) {
                continue;
            }
            if re(&format!(r"(?:case\b|default\b|{IDENT}\s*:(?!:))")).match_at(lstrip(slice(clean, start, end)), 0).is_some() {
                continue;
            }
            let Some(head) = re(r"if\s*\(").match_at(slice(clean, nstart, nend), 0) else { continue };
            let open_at = nstart + head[1].unwrap() - 1;
            let close = balanced(clean, open_at as isize);
            if close < 0 {
                continue;
            }
            let close = close as usize;
            let test = slice(clean, open_at + 1, close - 1);
            let found = finditer(&calls, test, 0, test.len());
            if found.len() != 1 || re(r"&&|\|\||\?").search(test, 0).is_some() {
                continue;
            }
            let c = &found[0];
            let callee = group(test, c, 1);
            let kind_name = return_type(header, callee);
            let last_word_void = kind_name.split(|&x| py_isspace(x)).filter(|w| !w.is_empty()).last().map_or(false, |w| w == &cs("void")[..]);
            if kind_name.is_empty() || (last_word_void && kind_name.last() != Some(&'*')) {
                continue;
            }
            let stop = balanced(clean, (open_at + c[1].unwrap()) as isize);
            if stop < 0 {
                continue;
            }
            let call_text: Text = slice(test, c[0].unwrap(), (stop as usize).saturating_sub(open_at + 1)).to_vec();
            let local = format!("call_{}", used.len());
            let indent = indent_at(source, start);
            let at = (rfind(source, '\n', start) + 1) as usize;
            let mut line = indent;
            line.extend(cs(&local));
            line.extend(cs(" = "));
            line.extend_from_slice(&call_text);
            line.extend(cs(";\n"));
            let s0 = open_at + 1 + c[0].unwrap();
            let edits: Vec<Edit> = vec![(s0, s0 + call_text.len(), cs(&local)), (at, at, line)];
            let child = edit(source, &edits);
            if let Some(moved) = view(&child, name) {
                let kn: String = kind_name.iter().collect();
                let declaration = if kind_name.last() == Some(&'*') { format!("{kn}{local};") } else { format!("{kn} {local};") };
                out.push((FAMILY_CONDITION.to_string(), insert_declaration(&child, &moved, &declaration, None)?));
                used.insert(cs(&local));
            }
        }
    }
    Some(out)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Out> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = slice(&part.clean, part.opening, part.end);
    if re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some() || super::pattern_repairs::re_m(r"^\s*#").search(body, 0).is_some() {
        return Some(vec![]);
    }
    let mut out = condition_children(source, name, &part, header)?;
    if re(r"\bgoto\b").search(body, 0).is_none() {
        out.extend(move_children(source, name, &part));
    }
    let mut seen: Out = vec![];
    for item in out {
        if item.1 != source && !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen.truncate(LIMIT);
    Some(seen)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "statement_across_call.variants" => {
            if a.len() < 2 || a.len() > 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = if a.len() == 3 { text(a[2]) } else { vec![] };
            Some(variants(&text(a[0]), &text(a[1]), &header).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
