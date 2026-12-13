//! clamp_zero_idiom.py: m2c's branch-free clamp to zero, written as the compare the game had.
//! `variants(source, name, header='')` (`header` is unused by the Python too).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, span, Edit};
use super::{cs, escape, rx};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "clamp_zero_idiom";
const LIMIT: usize = 4;
const ID: &str = r"[A-Za-z_]\w*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    rx(&[&cs(&format!("(?:{p})\\Z"))], 0).match_at(t, 0)
}

/// `_flat(text)`: without whitespace and parentheses.
fn flat(text: &[char]) -> Text {
    text.iter().copied().filter(|&c| !py_isspace(c) && c != '(' && c != ')').collect()
}

/// `str.strip()`.
fn strip(t: &[char]) -> &[char] {
    super::pattern_repairs::lstrip(super::pattern_repairs::rstrip(t))
}

/// `' '.join(text.split())`.
fn squash(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `_declared(clean, body_start, name)`: the declared type of `name`, or `None`.
fn declared(clean: &[char], name: &[char]) -> Option<Text> {
    let p = re_m(&format!(
        r"(?:^|[;{{(,])\s*(?:register\s+)?((?:unsigned\s+|signed\s+)?{ID}(?:\s+{ID})?)\s+\**\s*{}\s*[;,)=\[]",
        st(&escape(name))
    ));
    for hit in finditer(&p, clean, 0, clean.len()) {
        let text = squash(group(clean, &hit, 1));
        if text != cs("return") && text != cs("else") {
            return Some(text);
        }
    }
    None
}

fn rfind_in(t: &[char], ch: char) -> Option<usize> {
    t.iter().rposition(|&c| c == ch)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (body_start, end) = (part.opening + 1, part.end);
    let function = slice(clean, part.opening, end);
    let statement = re(&format!(r"({ID})\s*=\s*([^;{{}}]+?)\s*;"));
    let mut sites: Vec<(usize, usize, Text, Option<(usize, usize)>)> = vec![];
    for hit in finditer(&statement, clean, body_start, end) {
        let Some(m) = fullmatch(&format!(r"({ID})&(?:\(s32\)|\(int\)|s32|int)~\1>>(?:0x1[fF]|31)"), &flat(group(clean, &hit, 2))) else { continue };
        let flat_rhs = flat(group(clean, &hit, 2));
        let (result, a) = (group(clean, &hit, 1).to_vec(), group(&flat_rhs, &m, 1).to_vec());
        let Some(kind) = declared(slice(clean, 0, end), &result) else { continue };
        let signed = fullmatch(r"(?:signed\s+)?(?:s8|s16|s32|s64|int|long|short|char)", &kind).is_some();
        let compare = if signed { format!("{} < 0", st(&result)) } else { format!("(s32) {} < 0", st(&result)) };
        let guard = cs(&format!("if ({compare}) {{ {} = 0; }}", st(&result)));
        if result == a {
            sites.push((hit[0].unwrap(), hit[1].unwrap(), guard, None));
            continue;
        }
        // the copy `a = EXPR;` right before, mentioned nowhere else in the function
        let before_all = slice(clean, body_start, hit[0].unwrap());
        let before = super::pattern_repairs::rstrip(before_all);
        if before.last() != Some(&';') {
            continue;
        }
        let semi = rfind_in(&before[..before.len() - 1], ';').map_or(-1, |i| i as isize);
        let brace_o = rfind_in(before, '{').map_or(-1, |i| i as isize);
        let brace_c = rfind_in(before, '}').map_or(-1, |i| i as isize);
        let last = semi.max(brace_o).max(brace_c);
        let piece = strip(&before[(last + 1) as usize..]).to_vec();
        let Some(prior) = fullmatch(&format!(r"({ID})\s*=\s*([^;{{}}]+?)\s*;"), &piece) else { continue };
        if group(&piece, &prior, 1) != a {
            continue;
        }
        let first = body_start + (last + 1) as usize;
        let ae = st(&escape(&a));
        let mentions = finditer(&re(&format!(r"(?<![\w.]){ae}\b")), function, 0, function.len()).len();
        let declaration = re_m(&format!(r"^[ \t]*(?:register[ \t]+)?[\w ]+?\b{ae}[ \t]*;[ \t]*\n")).search(function, 0);
        if mentions != 3 + declaration.is_some() as usize || re(&format!(r"(?&)\s*{ae}\b")).search(function, 0).is_some() {
            continue;
        }
        let mut start = first;
        while matches!(clean[start], ' ' | '\t' | '\n') {
            start += 1;
        }
        let mut child = result.clone();
        child.extend(cs(" = "));
        child.extend_from_slice(group(&piece, &prior, 2));
        child.extend([';', ' ']);
        child.extend_from_slice(&guard);
        let decl = declaration.map(|d| (part.opening + d[0].unwrap(), part.opening + d[1].unwrap()));
        sites.push((start, hit[1].unwrap(), child, decl));
    }
    if sites.is_empty() {
        return vec![];
    }
    sites.truncate(LIMIT);
    let mut groups: Vec<Vec<&(usize, usize, Text, Option<(usize, usize)>)>> = vec![];
    if sites.len() > 1 {
        groups.push(sites.iter().collect());
    }
    for s in &sites {
        groups.push(vec![s]);
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for g in groups {
        let mut edits: Vec<Edit> = vec![];
        for (start, stop, text, decl) in g {
            edits.push((*start, *stop, text.clone()));
            if let Some((a, b)) = decl {
                edits.push((*a, *b, vec![]));
            }
        }
        let item = (cs(FAMILY), edit(source, &edits));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    let _ = (span, slice_from);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "clamp_zero_idiom.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
