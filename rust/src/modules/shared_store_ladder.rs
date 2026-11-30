//! shared_store_ladder.py: a switch-like `if` ladder m2c read back with shared stores behind labels, written as compound
//! updates per arm. Public Python-named function: `variants(source, name)`.
//! `None` (ni) where Python raises (`int(literal, 0)` of a literal with a leading zero) or `goto_paths_written_out` hands over.
use super::csource::{blank, find};
use super::goto_paths_written_out;
use super::goto_structure_repairs::Arena;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::inverted_guard_ladder;
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::wave3_m_util::int0;
use super::escape;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "shared_store_ladder";
const TURNS: usize = 8;
const LITERAL: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?";
const PLACE: &str = r"(?:\(\([^;={}\n]*?\)->\w+|M2C_FIELD\([^;={}\n]*?\)|[A-Za-z_]\w*(?:(?:->|\.)\w+)+)";
const WIDE: &str = r"(?:s32|u32|int|long)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn full(pattern: &str, t: &[char]) -> bool {
    re(&format!(r"(?:{pattern})\Z")).match_at(t, 0).is_some()
}

fn count(pattern: &str, t: &[char]) -> usize {
    re(pattern).find_all(t).len()
}

/// `_inline_scratch(source, name)`.
fn inline_scratch(source: &[char], name: &[char]) -> Result<Text, ()> {
    let Some(part) = view(source, name) else { return Ok(source.to_vec()) };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let pair_re = re_m(&format!(r"^([ \t]*)({IDENT}) = ([^;={{}}\n]+);\n([ \t]*)({PLACE}) = \2;\n"));
    let pairs = finditer(&pair_re, clean, part.opening, part.end);
    let mut spans: Vec<(usize, usize, Text)> = vec![];
    let mut locals: Vec<Text> = vec![];
    for hit in &pairs {
        let v = group(clean, hit, 2).to_vec();
        if !locals.contains(&v) {
            locals.push(v);
        }
    }
    for local in locals {
        let mine: Vec<&Vec<Option<usize>>> = pairs.iter().filter(|h| group(clean, h, 2) == &local[..]).collect();
        let l = st(&local);
        let Some(declared) = re_m(&format!(r"^[ \t]*(\w+) {l};\n")).search(body, 0) else { continue };
        if count(&format!(r"\b{l}\b"), body) != 2 * mine.len() + 1 {
            continue;
        }
        let wide = full(WIDE, group(body, &declared, 1));
        if !wide {
            let mut all = true;
            for h in &mine {
                let e = group(clean, h, 3);
                if !full(LITERAL, e) {
                    all = false;
                    break;
                }
                let trimmed: &[char] = &e[..e.iter().rposition(|c| !matches!(c, 'u' | 'U')).map_or(0, |p| p + 1)];
                let small = int0(trimmed)?.is_some_and(|v| v < 0x80);
                if !small {
                    all = false;
                    break;
                }
            }
            if !all {
                continue;
            }
        }
        for hit in &mine {
            let value = group(clean, hit, 3);
            let place = group(clean, hit, 5);
            let mut text = group(clean, hit, 1).to_vec();
            text.extend_from_slice(place);
            text.extend_from_slice(&[' ', '=', ' ']);
            text.extend_from_slice(value);
            text.extend_from_slice(&[';', '\n']);
            spans.push((hit[0].unwrap(), hit[1].unwrap(), text));
        }
        spans.push((part.opening + declared[0].unwrap(), part.opening + declared[1].unwrap(), vec![]));
    }
    Ok(if spans.is_empty() { source.to_vec() } else { edit(source, &spans) })
}

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `_base(place)`.
fn base(place: &[char]) -> Text {
    let found = re(r"->|M2C_FIELD\(").search(place, 0);
    let (head, from_end): (&[char], bool) = match &found {
        Some(m) if m[1].unwrap() - m[0].unwrap() == 2 && place[m[0].unwrap()] == '-' => (&place[..m[0].unwrap()], true),
        Some(m) => (&place[m[1].unwrap()..], false),
        None => (place, false),
    };
    let ids = idents(head);
    if ids.is_empty() {
        return vec![];
    }
    if found.is_some() && from_end { ids.last().unwrap().clone() } else { ids[0].clone() }
}

