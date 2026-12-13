//! halfword_countdown_shapes.py: a halfword countdown timer and its guarded loop, as the game wrote them where m2c wrote word arithmetic.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

const FAMILY: &str = "halfword_countdown_combo";
const SUCCESSOR: &str = "unsigned_successor_compare";
const COUNTER: &str = "masked_halfword_counter";
const COUNTDOWN: &str = "field_countdown_compound";
const SIGNED_ENTRY: &str = "signed_entry_halfword_counter";

const ID: &str = r"[A-Za-z_]\w*";
const UNSIGNED: &str = r"(?:u32|unsigned(?:\s+int)?)";
const WORD: &str = r"(?:s32|int|u32|unsigned(?:\s+int)?|signed(?:\s+int)?)";
const HALF: &str = r"(?:s16|short|signed\s+short)";
const SIGNED: &str = r"(?:s32|int|signed(?:\s+int)?)";

type Body = (usize, usize);

fn re(s: &str, flags: u32) -> Regex { rx(&[&cs(s)], flags) }
fn has(t: &[char], pat: &str) -> bool { re(pat, 0).search(t, 0).is_some() }
fn s_of(t: &[char]) -> String { t.iter().collect() }
fn at(t: &[char], a: usize, b: usize) -> &[char] { &t[a.min(t.len())..b.min(t.len()).max(a.min(t.len()))] }

/// `_python_close(clean, start, left, right)`: index past the bracket that closes the one at `start` (`start` may be any index: depth 0 returns at once).
fn close_at(clean: &[char], start: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for pos in start..clean.len() {
        depth += (clean[pos] == left) as i64 - (clean[pos] == right) as i64;
        if depth == 0 { return Some(pos + 1); }
    }
    None
}

fn successor(source: &[char], body: Body) -> Option<Vec<char>> {
    let clean = blank(source);
    let pat = format!(r"\(\s*(?P<e>\(\s*\(\s*{UNSIGNED}\s*\)\s*{ID}\s*\)|\(\s*{UNSIGNED}\s*\)\s*{ID})\s*\+\s*1\s*\)\s*(?P<op><=|>)(?!=)");
    let hits = finditer(&re(&pat, 0), &clean, body.0, body.1);
    if hits.is_empty() { return None; }
    let mut out = source.to_vec();
    for hit in hits.iter().rev() {
        let op = if grp(&clean, hit, 2).unwrap() == &cs("<=")[..] { "<" } else { ">=" };
        let (hs, he) = span(hit, 0);
        let (es, ee) = span(hit, 1);
        out = join(&[&out[..hs], &source[es..ee], &cs(" "), &cs(op), &out[he..]]);
    }
    Some(out)
}

fn counter(source: &[char], body: Body) -> Option<Vec<char>> {
    let clean = blank(source);
    let text = at(&clean, body.0, body.1);
    let decl = re(&format!(r"(?m)^(?P<ind>[ \t]*)(?P<type>{WORD})\s+(?P<name>{ID})\s*;[ \t]*$"), 0);
    let mut edits: Vec<(usize, usize)> = vec![];
    for d in decl.find_all(text) {
        let name = s_of(grp(text, &d, 3).unwrap());
        let (ds, de) = span(&d, 0);
        let rest = join(&[&text[..ds], &vec![' '; de - ds], &text[de..]]);
        let read = re(&format!(r"(?<![\w.>]){name}\s*&\s*0x[fF]{{4}}\b"), 0);
        if read.find_all(&rest).is_empty() { continue; }
        let left = sub(&read, &[], &rest, 0);
        let left = sub(&re(&format!(r"(?<![\w.>]){name}\s*(?:=\s*\d+|\+=\s*1|=\s*{name}\s*\+\s*1|\+\+)\s*;"), 0), &[], &left, 0);
        let left = sub(&re(&format!(r"\+\+\s*{name}\s*;"), 0), &[], &left, 0);
        if has(&left, &format!(r"(?<![\w.>]){name}\b")) { continue; }
        if !has(&rest, &format!(r"(?<![\w.>]){name}\s*(?:\+=\s*1|=\s*{name}\s*\+\s*1|\+\+)|\+\+\s*{name}")) { continue; }
        edits.push((body.0 + span(&d, 2).0, body.0 + span(&d, 2).1));
    }
    if edits.is_empty() { return None; }
    let mut out = source.to_vec();
    for &(a, b) in edits.iter().rev() { out = join(&[&out[..a], &cs("u16"), &out[b..]]); }
    Some(out)
}

