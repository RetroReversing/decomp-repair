//! copied_field_compound.py: a field stored back from a local that still holds its value, written as the compound assignment.
//! Public: [`variants`]`(source, name, header)`, [`LIMIT`]. `None` (`ni`) only where the Python raises (`integer` on an
//! offset it cannot read).
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, Edit};
use super::scaffold_strip::unfence;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Option<T>;

const FAMILY: &str = "copied_field_compound";
const UNFENCED: &str = "copied_field_compound_unfenced";
const LIMIT: usize = 6;
const BYTE: &str = r"(?:s8|u8|char|signed\s+char|unsigned\s+char)";
const WIDTHS: [(&str, i128); 20] = [
    ("s8", 1), ("u8", 1), ("char", 1), ("signed char", 1), ("unsigned char", 1), ("s16", 2), ("u16", 2), ("short", 2), ("unsigned short", 2),
    ("s32", 4), ("u32", 4), ("int", 4), ("unsigned int", 4), ("unsigned", 4), ("f32", 4), ("float", 4), ("s64", 8), ("u64", 8), ("f64", 8), ("double", 8),
];
const WORD: [&str; 5] = ["s32", "u32", "int", "unsigned int", "unsigned"];

#[derive(PartialEq, Clone, Debug)]
enum Where {
    Off(i128),
    Name(Text),
}
#[derive(PartialEq, Clone, Debug)]
struct Place {
    offset: bool,
    base: Text,
    at: Where,
    ty: Option<Text>,
}

fn squash(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
}