/// `str.splitlines()` boundaries.
fn splitlines(t: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let mut cur: Text = vec![];
    let mut i = 0;
    while i < t.len() {
        let c = t[i];
        if matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            if c == '\r' && t.get(i + 1) == Some(&'\n') {
                i += 1;
            }
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
        i += 1;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn strip(t: &[char]) -> Text {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    t[a..b].to_vec()
}

fn compound_in(part: &View, source: &[char]) -> Option<Vec<(usize, usize, Text)>> {
    let clean = &part.clean;
    let last = clean[part.opening..(part.end + 1).min(clean.len())].iter().rposition(|&c| c == '}').map(|p| p + part.opening);
    let mut a = Arena::empty();
    let root = a.parse(clean, part.opening + 1, last.unwrap_or(0)).ok()?;
    let ids = a.lists[root].clone();
    let tree: Vec<usize> = a.walked(&ids).into_iter().map(|x| x.0).collect();
    let mut ifs: Vec<(usize, usize)> = vec![];
    for &s in &tree {
        if a.sts[s].kind == "if" {
            ifs.retain(|(k, _)| *k != a.sts[s].start);
            ifs.push((a.sts[s].start, s));
        }
    }
    let initial = re_m(&(format!(r"^[ \t]*({PLACE}) = ({IDENT});\n")
        + r"((?:[ \t]*[^;{}\n]+ = [^;{}()\n]+;\n|[ \t]*M2C_FIELD\([^;{}\n]*\) = [^;{}()\n]+;\n)*)([ \t]*)(?=if \()"));
    let call = re(r"(?<![\w.])(?!(?:if|sizeof|M2C_FIELD)\b)[A-Za-z_]\w*\s*\(");
    let mut spans = vec![];
    for hit in finditer(&initial, clean, part.opening, part.end) {
        let Some(&(_, sid)) = ifs.iter().find(|(k, _)| *k == hit[1].unwrap()) else { continue };
        let stmt = (a.sts[sid].start, a.sts[sid].end);
        let place = group(source, &hit, 1).to_vec();
        let value = group(clean, &hit, 2).to_vec();
        let b = base(&place);
        let written: Vec<Text> = splitlines(group(clean, &hit, 3)).iter().map(|line| {
            let first = match line.windows(3).position(|w| w == [' ', '=', ' ']) { Some(p) => &line[..p], None => &line[..] };
            strip(first)
        }).collect();
        if written.iter().any(|w| *w == value || *w == b || *w == place || base(w) != b) {
            continue;
        }
        let ladder = &clean[stmt.0..stmt.1];
        let cond_re = re(r"\bif \(([^{}]*)\) \{");
        let effect = re(r"\w\s*\(|(?<![=!<>])=(?!=)|\+\+|--");
        if cond_re.find_all(ladder).iter().any(|m| effect.search(group(ladder, m, 1), 0).is_some()) {
            continue;
        }
        if call.search(ladder, 0).is_some() || re(r"\b(?:for|while|do|switch|goto)\b|\+\+|--").search(ladder, 0).is_some() {
            continue;
        }
        let (pe, ve) = (esc(&place), esc(&value));
        let update = re(&format!(r"({pe}) = (?:\({WIDE}\) )?\(?(?:{ve}|{pe}) ([-+]) ({LITERAL})\)?;"));
        let arms = finditer(&update, source, stmt.0, stmt.1);
        let writes = count(&format!(r"{pe}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)"), &source[stmt.0..stmt.1]);
        let else_re = re(r"\belse\b");
        let apart = arms.windows(2).all(|w| else_re.search(slice(clean, w[0][1].unwrap(), w[1][0].unwrap()), 0).is_some());
        if arms.is_empty() || writes != arms.len() || !apart || re(&format!(r"\b{ve}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)")).search(ladder, 0).is_some() {
            continue;
        }
        for m in &arms {
            let t: Text = format!("{} {}= {};", st(&place), st(group(source, m, 2)), st(group(source, m, 3))).chars().collect();
            spans.push((m[0].unwrap(), m[1].unwrap(), t));
        }
    }
    Some(spans)
}

/// `_compound(source, name)`.
fn compound(source: &[char], name: &[char]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    match compound_in(&part, source) {
        Some(spans) if !spans.is_empty() => edit(source, &spans),
        _ => source.to_vec(),
    }
}

/// `variants(source, name)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    if find(source, name).is_none() {
        return Some(vec![]);
    }
    let mut text = source.to_vec();
    if re(r"\bgoto\b").search(&blank(source), 0).is_some() {
        let written = goto_paths_written_out::variants(source, name)?;
        if written.is_empty() {
            return Some(vec![]);
        }
        text = written[0].1.clone();
    }
    for _ in 0..TURNS {
        match inverted_guard_ladder::flatten(&text, name) {
            Some(t) => text = t,
            None => break,
        }
    }
    let scratch = inline_scratch(&text, name).ok()?;
    let done = compound(&scratch, name);
    if done == scratch {
        return Some(vec![]);
    }
    Some(vec![(FAMILY.to_string(), done)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_store_ladder.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