fn strip_decls(text: &[char], name: &[char]) -> Vec<char> {
    sub(&rx(&[&cs(r"^[ \t]*[A-Za-z_][\w ]*?\b"), &escape(name), &cs(r"\s*;[ \t]*$")], MULTILINE), &[], text, 0)
}

fn match_field(clean: &[char], cursor: usize, field: &[char]) -> Option<usize> {
    let wanted: Vec<char> = field.iter().copied().filter(|&c| !py_isspace(c)).collect();
    let (mut got, mut pos) = (vec![], cursor);
    while pos < clean.len() && got.len() < wanted.len() {
        if !py_isspace(clean[pos]) { got.push(clean[pos]); }
        pos += 1;
    }
    if got == wanted { Some(pos) } else { None }
}

/// `_countdown`. `Err`: a Python exception (`_close` on a missing paren).
fn countdown(source: &[char], body: Body) -> Option<Vec<char>> {
    let clean = blank(source);
    let load_re = re(&format!(r"(?m)^(?P<ind>[ \t]*)(?P<t>{ID})\s*=\s*(?=\*\s*\(\(\s*{HALF}\s*\*\))"), 0);
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    for load in finditer(&load_re, &clean, 0, body.1) {
        let (ls, start) = span(&load, 0);
        if ls < body.0 { continue; }
        let star = find_ch(&clean, '*', start, clean.len()).unwrap();
        let paren = find_ch(&clean, '(', star + 1, clean.len()).unwrap();
        let Some(end) = close_at(&clean, paren, '(', ')') else { continue };
        let field = strip(&source[start..end]).to_vec();
        let t = s_of(grp(&clean, &load, 2).unwrap());
        let operand = format!(r"(?:\(\s*\(\s*{HALF}\s*\)\s*{t}\s*\)|\(\s*{HALF}\s*\)\s*{t}|{t})");
        let Some(guard) = re(&format!(r"\s*;\s*if\s*\(\s*{operand}\s*>\s*0\s*\)\s*\{{\s*"), 0).match_at(&clean, end) else { continue };
        let Some(step) = re(&format!(r"(?P<u>{ID})\s*=\s*{t}\s*-\s*1\s*;\s*"), 0).match_at(&clean, guard[1].unwrap()) else { continue };
        let u = s_of(grp(&clean, &step, 1).unwrap());
        let Some(stored) = match_field(&clean, step[1].unwrap(), &field) else { continue };
        let Some(value) = re(&format!(r"\s*=\s*(?:\(\s*{WORD}\s*\)\s*)?{u}\s*;\s*"), 0).match_at(&clean, stored) else { continue };
        let Some(test) = re(&format!(r"if\s*\(\s*\(\s*{u}\s*<<\s*0x10\s*\)\s*==\s*0\s*\)"), 0).match_at(&clean, value[1].unwrap()) else { continue };
        let tend = test[1].unwrap();
        let outside = join(&[at(&clean, body.0, ls), &vec![' '; tend - ls], at(&clean, tend, body.1)]);
        if [&t, &u].iter().any(|n| has(&strip_decls(&outside, &cs(n)), &format!(r"(?<![\w.>]){n}\b"))) { continue; }
        let pad = grp(&clean, &load, 1).unwrap().to_vec();
        let nl = cs("\n");
        let text = join(&[&pad, &cs("if ("), &field, &cs(" > 0)"), &nl, &pad, &cs("{"), &nl, &pad, &cs("  "), &field, &cs(" -= 1;"), &nl,
                          &pad, &cs("  if ("), &field, &cs(" == 0)")]);
        edits.push((ls, tend, text));
    }
    if edits.is_empty() { return None; }
    let mut out = source.to_vec();
    for (a, b, text) in edits.iter().rev() { out = join(&[&out[..*a], text, &out[*b..]]); }
    Some(out)
}