fn unwrap(t: &[char]) -> Text {
    let mut t = strip(t).to_vec();
    while t.first() == Some(&'(') && close(&t, 0, '(', ')') == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

fn address(t: &[char]) -> R<Option<(Text, i128)>> {
    let t = unwrap(t);
    let p = format!(r"(?:\(\s*{BYTE}\s*\*\s*\)\s*({IDENT})|\(\s*\(\s*{BYTE}\s*\*\s*\)\s*({IDENT})\s*\))\s*\+\s*({NUMBER})");
    let Some(m) = fullmatch(&p, &t) else { return Some(None) };
    let base = if m[2].is_some() { group(&t, &m, 1) } else { group(&t, &m, 2) };
    Some(Some((base.to_vec(), integer(group(&t, &m, 3))?)))
}

fn place_of(text: &[char]) -> R<Option<Place>> {
    let text = unwrap(text);
    if let Some(m) = fullmatch(&format!(r"M2C_FIELD\s*\(\s*({IDENT})\s*,\s*([\w ]+?)\s*\*\s*,\s*({NUMBER})\s*\)"), &text) {
        return Some(Some(Place {
            offset: true,
            base: group(&text, &m, 1).to_vec(),
            at: Where::Off(integer(group(&text, &m, 3))?),
            ty: Some(squash(group(&text, &m, 2))),
        }));
    }
    if text.first() == Some(&'*') {
        let inner = unwrap(&text[1..]);
        if let Some(c) = re(r"\s*\(\s*([\w ]+?)\s*\*\s*\)").match_at(&inner, 0) {
            let rest = strip(slice_from(&inner, c[1].unwrap())).to_vec();
            let found = if rest.first() == Some(&'(') { address(&rest)? } else { None };
            if let Some((base, off)) = found {
                return Some(Some(Place { offset: true, base, at: Where::Off(off), ty: Some(squash(group(&inner, &c, 1))) }));
            }
        }
        return Some(None);
    }
    Some(fullmatch(&format!(r"({IDENT})\s*->\s*({IDENT})"), &text).map(|m| Place {
        offset: false,
        base: group(&text, &m, 1).to_vec(),
        at: Where::Name(group(&text, &m, 2).to_vec()),
        ty: None,
    }))
}

fn width(t: &[char]) -> Option<i128> {
    WIDTHS.iter().find(|(k, _)| cs(k) == t).map(|w| w.1)
}

fn apart(first: &Place, other: &Option<Place>, union: bool) -> bool {
    let Some(other) = other else { return false };
    if first.offset != other.offset || first.base != other.base {
        return false;
    }
    if !first.offset {
        return first.at != other.at && !union;
    }
    let (Some(fw), Some(ow)) = (first.ty.as_deref().and_then(width), other.ty.as_deref().and_then(width)) else { return false };
    let (Where::Off(a), Where::Off(b)) = (&first.at, &other.at) else { return false };
    a + fw <= *b || b + ow <= *a
}

/// `_assignment(text)`: `(left, compound operator, right)`.
fn assignment(text: &[char]) -> Option<(Text, Text, Text)> {
    let mut depth = 0i64;
    for (at, &c) in text.iter().enumerate() {
        depth += (c == '(' || c == '[') as i64 - (c == ')' || c == ']') as i64;
        if c != '=' || depth != 0 {
            continue;
        }
        if at >= 2 && (text[at - 2..at] == ['<', '<'] || text[at - 2..at] == ['>', '>']) {
            return Some((strip(&text[..at - 2]).to_vec(), text[at - 2..at].to_vec(), strip(&text[at + 1..]).to_vec()));
        }
        if text.get(at + 1) == Some(&'=') || (at >= 1 && matches!(text[at - 1], '=' | '!' | '<' | '>')) {
            return None;
        }
        let op: Text = if at >= 1 && "+-*/%&|^".contains(text[at - 1]) { vec![text[at - 1]] } else { vec![] };
        return Some((strip(&text[..at - op.len()]).to_vec(), op, strip(&text[at + 1..]).to_vec()));
    }
    None
}

fn calls(text: &[char]) -> bool {
    re(&format!(r"\b({IDENT})\s*\(")).find_all(text).iter().any(|m| {
        let w = group(text, m, 1);
        w != &cs("M2C_FIELD")[..] && w != &cs("sizeof")[..]
    })
}

fn pure(text: &[char]) -> bool {
    !(calls(text) || re(r"\+\+|--(?!>)|(?<![=!<>])=(?!=)|\bvolatile\b").search(text, 0).is_some())
}

fn statements(clean: &[char], start: usize, end: usize) -> Option<Vec<(usize, usize)>> {
    let (mut spans, mut at, mut begin, mut depth) = (vec![], start, start, 0i64);
    while at < end {
        let c = *clean.get(at)?;
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
        } else if depth == 0 && matches!(c, '{' | '}' | ';') {
            let seg = slice(clean, begin, at);
            let text = strip(seg);
            if c == ';' {
                if !text.is_empty() && fullmatch(r"while\s*\(\s*0\s*\)", text).is_none() {
                    spans.push((begin + seg.len() - lstrip(seg).len(), at));
                }
            } else if !text.is_empty() && text != &cs("do")[..] {
                return None;
            }
            begin = at + 1;
        }
        at += 1;
    }
    Some(spans)
}

fn plain_blocks(clean: &[char], opening: usize, begin: usize, start: usize) -> bool {
    let mut stack: Vec<usize> = vec![];
    for at in opening..start {
        if clean[at] == '{' {
            stack.push(at);
        } else if clean[at] == '}' {
            let Some(brace) = stack.pop() else { return false };
            if brace < begin && begin < at {
                let head = rstrip(slice(clean, opening, brace));
                if head.ends_with(&cs("do")) && re(r"\s*while\s*\(\s*0\s*\)\s*;").match_at(clean, at + 1).is_some() {
                    continue;
                }
                if head.is_empty() || !matches!(head[head.len() - 1], ';' | '{' | '}') {
                    return false;
                }
            }
        }
    }
    true
}

fn local_declared(body: &[char], name: &[char]) -> bool {
    re(&format!(r"(?<![\w])(?:unsigned int|unsigned|s32|u32|int)\s+{}\s*;", escape(name).iter().collect::<String>())).search(body, 0).is_some()
}

