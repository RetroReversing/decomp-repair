//! last_read_base_reassign.py: the last of several reads off one base pointer reassigns the base to its sum, the
//! earlier read held in a local. `variants(source, name)` answers `None` where Python raises (`tops[-1]` of a body
//! with no statement).
use super::arm_block_support::statements;
use super::csource::strip;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::close;
use super::wave3_m_util::{fullmatch, grp, span};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "last_read_base_reassign";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";
const INTEGERS: [&str; 19] = [
    "s32", "u32", "int", "signed int", "unsigned int", "unsigned", "signed", "long", "unsigned long", "s16", "u16", "s8", "u8", "short",
    "unsigned short", "char", "unsigned char", "s64", "u64",
];
const GROUPS: [&str; 5] = ["|", "^", "&", "+-", "*"];

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &str) -> String {
    st(&escape(&cs(t)))
}
fn words(t: &[char]) -> Vec<&[char]> {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect()
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn impure() -> Regex {
    re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|\b{IDENT}\s*\(|,"))
}

/// `_split(text)`: `(left, operator, right)`.
fn split(text: &[char]) -> Option<(Text, char, Text)> {
    let mut depth = 0i32;
    let mut found: Vec<(char, Vec<usize>)> = vec![];
    for (at, &c) in text.iter().enumerate() {
        if "([{".contains(c) {
            depth += 1;
        } else if ")]}".contains(c) {
            depth -= 1;
        } else if depth == 0 && "|^&+-*".contains(c) && 0 < at && at + 1 < text.len() && text[at - 1] == ' ' && text[at + 1] == ' ' {
            match found.iter_mut().find(|(k, _)| *k == c) {
                Some(e) => e.1.push(at),
                None => found.push((c, vec![at])),
            }
        }
    }
    for group in GROUPS {
        let marks: Vec<usize> = group.chars().flat_map(|c| found.iter().find(|(k, _)| *k == c).map(|e| e.1.clone()).unwrap_or_default()).collect();
        if let Some(&at) = marks.iter().max() {
            return Some((strip(&text[..at]).to_vec(), text[at], strip(&text[at + 1..]).to_vec()));
        }
    }
    None
}

fn return_end(clean: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i32;
    for at in start..clean.len() {
        let c = clean[at];
        if "([{".contains(c) {
            depth += 1;
        } else if ")]}".contains(c) {
            depth -= 1;
        } else if c == ';' && depth == 0 {
            return Some(at);
        }
    }
    None
}

fn returns_integer(clean: &[char], opening: usize, name: &[char]) -> bool {
    let head = sl(clean, 0, opening);
    let Some(hit) = re(&format!(r"((?:[\w]+\s+)*[\w]+)[\s*]+{}\s*\(", esc(&st(name)))).search(head, 0) else { return false };
    if head[hit[0].unwrap()..hit[1].unwrap()].contains(&'*') {
        return false;
    }
    let ws: Vec<String> = words(grp(head, &hit, 1).unwrap()).iter().map(|w| st(w)).filter(|w| w != "static" && w != "extern" && w != "inline").collect();
    INTEGERS.contains(&ws.join(" ").as_str())
}

fn leading(clean: &[char], part: &View) -> Option<usize> {
    let decl = cs(&format!(r"(?:(?:signed|unsigned|const|struct)\s+)*{IDENT}[\s*]+{IDENT}(?:\s*\[[^\]]*\])*\s*;"));
    let mut last = None;
    for (start, end) in statements(clean, part.opening as isize + 1, part.end as isize - 1)? {
        if fullmatch(&[&decl], 0, strip(sl(clean, start, end))).is_none() {
            break;
        }
        last = Some(end);
    }
    last
}

fn indent_at(source: &[char], at: usize) -> Text {
    let line = (0..at.min(source.len())).rev().find(|&i| source[i] == '\n').map_or(0, |p| p + 1);
    source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').cloned().collect()
}
fn find_nl(t: &[char], from: usize) -> usize {
    (from..t.len()).find(|&i| t[i] == '\n').map_or(0, |p| p + 1)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if strip(part.body()).is_empty() || !returns_integer(&part.clean, part.opening, name) {
        return Some(vec![]);
    }
    let clean = &part.clean;
    if sl(clean, part.opening, part.end).contains(&'#') {
        return Some(vec![]);
    }
    let lead = leading(clean, &part);
    let decl_at = match lead {
        Some(l) => find_nl(clean, l),
        None => find_nl(clean, part.opening),
    };
    let declared = sl(clean, 0, decl_at);
    let tops = statements(clean, part.opening as isize + 1, part.end as isize - 1)?;
    let mut fresh = "first".to_string();
    while re(&format!(r"\b{fresh}\b")).search(clean, 0).is_some() {
        fresh.push('_');
    }
    let region = sl(clean, part.opening, part.end);
    let loops = re(r"\b(?:for|while|do|goto)\b").search(region, 0).is_some();
    let sum_re = re(&format!(r"(?<![\w.>\]])\(\s*({IDENT})\s*\+(?!\+|=)"));
    let imp = impure();
    let mut out: Vec<(String, Text)> = vec![];
    for hit in re(r"\breturn\b").find_all(region) {
        let start = part.opening + hit[0].unwrap();
        let end = return_end(clean, start);
        let before = {
            let b = &clean[..start];
            &b[..b.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1)]
        };
        let Some(end) = end else { continue };
        if before.is_empty() || !";{}".contains(*before.last().unwrap()) {
            continue;
        }
        let Some((left, op, right)) = split(sl(clean, start + 6, end)) else { continue };
        let sums = sum_re.find_all(&right);
        if sums.len() != 1 {
            continue;
        }
        let base = st(grp(&right, &sums[0], 1).unwrap());
        let (s0, s1) = span(&sums[0], 0);
        let Some(stop) = close(&right, s0, '(', ')') else { continue };
        let addend: Text = words(sl(&right, s1, stop - 1)).join(&' ');
        let rest = cat(&[&right[..s0], &right[stop..]]);
        let b = esc(&base);
        if addend.is_empty()
            || imp.search(&addend, 0).is_some()
            || re(&format!(r"\b{b}\b")).search(&cat(&[&addend, &rest]), 0).is_some()
            || !left.contains(&'*')
            || imp.search(&left, 0).is_some()
        {
            continue;
        }
        if re(&format!(r"\w[\s*]+{b}\s*[;,)\[]")).search(declared, 0).is_none() {
            continue;
        }
        if re(&format!(r"(?<![\w.>\]])\(?\s*{b}\s*\+(?!\+|=)")).search(&cat(&[sl(clean, part.opening, start), &left]), 0).is_none() {
            continue;
        }
        let later = sl(clean, end, part.end);
        if tops.last()?.0 != start && (loops || re(&format!(r"\b{b}\b")).search(later, 0).is_some()) {
            continue;
        }
        let indent = indent_at(source, start);
        let replaced = cat(&[&right[..s0], &cs(&base), &right[stop..]]);
        let ind = st(&indent);
        let lines = cat(&[
            &cs(&format!("{fresh} = ")),
            &left,
            &cs(&format!(";\n{ind}{base} = {base} + ")),
            &addend,
            &cs(&format!(";\n{ind}return {fresh} {op} ")),
            &replaced,
            &cs(";"),
        ]);
        let mut di = indent_at(source, find_nl(clean, part.opening));
        if di.is_empty() {
            di = cs("    ");
        }
        let result = edit(source, &[(decl_at, decl_at, cat(&[&di, &cs(&format!("s32 {fresh};\n"))])), (start, end + 1, lines)]);
        if result != source && !out.iter().any(|(_, t)| *t == result) {
            out.push((FAMILY.to_string(), result));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "last_read_base_reassign.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}
