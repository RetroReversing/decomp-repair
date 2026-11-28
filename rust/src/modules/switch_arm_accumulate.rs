//! switch_arm_accumulate.py: `v = *p + K;` in every arm of a `switch` plus one `*p = v;` after it, written as `*p += K;`
//! in each arm. Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from, splice, Edit};
use super::wave3_m_util::{find_ch, grp, rfind_ch, strip};
use super::{cs, escape};
use crate::pyre::DOTALL;

type Text = Vec<char>;
const FAMILY: &str = "switch_arm_accumulate";
const IDENT: &str = r"[A-Za-z_]\w*";

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `_added(expression, pointer)`: `(operator, K)` when `expression` is the old `*pointer` plus or minus K.
fn added(expression: &[char], pointer: &[char]) -> Option<(Text, Text)> {
    let text = strip(expression);
    let p: String = escape(pointer).iter().collect();
    let own = format!(r"\*\s*{p}\b(?!\s*[\[(.]|\s*->)");
    let effect = re(&format!(r"\b(?!sizeof\b){IDENT}\s*\(|\+\+|--|(?<![=!<>])=(?!=)"));
    for first in [true, false] {
        let pattern = if first { format!(r"(?:{own}\s*([+-])\s*(.+))\Z") } else { format!(r"(?:(.+?)\s*(\+)\s*{own})\Z") };
        let regex = super::rx(&[&cs(&pattern)], DOTALL);
        let Some(hit) = regex.match_at(text, 0) else { continue };
        let (sign, other) = if first { (grp(text, &hit, 1).unwrap(), grp(text, &hit, 2).unwrap()) } else { (grp(text, &hit, 2).unwrap(), grp(text, &hit, 1).unwrap()) };
        let other = strip(other);
        let (mut flat, mut depth): (Text, isize) = (vec![], 0);
        let swapped: Text = {
            let mut o = vec![];
            let mut i = 0;
            while i < other.len() {
                if other[i] == '-' && i + 1 < other.len() && other[i + 1] == '>' {
                    o.push('.');
                    i += 2;
                } else {
                    o.push(other[i]);
                    i += 1;
                }
            }
            o
        };
        for &ch in &swapped {
            if ch == '(' || ch == '[' {
                depth += 1;
            }
            if depth == 0 {
                flat.push(ch);
            }
            if ch == ')' || ch == ']' {
                depth -= 1;
            }
            if depth == 0 && (ch == ')' || ch == ']') {
                flat.push(')');
            }
        }
        if re(r"[\w)]\s*(?:[+\-<>&|^?,]|[=!]=)").search(&flat, 0).is_some()
            || effect.search(other, 0).is_some()
            || re(&format!(r"(?<![\w.>]){p}\b")).search(other, 0).is_some()
        {
            continue;
        }
        return Some((sign.to_vec(), other.to_vec()));
    }
    None
}

type Arm = (Text, (usize, usize), (usize, usize));