fn operands(right: &[char]) -> Option<(char, Text, Text)> {
    let mut right = unwrap(right);
    if let Some(c) = re(r"\(\s*(?:s32|u32|int|unsigned int|unsigned)\s*\)\s*").match_at(&right, 0) {
        let e = c[1].unwrap();
        if right.get(e) == Some(&'(') && close(&right, e, '(', ')') == Some(right.len()) {
            right = unwrap(&right[e..]);
        }
    }
    let (mut depth, mut found) = (0i64, vec![]);
    for at in 0..right.len() {
        let c = right[at];
        depth += (c == '(' || c == '[') as i64 - (c == ')' || c == ']') as i64;
        if depth != 0 || at == 0 {
            continue;
        }
        if "?:<>=/%,".contains(c) {
            if c == '>' && right[at - 1] == '-' {
                continue;
            }
            return None;
        }
        if "+-*&|^".contains(c) && !"+-*&|^(".contains(right[at - 1]) && !(right[at - 1] == '-' && c == '>') && !(c == '-' && right.get(at + 1) == Some(&'>')) {
            let before = rstrip(&right[..at]);
            if !before.is_empty() && !"+-*&|^".contains(before[before.len() - 1]) && !matches!(right.get(at + 1), Some('&' | '|' | '+' | '-' | '=')) {
                found.push(at);
            }
        }
    }
    let cast = re(r"\(\s*[\w ]+\**\s*\)\s*$");
    found.retain(|&at| cast.search(&right[..at], 0).is_none());
    if found.len() != 1 {
        return None;
    }
    let at = found[0];
    Some((right[at], strip(&right[..at]).to_vec(), strip(&right[at + 1..]).to_vec()))
}

fn harmless(text: &[char], place: &Place, local: &[char], body: &[char], union: bool) -> R<bool> {
    if calls(text) {
        return Some(false);
    }
    let Some((left, _, right)) = assignment(text) else {
        return Some(re(r"\+\+|--(?!>)").search(text, 0).is_none());
    };
    if re(r"\+\+|--(?!>)|(?<![=!<>])=(?!=)").search(&right, 0).is_some() {
        return Some(false);
    }
    if fullmatch(IDENT, &left).is_some() {
        let e: String = escape(&left).iter().collect();
        return Some(left != local && left != place.base && re(&format!(r"\b[A-Za-z_]\w*[\s*]+{e}\s*;")).search(body, 0).is_some());
    }
    Some(apart(place, &place_of(&left)?, union))
}

