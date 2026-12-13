//! sentinel_countdown_postdec.py: m2c's `-1` sentinel countdown written as `while (n-- != 0)`. Complete for every argument.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, re, slice, Edit};
use super::wave3_m_util::{rfind_ch, strip};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "sentinel_countdown_postdec";
const WIDE: &str = r"(?:u32|s32|unsigned\s+int|signed\s+int|unsigned|int|unsigned\s+long|long)";
const NEG: &str = r"(?:\(\s*-\s*(?:1|0x1)\s*\)|-\s*(?:1|0x1)(?!\w)|0xFFFFFFFFU?(?!\w))";
const ONE: &str = r"(?:1|0x1)(?!\w)";

fn sum_only(text: &[char]) -> bool {
    let (mut flat, mut depth): (Text, isize) = (vec![], 0);
    for &c in text {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
            if depth == 0 {
                flat.push('x');
            }
        } else if depth == 0 {
            flat.push(c);
        }
    }
    depth == 0 && super::wave3_m_util::fullmatch(&[&cs(r"(?:[\w\s.+*]|->|-)+")], 0, &flat).is_some()
}

fn skip(text: &[char], mut at: usize) -> usize {
    while at < text.len() && py_isspace(text[at]) {
        at += 1;
    }
    at
}

fn block(clean: &[char], opening: usize) -> Option<usize> {
    close(clean, opening, '{', '}').filter(|&e| e != 0 && e > opening)
}

fn split(t: &[char]) -> Vec<Text> {
    t.split(|&c| py_isspace(c)).filter(|p| !p.is_empty()).map(|p| p.to_vec()).collect()
}

/// `re.compile(p).match(text, pos, endpos)`.
fn match_in(p: &str, text: &[char], pos: usize, endpos: usize) -> Option<Vec<Option<usize>>> {
    let endpos = endpos.min(text.len());
    if pos > endpos {
        return None;
    }
    re(p).match_at(&text[..endpos], pos)
}

type Found = (usize, usize, usize, Option<Text>);