/// `_arms(clean, brace, stop)`: the `v = E; break;` spans of the switch's arms, `None` unless every arm ends that way
/// or leaves by `goto`/`return`.
fn arms(clean: &[char], brace: usize, stop: usize) -> Option<Vec<Arm>> {
    let (mut found, mut floor, mut depth, mut at): (Vec<Arm>, usize, isize, usize) = (vec![], brace + 1, 0, brace + 1);
    let leave = re(r"\b(?:break|return\b[^;{}]*|goto\s+\w+)\s*;");
    let assign = re(&format!(r"(?:^|[;:{{}}])\s*(({IDENT})\s*=(?!=)\s*([^;{{}}]+);)\s*$"));
    while at < stop {
        if clean[at] == '{' {
            depth += 1;
        }
        if clean[at] == '}' {
            depth -= 1;
        }
        let hit = if depth == 0 { leave.match_at(clean, at) } else { None };
        if let Some(h) = hit {
            if !is_word(clean[at - 1]) {
                if clean[at..].starts_with(&cs("break")) {
                    let region = slice(clean, floor, at);
                    let a = assign.search(region, 0)?;
                    found.push((region[a[4]?..a[5]?].to_vec(), (floor + a[2]?, floor + a[3]?), (floor + a[6]?, floor + a[7]?)));
                }
                floor = h[1].unwrap();
                at = floor;
                continue;
            }
        }
        at += 1;
    }
    if depth == 0 && strip(slice(clean, floor, stop)).is_empty() { Some(found) } else { None }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', start, end) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__)\b|(?m:^[ \t]*#)").search(slice(&clean, opening, end), 0).is_some() {
        return vec![];
    }
    let region = slice(&clean, opening, end);
    let default = re(r"\bdefault\s*:");
    let store_re = re(&format!(r"\s*\*\s*({IDENT})\s*=\s*({IDENT})\s*;[ \t]*\n?"));
    for head in finditer(&re(r"\bswitch\s*\("), region, 0, region.len()) {
        let Some(paren) = close(&clean, opening + head[1].unwrap() - 1, '(', ')').filter(|&p| p != 0) else { continue };
        let brace = find_ch(&clean, '{', paren, clean.len());
        let stop = match brace {
            Some(b) if strip(slice(&clean, paren, b)).is_empty() => close(&clean, b, '{', '}'),
            _ => None,
        };
        let (Some(brace), Some(stop)) = (brace, stop.filter(|&s| s != 0)) else { continue };
        if default.search(slice(&clean, brace, stop), 0).is_none() {
            continue;
        }
        let Some(store) = store_re.match_at(&clean, stop) else { continue };
        let Some(arm_list) = arms(&clean, brace, stop - 1) else { continue };
        let (pointer, value) = (grp(&clean, &store, 1).unwrap().to_vec(), grp(&clean, &store, 2).unwrap().to_vec());
        if arm_list.len() < 2 || arm_list.iter().any(|a| a.0 != value) {
            continue;
        }
        let (p, v): (String, String) = (escape(&pointer).iter().collect(), escape(&value).iter().collect());
        let Some(kind) = re_m(&format!(r"(?:^|[;{{])[ \t]*({IDENT})\s+{v}\s*;")).search(region, 0) else { continue };
        let kind: String = grp(region, &kind, 1).unwrap().iter().collect();
        if re(&format!(r"(?<![\w]){kind}\s*\*\s*{p}\b")).search(slice(&clean, start, end), 0).is_none() {
            continue;
        }
        if re(&format!(r"(?<![\w.>]){v}\b")).find_all(region).len() != arm_list.len() + 2 {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        let mut ok = true;
        for (_, (first, last), (e_start, e_end)) in &arm_list {
            match added(slice(source, *e_start, *e_end), &pointer) {
                None => {
                    ok = false;
                    break;
                }
                Some((op, k)) => {
                    let mut t = cs("*");
                    t.extend_from_slice(&pointer);
                    t.push(' ');
                    t.extend_from_slice(&op);
                    t.extend_from_slice(&cs("= "));
                    t.extend_from_slice(&k);
                    t.push(';');
                    edits.push((*first, *last, t));
                }
            }
        }
        if !ok {
            continue;
        }
        let tail = store[1].unwrap();
        let line = rfind_ch(&clean, '\n', 0, stop).map_or(0, |p| p + 1);
        let seg = slice(&clean, stop, tail);
        let lead = seg.len() - super::pattern_repairs::lstrip(seg).len();
        let at = stop + lead;
        let at_line = rfind_ch(&clean, '\n', 0, at).map_or(0, |p| p + 1);
        if at_line > line && strip(slice(&clean, at_line, at)).is_empty() {
            edits.push((at_line, tail, vec![]));
        } else {
            edits.push((at, tail, vec![]));
        }
        edits.sort();
        edits.reverse();
        let _ = slice_from;
        return vec![(cs(FAMILY), splice(source.to_vec(), &edits))];
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_arm_accumulate.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