fn sites(source: &[char], name: &[char], header: &[char]) -> R<Vec<Edit>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    if re_m(r"^\s*#").search(slice(clean, part.opening, part.end), 0).is_some() {
        return Some(vec![]);
    }
    let mut ctx = clean.clone();
    ctx.extend(blank(header));
    let union = re(r"\bunion\b").search(&ctx, 0).is_some();
    let body = slice(clean, part.opening, part.end);
    let inner = slice(clean, part.opening + 1, part.end - 1);
    let control = re(r"\b(?:if|else|for|switch|return|goto|break|continue|case|default|asm|__asm__)\b");
    let mut out: Vec<Edit> = vec![];
    for hit in re(r"[^;{}]+;").find_all(inner) {
        let h = &inner[hit[0].unwrap()..hit[1].unwrap()];
        let start = part.opening + 1 + hit[0].unwrap() + h.len() - lstrip(h).len();
        let stop = part.opening + 1 + hit[1].unwrap();
        let Some((field, sop, right)) = assignment(strip(slice(clean, start, stop - 1))) else { continue };
        if !sop.is_empty() {
            continue;
        }
        let place = place_of(&field)?;
        let operation = if place.is_some() { operands(&right) } else { None };
        let (Some(place), Some((op, first, second))) = (place, operation) else { continue };
        if (place.offset && !place.ty.as_deref().map_or(false, |t| WORD.iter().any(|w| cs(w) == t))) || !pure(&field) || !pure(&right) {
            continue;
        }
        for (local, other) in [(&first, &second), (&second, &first)] {
            if *local == second && !"+*&|^".contains(op) {
                continue;
            }
            let le: String = escape(local).iter().collect();
            if fullmatch(IDENT, local).is_none() || !local_declared(body, local) || re(&format!(r"\b{le}\b")).search(other, 0).is_some() {
                continue;
            }
            if re(&format!(r"(?&)\s*{le}\b(?!\s*(?:->|\.|\[))")).search(body, 0).is_some() {
                continue;
            }
            let region = slice(clean, part.opening, start);
            let loads = finditer(
                &re(&format!(r"(?<![\w.>])(?:{le}\s*(?:[+\-*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{le}\b|{le}\s*(?:\+\+|--))")),
                region,
                0,
                region.len(),
            );
            let Some(last) = loads.last() else { continue };
            let begin = part.opening + last[0].unwrap();
            let Some(finish) = clean.iter().skip(begin).position(|&c| c == ';').map(|p| begin + p) else { continue };
            let Some((l0, l1, l2)) = assignment(strip(slice(clean, begin, finish))) else { continue };
            if !l1.is_empty() || l0 != *local {
                continue;
            }
            let un = unwrap(&l2);
            let value = match re(r"^\(\s*(?:s32|u32|int)\s*\)\s*").search(&un, 0) {
                Some(m) => un[m[1].unwrap()..].to_vec(),
                None => un,
            };
            if place_of(&value)?.as_ref() != Some(&place) {
                continue;
            }
            let between = statements(clean, finish + 1, start);
            let Some(between) = between else { continue };
            if control.search(slice(clean, finish + 1, start), 0).is_some() || !plain_blocks(clean, part.opening, begin, start) {
                continue;
            }
            let mut ok = true;
            for (a, b) in &between {
                if !harmless(strip(slice(clean, *a, *b)), &place, local, body, union)? {
                    ok = false;
                    break;
                }
            }
            if !ok {
                continue;
            }
            let statement = slice(source, start, stop);
            let spelled: Text = match statement.windows(other.len().max(1)).rposition(|w| w == &other[..]) {
                Some(at) if !other.is_empty() => statement[at..at + other.len()].to_vec(),
                _ if other.is_empty() => vec![],
                _ => other.clone(),
            };
            let mut text = slice(source, start, start + field.len()).to_vec();
            text.push(' ');
            text.push(op);
            text.extend(cs("= "));
            text.extend(spelled);
            text.push(';');
            out.push((start, stop, text));
            break;
        }
    }
    Some(out)
}

fn children(source: &[char], name: &[char], header: &[char]) -> R<Vec<Text>> {
    let s = sites(source, name, header)?;
    if s.is_empty() {
        return Some(vec![]);
    }
    let mut choices: Vec<Vec<Edit>> = vec![];
    if s.len() > 1 {
        choices.push(s.clone());
    }
    choices.extend(s.iter().map(|x| vec![x.clone()]));
    Some(choices.iter().take(LIMIT).map(|c| edit(source, c)).collect())
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let mut results: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    for t in children(source, name, header)? {
        if !seen.contains(&t) {
            seen.push(t.clone());
            results.push((FAMILY.into(), t));
        }
    }
    if let Some(opened) = unfence(source, name).filter(|o| !o.is_empty() && o != source) {
        if let Some(t) = children(&opened, name, header)?.into_iter().next() {
            if !seen.contains(&t) {
                results.push((UNFENCED.into(), t));
            }
        }
    }
    Some(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "copied_field_compound.variants" => {
            if a.len() < 2 || a.len() > 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = if a.len() == 3 { text(a[2]) } else { vec![] };
            Some(variants(&text(a[0]), &text(a[1]), &header).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