fn the_loop(clean: &[char], at: usize, limit: usize, counter: &[char], after: usize) -> Option<Found> {
    let name: String = escape(counter).iter().collect();
    let step = format!(r"\s*(?:{name}\s*-=\s*{ONE}|{name}\s*--|--\s*{name}\b|{name}\s*=\s*{name}\s*-\s*{ONE})\s*;");
    let head = match_in(r"(for\s*\(\s*;\s*;\s*\)|do)\s*\{", clean, at, limit)?;
    let opening = head[1].unwrap() - 1;
    let is_do = clean[head[2].unwrap()..head[3].unwrap()] == cs("do")[..];
    let end = block(clean, opening)?;
    if end > limit {
        return None;
    }
    let first = match_in(&step, clean, opening + 1, end - 1)?;
    let start = first[1].unwrap();
    if is_do {
        let tail = match_in(&format!(r"\s*while\s*\(\s*{name}\s*!=\s*{NEG}\s*\)\s*;"), clean, end, limit)?;
        return Some((start, end - 1, tail[1].unwrap(), None));
    }
    let leave = format!(
        r"if\s*\(\s*{name}\s*==\s*{NEG}\s*\)\s*\{{\s*(break|goto\s+({IDENT})|return\b[^;{{}}]*)\s*;\s*\}}(?:\s*continue\s*;)?(?:\s*break\s*;)?\s*$"
    );
    let cut = &clean[..(end - 1).min(clean.len())];
    let last = re(&leave).search(cut, start)?;
    let label: Option<Text> = match (last[4], last[5]) {
        (Some(a), Some(b)) => Some(clean[a..b].to_vec()),
        _ => None,
    };
    let exit = &clean[last[2].unwrap()..last[3].unwrap()];
    if let Some(l) = &label {
        let l: String = l.iter().collect();
        match_in(&format!(r"\s*{l}\s*:(?!:)"), clean, after, clean.len())?;
    }
    if exit.starts_with(&cs("return")) {
        let follows = match_in(&format!(r"(?:\s*{IDENT}\s*:(?!:))*\s*(return\b[^;{{}}]*);"), clean, after, clean.len())?;
        if split(&clean[follows[2].unwrap()..follows[3].unwrap()]) != split(exit) {
            return None;
        }
    }
    Some((start, last[0].unwrap(), end, label))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut out = vec![];
    let starts = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=(?!=)([^;{{}}]+?)\s*-\s*{ONE}\s*;"));
    for init in finditer(&starts, clean, part.opening, part.end) {
        let (counter, value_span) = ((init[2].unwrap(), init[3].unwrap()), (init[4].unwrap(), init[5].unwrap()));
        let counter = &clean[counter.0..counter.1];
        let value = strip(&clean[value_span.0..value_span.1]);
        let word: String = escape(counter).iter().collect();
        let body = part.body();
        if re(&format!(r"(?<![\w.>]){WIDE}\s+{word}\s*;")).find_all(body).len() != 1
            || re(&format!(r"(?&)\s*{word}\b\s*[),;]")).search(body, 0).is_some()
        {
            continue;
        }
        if !sum_only(value) || re(&format!(r"\b{word}\b")).search(value, 0).is_some() {
            continue;
        }
        let Some(guard) = re(&format!(r"\bif\s*\(\s*{word}\s*!=\s*{NEG}\s*\)\s*\{{")).search(&clean[..part.end.min(clean.len())], init[1].unwrap()) else { continue };
        let between = slice(clean, init[1].unwrap(), guard[0].unwrap());
        if re(&format!(r"\b{word}\b|[{{}}]|\b(?:goto|return|if|for|while|do|switch)\b|(?<!:):(?!:)")).search(between, 0).is_some() {
            continue;
        }
        let Some(guard_end) = block(clean, guard[1].unwrap() - 1) else { continue };
        if match_in(r"\s*else\b", clean, guard_end, clean.len()).is_some() {
            continue;
        }
        let Some((body_start, body_end, loop_end, label)) = the_loop(clean, skip(clean, guard[1].unwrap()), guard_end - 1, counter, guard_end) else { continue };
        if !strip(slice(clean, loop_end, guard_end - 1)).is_empty() {
            continue;
        }
        let lb = slice(clean, body_start, body_end);
        if re(&format!(r"\b{word}\b|\b(?:break|continue|goto|case|default)\b")).search(lb, 0).is_some() {
            continue;
        }
        let g0 = guard[0].unwrap();
        let line = rfind_ch(source, '\n', 0, g0).map_or(0, |p| p + 1);
        let mut indent = slice(source, line, g0).to_vec();
        if !strip(&indent).is_empty() {
            indent = cs("    ");
        }
        let raw = slice(source, body_start, body_end);
        let a = raw.iter().position(|&c| c != '\n').unwrap_or(raw.len());
        let b = raw.iter().rposition(|&c| c != '\n').map_or(a, |p| p + 1);
        let inner = super::wave3_m_util::rstrip(&raw[a..b.max(a)]);
        let mut lp = cs("while (");
        lp.extend_from_slice(counter);
        lp.extend(cs("-- != 0) {\n"));
        lp.extend_from_slice(inner);
        lp.push('\n');
        lp.extend_from_slice(&indent);
        lp.push('}');
        let value_text = strip(slice(source, value_span.0, value_span.1));
        let mut vt = cs(" ");
        vt.extend_from_slice(value_text);
        vt.push(';');
        let mut edits: Vec<Edit> = vec![(value_span.0, init[1].unwrap(), vt), (g0, guard_end, lp)];
        if let Some(l) = &label {
            let ls: String = l.iter().collect();
            if re(&format!(r"\bgoto\s+{ls}\b")).find_all(body).len() == 1 {
                let marker = match_in(&format!(r"\s*{ls}\s*:"), clean, guard_end, clean.len()).unwrap();
                let end = match match_in(r"\s*;", clean, marker[1].unwrap(), clean.len()) {
                    Some(e) => e[1].unwrap(),
                    None => marker[1].unwrap(),
                };
                edits.push((guard_end, end, vec![]));
            }
        }
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sentinel_countdown_postdec.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