fn signed_entry(source: &[char], body: Body) -> Option<Vec<char>> {
    let clean = blank(source);
    let (start, end) = body;
    let entry = re(&format!(
        r"\bif\s*\(\s*(?P<timer>{ID})\s*==\s*0\s*\)\s*\{{[^{{}}]*?\b(?P<index>{ID})\s*=\s*0\s*;\s*(?P<bound>{ID})\s*=\s*&\s*(?P<global>{ID})\s*;\s*if\s*\(\s*(?P<guard>\(\s*\(\s*{UNSIGNED}\s*\)\s*(?P=timer)\s*\)\s*<\s*\(\s*\(\s*{UNSIGNED}\s*\)\s*\(\s*\*\s*(?P=bound)\s*\)\s*\))\s*\)\s*\{{"), 0);
    let call = re(&format!(r"\bif\s*\(\s*(?P<local>{ID})\s*\)\s*\{{\s*(?P<call>{ID})\s*\(\s*\)\s*;\s*\}}\s*else\s*\{{\s*(?P=call)\s*\(\s*\)\s*;\s*\}}"), 0);
    for hit in finditer(&entry, &clean, start, end) {
        let g = |n: usize| s_of(grp(&clean, &hit, n).unwrap());
        let (timer, index, bound, symbol) = (g(1), g(2), g(3), g(4));
        let (hs, he) = span(&hit, 0);
        let before = at(&clean, start, hs);
        let Some(decl) = re(&format!(r"(?m)^[ \t]*(?P<type>{SIGNED})\s+{index}\s*;"), 0).search(before, 0) else { continue };
        if !has(before, &format!(r"(?m)^[ \t]*{SIGNED}\s+{timer}\s*;")) || !has(before, &format!(r"(?m)^[ \t]*{SIGNED}\s*\*\s*{bound}\s*;")) { continue; }
        if !has(at(&clean, 0, start), &format!(r"(?m)^[ \t]*(?:extern\s+)?{SIGNED}\s+{symbol}\s*;")) { continue; }
        let prefix = at(&clean, span(&hit, 1).1, span(&hit, 5).0);
        if has(prefix, &format!(r"\b{timer}\b")) || has(at(&clean, start, end), &format!(r"(?&)\s*{timer}\b")) { continue; }
        let Some(loop_end) = close_at(&clean, he - 1, '{', '}') else { continue };
        if loop_end == 0 || !has(at(&clean, he, loop_end), &format!(r"\bwhile\s*\(\s*\(\s*{index}\s*&\s*0x[fF]{{4}}\s*\)\s*<")) { continue; }
        let rest = at(&clean, start + decl[1].unwrap(), end);
        let masked = sub(&re(&format!(r"\b{index}\s*&\s*0x(?:[fF]{{4}}|[fF]{{2}})\b"), 0), &[], rest, 0);
        let writes = sub(&re(&format!(r"\b{index}\s*(?:=\s*0|\+\+|\+=\s*1)\s*;"), 0), &[], &masked, 0);
        if has(&writes, &format!(r"\b{index}\b")) { continue; }
        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![
            (start + span(&decl, 1).0, start + span(&decl, 1).1, cs("u16")),
            (span(&hit, 5).0, span(&hit, 5).1, cs(&format!("{timer} < *{bound}"))),
        ];
        for d in finditer(&call, &clean, start, hs) {
            if grp(&clean, &d, 1).unwrap() == &cs(&timer)[..] {
                edits.push((span(&d, 0).0, span(&d, 0).1, join(&[grp(&clean, &d, 2).unwrap(), &cs("();")])));
            }
        }
        edits.sort();
        let mut out = source.to_vec();
        for (a, b, r) in edits.iter().rev() { out = join(&[&out[..*a], r, &out[*b..]]); }
        return Some(out);
    }
    None
}

type Edit = fn(&[char], Body) -> Option<Vec<char>>;

/// `variants(source, name, arch=None)`. `None`: Python raises (the function vanished after an edit).
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    if let Some(a) = arch { if a != &cs("mips")[..] { return Some(vec![]); } }
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return Some(vec![]) };
    let Some(end) = close_at(&clean, opening, '{', '}') else { return Some(vec![]) };
    let body = (opening, end);
    let mut result: Vec<(Vec<char>, Vec<char>)> = vec![];
    if let Some(se) = signed_entry(source, body).filter(|t| !t.is_empty()) { result.push((cs(SIGNED_ENTRY), se)); }
    let mut applied: Vec<Edit> = vec![];
    for (family, edit) in [(SUCCESSOR, successor as Edit), (COUNTER, counter as Edit), (COUNTDOWN, countdown as Edit)] {
        if let Some(text) = edit(source, body) {
            if !text.is_empty() && text != source { result.push((cs(family), text)); applied.push(edit); }
        }
    }
    if applied.len() > 1 {
        let mut text = source.to_vec();
        for edit in applied {
            let clean = blank(&text);
            let f = find(&text, name)?;
            let opening = find_ch(&clean, '{', f.0, f.1)?;
            let end = close_at(&clean, opening, '{', '}')?;
            if let Some(t) = edit(&text, (opening, end)).filter(|t| !t.is_empty()) { text = t; }
        }
        result.push((cs(FAMILY), text));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "halfword_countdown_shapes.variants" => {
            let arch = if a.get(2).map_or(true, |x| *x == "none") { None } else { Some(text(a[2])) };
            Some(variants(&text(a[0]), &text(a[1]), arch.as_deref()).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
