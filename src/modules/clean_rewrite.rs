//! clean_rewrite.py: a saved best rebuilt as the C a person would restart from (gotos structured, scaffolding gone).
//! Public: [`structure`], [`plain`], [`scaffold`], [`spelling`], [`levels`], [`clean`], [`variants`]. `Err(())` (answered `ni`)
//! only where the Python raises past its own `except` (a `close` that fails inside `_guarded_do` or `_field_views` is caught by
//! `levels`, so that level is skipped exactly as the Python skips it) or where `scaffold_strip.strip` hands back, or where the
//! order of a Python `set` could change `_phase_names`.
use super::csource::{blank, find, sub, sub_with};
use super::identical_arm_collapse_repairs as arms;
use super::pattern_repairs::{close, finditer, negate, re, re_m, slice};
use super::scaffold_strip;
use super::wave3_m_util::{fullmatch, rstrip, strip};
use super::{cs, escape};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "clean_rewrite";
const STRUCTURE: &str = "clean_rewrite_structure";
const SCAFFOLD: &str = "clean_rewrite_scaffold";
const ROUNDS: usize = 64;
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPES: &str = r"(?:const\s+|volatile\s+|register\s+|static\s+|unsigned\s+|signed\s+)*(?:[su](?:8|16|32|64)|f32|f64|int|char|short|long|float|double|void|struct\s+\w+|union\s+\w+)\b";
const NARROW: &str = r"\b(?:[su](?:8|16)|char|short|f32|f64|float|double)\b";

/// `Raise`: the Python raises an exception there (caught by `levels`/`plain`'s own handlers). `Ni`: keep the Python.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fail {
    Raise,
    Ni,
}
type R<T> = Result<T, Fail>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn gr<'a>(t: &'a [char], m: &Caps, k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    slice(t, a, b)
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn lstrip_blank(t: &[char]) -> &[char] {
    let n = t.iter().position(|&c| c != ' ' && c != '\t').unwrap_or(t.len());
    &t[n..]
}
fn strip_nl(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| c != '\n').unwrap_or(t.len());
    let b = t.iter().rposition(|&c| c != '\n').map_or(a, |p| p + 1);
    &t[a..b.max(a)]
}
fn squeeze_split(t: &[char]) -> Vec<&[char]> {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect()
}
fn rfind_nl(t: &[char], end: usize) -> usize {
    t[..end.min(t.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

/// `_body(source, name)`: `(clean, opening brace, closing brace)`.
fn body_of(source: &[char], name: &[char]) -> Option<(Text, usize, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let head = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*\{{", e(name))).search(sl(&clean, span.0, span.1), 0)?;
    let opening = span.0 + head[1].unwrap() - 1;
    let end = close(&clean, opening, '{', '}').filter(|&c| c != 0)?;
    Some((clean, opening, end - 1))
}

fn balanced(clean: &[char], start: usize, end: usize) -> bool {
    let mut depth = 0i64;
    for &c in sl(clean, start, end) {
        if c == '{' || c == '(' {
            depth += 1;
        } else if c == '}' || c == ')' {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        }
    }
    depth == 0
}

fn loose_exit(clean: &[char], start: usize, end: usize) -> bool {
    let loops = re(r"\b(?:for|while|do|switch)\b");
    for hit in re(r"\b(?:break|continue)\b").find_all(sl(clean, start, end)) {
        let position = start + hit[0].unwrap();
        let mut owned = false;
        for lp in loops.find_all(sl(clean, start, position)) {
            let at = start + lp[0].unwrap();
            let Some(brace) = clean[at..position.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + at) else { continue };
            if close(clean, brace, '{', '}').filter(|&c| c != 0).is_some_and(|s| s > position) {
                owned = true;
                break;
            }
        }
        if !owned {
            return true;
        }
    }
    false
}

fn goto_positions(clean: &[char], label: &[char]) -> Vec<usize> {
    re(&format!(r"\bgoto\s+{}\s*;", e(label))).find_all(clean).iter().map(|m| m[0].unwrap()).collect()
}
fn goto_count(clean: &[char], label: &[char]) -> usize {
    goto_positions(clean, label).len()
}

/// `_cond_goto(clean, at, label=None)`: `(end, (condition start, end), label)`.
fn cond_goto(clean: &[char], at: usize, label: Option<&[char]>) -> Option<(usize, (usize, usize), Text)> {
    let head = re(r"if\s*\(").match_at(clean, at)?;
    let paren = head[1].unwrap() - 1;
    let stop = close(clean, paren, '(', ')').filter(|&c| c != 0)?;
    let jump = re(&format!(r"\s*(\{{\s*)?goto\s+({IDENT})\s*;")).match_at(clean, stop)?;
    let lab = clean[jump[4].unwrap()..jump[5].unwrap()].to_vec();
    if label.is_some_and(|l| lab != l) {
        return None;
    }
    let mut end = jump[1].unwrap();
    if jump[2].is_some() {
        let brace = re(r"\s*\}").match_at(clean, end)?;
        end = brace[1].unwrap();
    }
    Some((end, (paren + 1, stop - 1), lab))
}

fn statement_start(clean: &[char], at: usize) -> bool {
    let before = rstrip(&clean[..at]);
    match before.last() {
        None => true,
        Some(&c) => matches!(c, ';' | '{' | '}') || (c == ':' && !before.ends_with(&cs("::"))),
    }
}

fn indent_at(text: &[char], at: usize) -> Text {
    let line = rfind_nl(text, at);
    text[line..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()
}

fn not_(condition: &[char]) -> Text {
    let c = strip(condition).to_vec();
    if let Some(f) = negate(&c) {
        if !f.is_empty() {
            return f;
        }
    }
    if let Some(inner) = fullmatch(&[&cs(r"!\s*\((.*)\)")], DOTALL, &c) {
        let t = gr(&c, &inner, 1);
        if balanced(t, 0, t.len()) {
            return strip(t).to_vec();
        }
    }
    let mut out = cs("!(");
    out.extend_from_slice(&c);
    out.push(')');
    out
}

fn entered(clean: &[char], start: usize, stop: usize) -> bool {
    let region = sl(clean, start, stop);
    if has(r"\b(?:case\b[^;:]*|default\s*):", region) {
        return true;
    }
    for label in re(&format!(r"(?<![\w.>?:])({IDENT})\s*:(?!:)")).find_all(region) {
        let lab = gr(region, &label, 1);
        if goto_positions(clean, lab).iter().any(|&j| !(start <= j && j < stop)) {
            return true;
        }
    }
    false
}

fn declaration(t: &[char]) -> bool {
    re_m(&format!(r"^[ \t]*{TYPES}[\s*]*{IDENT}\s*[=;\[,]")).search(t, 0).is_some()
}

fn shift(text: &[char], by: &str) -> Text {
    let lines: Vec<Text> = text
        .split(|&c| c == '\n')
        .map(|l| if strip(l).is_empty() { l.to_vec() } else { cat(&[&cs(by), l]) })
        .collect();
    lines.join(&'\n')
}

fn back_loop(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Text> {
    let label_re = re(&format!(r"(?<![\w.>?:])({IDENT})\s*:(?!:)"));
    let region = sl(clean, 0, end);
    for label in label_re.find_all(region) {
        let lab = gr(region, &label, 1);
        let ls = label[0].unwrap();
        if ls <= opening || lab == cs("default") || lab == cs("case") || goto_count(clean, lab) != 1 {
            continue;
        }
        let before = rstrip(&clean[..ls]);
        if before.last().is_some_and(|c| !matches!(c, ';' | '{' | '}')) {
            continue;
        }
        let body = label[1].unwrap();
        for jump in re(r"\bif\s*\(").find_all(sl(clean, body, end)) {
            let at = body + jump[0].unwrap();
            let Some((stop, (c0, c1), _)) = cond_goto(clean, at, Some(lab)) else { continue };
            if !statement_start(clean, at) || !balanced(clean, body, at) || loose_exit(clean, body, at) || declaration(sl(clean, body, at)) || entered(clean, body, at) {
                break;
            }
            if strip(sl(clean, body, at)).is_empty() {
                break;
            }
            let inner: Text = rstrip(strip_nl(sl(source, body, at))).to_vec();
            let indent: Text = if inner.contains(&'\n') { inner.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect() } else { indent_at(source, at) };
            let line = rfind_nl(source, ls);
            let head = if strip(sl(source, line, ls)).is_empty() { line } else { ls };
            let lead: Text = if head == line { indent.clone() } else { vec![] };
            return Some(cat(&[
                &source[..head],
                &lead,
                &cs("do\n"),
                &indent,
                &cs("{\n"),
                &shift(&inner, "  "),
                &cs("\n"),
                &indent,
                &cs("} while ("),
                strip(sl(source, c0, c1)),
                &cs(");"),
                &source[stop..],
            ]));
        }
    }
    None
}

fn forward_skip(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Text> {
    for jump in re(r"\bif\s*\(").find_all(sl(clean, opening, end)) {
        let at = opening + jump[0].unwrap();
        let Some((stop, (c0, c1), label)) = cond_goto(clean, at, None) else { continue };
        if goto_count(clean, &label) != 1 || !statement_start(clean, at) {
            continue;
        }
        let target = re(&format!(r"(?<![\w.>?:]){}\s*:(?!:)", e(&label))).search(&clean[..end.min(clean.len())], stop);
        let Some(target) = target else { continue };
        let (ts, te) = (target[0].unwrap(), target[1].unwrap());
        if !balanced(clean, stop, ts) || declaration(sl(clean, stop, ts)) || entered(clean, stop, ts) {
            continue;
        }
        if strip(sl(clean, stop, ts)).is_empty() {
            return Some(cat(&[&source[..at], &source[te..]]));
        }
        let indent = indent_at(source, at);
        let inner: Text = rstrip(strip_nl(sl(source, stop, ts))).to_vec();
        let shifted = if !inner.contains(&'\n') { shift(lstrip_blank(&inner), "  ") } else { shift(&inner, "  ") };
        return Some(cat(&[
            &source[..at],
            &cs("if ("),
            &not_(sl(source, c0, c1)),
            &cs(")\n"),
            &indent,
            &cs("{\n"),
            &shifted,
            &cs("\n"),
            &indent,
            &cs("}\n"),
            &indent,
            lstrip_blank(&source[te..]),
        ]));
    }
    None
}

fn guarded_do(source: &[char], clean: &[char], opening: usize, end: usize) -> R<Option<Text>> {
    for hit in re(r"\bif\s*\(").find_all(sl(clean, opening, end)) {
        let at = opening + hit[0].unwrap();
        let paren = at + clean[at..].iter().position(|&c| c == '(').ok_or(Fail::Raise)?;
        let stop = close(clean, paren, '(', ')').filter(|&c| c != 0).ok_or(Fail::Raise)?;
        let cond_text = sl(clean, paren + 1, stop - 1);
        let condition: Text = cond_text.iter().copied().filter(|&c| !py_isspace(c)).collect();
        if has(r"\+\+|--|[^=!<>]=[^=]|\w\s*\(", cond_text) {
            continue;
        }
        let Some(shape) = re(r"\s*\{\s*do\s*\{").match_at(clean, stop) else { continue };
        let outer = stop + clean[stop..].iter().position(|&c| c == '{').ok_or(Fail::Raise)?;
        let inner = shape[1].unwrap() - 1;
        let inner_end = close(clean, inner, '{', '}').filter(|&c| c != 0).ok_or(Fail::Raise)?;
        let tail_re = crate::modules::rx(&[&cs(r"\s*while\s*\((.*?)\)\s*;\s*\}")], DOTALL);
        let Some(tail) = tail_re.match_at(clean, inner_end) else { continue };
        let t1: Text = gr(clean, &tail, 1).iter().copied().filter(|&c| !py_isspace(c)).collect();
        let tend = tail[1].unwrap();
        if t1 != condition || close(clean, outer, '{', '}') != Some(tend) {
            continue;
        }
        let word: Vec<&[char]> = squeeze_split(sl(clean, tend, tend + 6));
        if !balanced(clean, inner_end, tend - 1) || word.iter().any(|w| **w == ['e', 'l', 's', 'e']) {
            continue;
        }
        if re(r"\s*else\b").match_at(&clean[tend..], 0).is_some() {
            continue;
        }
        let indent = indent_at(source, at);
        let body = strip_nl(sl(source, inner + 1, inner_end - 1));
        return Ok(Some(cat(&[&source[..at], &cs("while ("), strip(sl(source, paren + 1, stop - 1)), &cs(")\n"), &indent, &cs("{\n"), body, &cs("\n"), &indent, &cs("}"), &source[tend..]])));
    }
    Ok(None)
}

fn dead_labels(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Text> {
    let r = re(&format!(r"\bgoto\s+({IDENT})\s*;\s*\1\s*:(?!:)"));
    if let Some(hit) = r.search(&clean[..end.min(clean.len())], opening) {
        if statement_start(clean, hit[0].unwrap()) {
            return if goto_count(clean, gr(clean, &hit, 1)) == 1 { Some(cat(&[&source[..hit[0].unwrap()], &source[hit[1].unwrap()..]])) } else { None };
        }
    }
    let region = sl(clean, 0, end);
    for label in re_m(&format!(r"^[ \t]*({IDENT})\s*:(?!:)[ \t]*\n?")).find_all(region) {
        let lab = gr(region, &label, 1);
        if label[0].unwrap() <= opening || lab == cs("default") || lab == cs("case") || has(&format!(r"\bgoto\s+{}\b", st(lab)), clean) {
            continue;
        }
        let after = super::wave3_m_util::lstrip(&clean[label[1].unwrap()..]);
        if after.first() == Some(&'}') {
            continue;
        }
        return Some(cat(&[&source[..label[0].unwrap()], &source[label[1].unwrap()..]]));
    }
    None
}

/// `_constructs(clean, opening, end)`: `(keyword start, body brace, extent end)`.
fn constructs(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    for hit in re(r"\b(for|while|do|switch)\b").find_all(sl(clean, opening, end)) {
        let at = opening + hit[0].unwrap();
        let word = st(&clean[opening + hit[2].unwrap()..opening + hit[3].unwrap()]);
        if word == "do" {
            let Some(b) = re(r"do\s*\{").match_at(clean, at) else { continue };
            let brace = b[1].unwrap() - 1;
            let stop = close(clean, brace, '{', '}').filter(|&c| c != 0);
            let tail = re(r"\s*while\s*\(").match_at(clean, stop.unwrap_or(0));
            let (Some(_), Some(tail)) = (stop, tail) else { continue };
            let paren_end = close(clean, tail[1].unwrap() - 1, '(', ')').filter(|&c| c != 0);
            let Some(semi) = re(r"\s*;").match_at(clean, paren_end.unwrap_or(0)) else { continue };
            out.push((at, brace, semi[1].unwrap()));
            continue;
        }
        let Some(paren) = re(&format!(r"{word}\s*\(")).match_at(clean, at) else { continue };
        let stop = close(clean, paren[1].unwrap() - 1, '(', ')').filter(|&c| c != 0);
        let Some(b) = re(r"\s*\{").match_at(clean, stop.unwrap_or(0)) else { continue };
        let brace = b[1].unwrap() - 1;
        if let Some(body_end) = close(clean, brace, '{', '}').filter(|&c| c != 0) {
            out.push((at, brace, body_end));
        }
    }
    out
}

fn innermost(cs_: &[(usize, usize, usize)], position: usize) -> Option<(usize, usize, usize)> {
    let mut best: Option<(usize, usize, usize)> = None;
    for &c in cs_ {
        if c.1 < position && position < c.2 && best.map_or(true, |b| c.1 > b.1) {
            best = Some(c);
        }
    }
    best
}

fn unbraced_loop(clean: &[char], start: usize, stop: usize) -> bool {
    for lp in re(r"\b(?:for|while)\s*\(").find_all(sl(clean, start, stop)) {
        let end = close(clean, start + lp[1].unwrap() - 1, '(', ')').filter(|&c| c != 0);
        if let Some(end) = end {
            if re(r"\s*[{;]").match_at(clean, end).is_none() {
                return true;
            }
        }
    }
    false
}

fn jump_exits(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Text> {
    let cons = constructs(clean, opening, end);
    for jump in re(&format!(r"\bgoto\s+({IDENT})\s*;")).find_all(sl(clean, opening, end)) {
        let at = opening + jump[0].unwrap();
        let (j0, j1) = (opening + jump[0].unwrap(), opening + jump[1].unwrap());
        let label = clean[opening + jump[2].unwrap()..opening + jump[3].unwrap()].to_vec();
        if let Some(owner) = innermost(&cons, at) {
            if !unbraced_loop(clean, owner.1, at) && re(&format!(r"\s*{}\s*:(?!:)", e(&label))).match_at(clean, owner.2).is_some() {
                return Some(cat(&[&source[..at], &cs("break;"), &source[j1..]]));
            }
        }
        let target = re(&format!(r"(?<![\w.>?:]){}\s*:(?!:)\s*return\b([^;{{}}]*);", e(&label))).search(&clean[..end.min(clean.len())], opening);
        if let Some(t) = target {
            if !has(r"\+\+|--|[^=!<>]=[^=]|\w\s*\(", &clean[t[2].unwrap()..t[3].unwrap()]) {
                let value = strip(&source[t[2].unwrap()..t[3].unwrap()]).to_vec();
                let rep = if value.is_empty() { cs("return;") } else { cat(&[&cs("return "), &value, &cs(";")]) };
                let _ = j0;
                return Some(cat(&[&source[..at], &rep, &source[j1..]]));
            }
        }
    }
    None
}

/// `structure(source, name)`.
pub fn structure(source: &[char], name: &[char]) -> R<Option<Text>> {
    let mut text = source.to_vec();
    for _ in 0..ROUNDS {
        let Some((clean, opening, end)) = body_of(&text, name) else { break };
        let mut changed = false;
        let tries: [&dyn Fn(&[char]) -> R<Option<Text>>; 5] = [
            &|t| Ok(dead_labels(t, &clean, opening, end)),
            &|t| Ok(jump_exits(t, &clean, opening, end)),
            &|t| Ok(back_loop(t, &clean, opening, end)),
            &|t| Ok(forward_skip(t, &clean, opening, end)),
            &|t| guarded_do(t, &clean, opening, end),
        ];
        for rule in tries {
            if let Some(new) = rule(&text)? {
                if !new.is_empty() && new != text {
                    text = new;
                    changed = true;
                    break;
                }
            }
        }
        if !changed {
            break;
        }
    }
    Ok(if text != source { Some(text) } else { None })
}

// ----------------------------------------------------------------------------- scaffolding

fn helper_re() -> String {
    format!(r"(?:(?:inline|static|__inline__|__inline)\s+)+([\w\s*]+?)\s*\b({IDENT})\s*\(([^()]*)\)\s*\{{\s*return\b([^;{{}}]*);\s*\}}[ \t]*\n?")
}
fn pure_re() -> String {
    format!(r"\s*(?:{IDENT}|0[xX][0-9a-fA-F]+|\d+[uUlL]*|(?&)\s*{IDENT})\s*$")
}

/// `_python_split_args(text)`.
fn split_args(text: &[char]) -> Vec<Text> {
    if strip(text).is_empty() {
        return vec![];
    }
    let (mut out, mut depth, mut last) = (vec![], 0i64, 0usize);
    for (i, &c) in text.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == ',' && depth == 0 {
            out.push(strip(&text[last..i]).to_vec());
            last = i + 1;
        }
    }
    out.push(strip(&text[last..]).to_vec());
    out
}

fn as_pointer(argument: &[char], kind: &[char]) -> Text {
    let words: Vec<String> = re(r"\w+|\*").find_all(kind).iter().map(|m| e(&kind[m[0].unwrap()..m[1].unwrap()])).collect();
    let cast = format!(r"\(\s*{}\s*\)\s*{IDENT}", words.join(r"\s*"));
    let already = format!(r"(?:{cast}|\(\s*{cast}\s*\))(?:\s*[+-]\s*\w+)?");
    if full(&already, strip(argument)).is_some() {
        argument.to_vec()
    } else {
        cat(&[&cs("("), kind, &cs(") ("), argument, &cs(")")])
    }
}

fn helper_def(tclean: &[char], hname: &[char]) -> R<(usize, usize)> {
    for d in re(&helper_re()).find_all(tclean) {
        if gr(tclean, &d, 2) == hname {
            return Ok((d[0].unwrap(), d[1].unwrap()));
        }
    }
    Err(Fail::Raise)
}

fn inline_helpers(source: &[char], name: &[char]) -> R<Option<Text>> {
    let mut text = source.to_vec();
    let hre = re(&helper_re());
    let blanked = blank(source);
    let found: Vec<Caps> = hre.find_all(&blanked);
    for helper in found.iter().rev() {
        let hname = gr(&blanked, helper, 2).to_vec();
        if hname == name {
            continue;
        }
        let ret = strip(gr(&blanked, helper, 1)).to_vec();
        let ptext = strip(gr(&blanked, helper, 3)).to_vec();
        let params: Vec<Text> = if ptext.is_empty() || ptext == cs("void") { vec![] } else { gr(&blanked, helper, 3).split(|&c| c == ',').map(|p| strip(p).to_vec()).collect() };
        let mut names: Vec<Text> = vec![];
        let mut pointers: Vec<(Text, Text)> = vec![];
        let mut ok = true;
        for p in &params {
            let Some(m) = full(&format!(r"([\w\s*]+?)\s*\b({IDENT})"), p) else {
                ok = false;
                break;
            };
            let kind = gr(p, &m, 1);
            if !kind.contains(&'*') && has(NARROW, kind) {
                ok = false;
                break;
            }
            names.push(gr(p, &m, 2).to_vec());
            if kind.contains(&'*') {
                let n = gr(p, &m, 2).to_vec();
                let k = strip(kind).to_vec();
                match pointers.iter_mut().find(|(a, _)| *a == n) {
                    Some(x) => x.1 = k,
                    None => pointers.push((n, k)),
                }
            }
        }
        if !ok || (!ret.contains(&'*') && has(r"\b(?:float|double|f32|f64)\b", &ret)) {
            continue;
        }
        let expr = strip(gr(&blanked, helper, 4)).to_vec();
        let uses = |p: &[char]| re(&format!(r"\b{}\b", st(p))).find_all(&expr).len();
        let count = hre.find_all(&blank(&text)).iter().filter(|d| gr(&blank(&text), d, 2) == hname).count();
        if count != 1 {
            continue;
        }
        let call = re(&format!(r"\b{}\s*\(", e(&hname)));
        let mut bad = false;
        for _ in 0..ROUNDS {
            let tclean = blank(&text);
            let definition = helper_def(&tclean, &hname)?;
            let mut edits: Vec<(usize, usize, Text)> = vec![];
            for m in call.find_all(&tclean) {
                let ms = m[0].unwrap();
                if definition.0 <= ms && ms < definition.1 {
                    continue;
                }
                if ms < definition.0 {
                    bad = true;
                    break;
                }
                let Some(stop) = close(&tclean, m[1].unwrap() - 1, '(', ')').filter(|&c| c != 0) else {
                    bad = true;
                    break;
                };
                if call.search(&tclean[..stop.min(tclean.len())], m[1].unwrap()).is_some() || edits.last().is_some_and(|l| ms < l.1) {
                    continue;
                }
                let args = split_args(&text[m[1].unwrap()..stop - 1]);
                let pure = re(&pure_re());
                if args.len() != names.len() || names.iter().zip(&args).any(|(p, a)| uses(p) > 1 && pure.match_at(a, 0).is_none()) {
                    bad = true;
                    break;
                }
                let mut given: Vec<(Text, Text)> = vec![];
                for (p, a) in names.iter().zip(&args) {
                    let v = match pointers.iter().find(|(n, _)| n == p) {
                        Some((_, k)) => as_pointer(a, k),
                        None => a.clone(),
                    };
                    match given.iter_mut().find(|(n, _)| n == p) {
                        Some(x) => x.1 = v,
                        None => given.push((p.clone(), v)),
                    }
                }
                let body: Text = if names.is_empty() {
                    expr.clone()
                } else {
                    let alt: Vec<String> = names.iter().map(|n| e(n)).collect();
                    sub_with(&re(&format!(r"\b({})\b", alt.join("|"))), &expr, |t, c| {
                        let w = &t[c[2].unwrap()..c[3].unwrap()];
                        let g = &given.iter().find(|(n, _)| n == w).unwrap().1;
                        cat(&[&cs("("), g, &cs(")")])
                    })
                };
                edits.push((ms, stop, cat(&[&cs("(("), &ret, &cs(") ("), &body, &cs("))")])));
            }
            if bad || edits.is_empty() {
                break;
            }
            for (start, stop, rep) in edits.iter().rev() {
                text = cat(&[&text[..*start], rep, &text[*stop..]]);
            }
        }
        let tclean = blank(&text);
        let definition = helper_def(&tclean, &hname)?;
        if bad || call.find_all(&tclean).iter().any(|m| !(definition.0 <= m[0].unwrap() && m[0].unwrap() < definition.1)) {
            continue;
        }
        text = cat(&[&text[..definition.0], &text[definition.1..]]);
    }
    Ok(if text != source { Some(text) } else { None })
}

/// `_field_views(source, name)`.
fn field_views(source: &[char], _name: &[char]) -> R<Option<Text>> {
    let clean = blank(source);
    let field_re = re(&format!(
        r"typedef\s+struct\s*\{{\s*(?:unsigned\s+char\s+pad\s*\[\s*(\d+)\s*\]\s*;\s*)?([\w\s*]+?)\s*\bvalue\s*;\s*\}}\s*(__repair_field_\d+)\s*;[ \t]*\n?"
    ));
    let mut fields: Vec<(Text, (u128, Text))> = vec![];
    for m in field_re.find_all(&clean) {
        let pad: u128 = if m[2].is_some() { st(gr(&clean, &m, 1)).parse().map_err(|_| Fail::Ni)? } else { 0 };
        let item = (gr(&clean, &m, 3).to_vec(), (pad, strip(gr(&clean, &m, 2)).to_vec()));
        match fields.iter_mut().find(|(n, _)| *n == item.0) {
            Some(x) => x.1 = item.1,
            None => fields.push(item),
        }
    }
    let mut text = source.to_vec();
    for (field, (pad, kind)) in &fields {
        let f = st(field);
        for _ in 0..ROUNDS {
            let tclean = blank(&text);
            let Some(hit) = re(&format!(r"\(\(\s*{f}\s*\*\s*\)")).search(&tclean, 0) else { break };
            let stop = close(&tclean, hit[0].unwrap(), '(', ')').filter(|&c| c != 0).ok_or(Fail::Raise)?;
            let Some(arrow) = re(r"\s*->\s*value\b").match_at(&tclean, stop) else { break };
            let pointer = strip(&text[hit[1].unwrap()..stop - 1]).to_vec();
            let base = if full(IDENT, &pointer).is_none() { cat(&[&cs("(char *) ("), &pointer, &cs(")")]) } else { cat(&[&cs("(char *) "), &pointer]) };
            let k = st(kind);
            let spelled = if *pad != 0 {
                cat(&[&cs(&format!("(*(({k} *) (")), &base, &cs(&format!(" + {pad})))"))])
            } else {
                cat(&[&cs(&format!("(*(({k} *) (")), &pointer, &cs(")))")])
            };
            text = cat(&[&text[..hit[0].unwrap()], &spelled, &text[arrow[1].unwrap()..]]);
        }
        let tclean = blank(&text);
        if re(&format!(r"\b{f}\b")).find_all(&tclean).len() == 1 {
            if let Some(td) = re(&format!(r"typedef\s+struct\s*\{{[^{{}}]*\}}\s*{f}\s*;[ \t]*\n?")).search(&tclean, 0) {
                text = cat(&[&text[..td[0].unwrap()], &text[td[1].unwrap()..]]);
            }
        }
    }
    Ok(if text != source { Some(text) } else { None })
}

/// `_phase_names(source, name)`.
fn phase_names(source: &[char], name: &[char]) -> R<Option<Text>> {
    if body_of(source, name).is_none() {
        return Ok(None);
    }
    let clean = blank(source);
    let mut set: BTreeSet<(Text, Text)> = BTreeSet::new();
    for m in re(&format!(r"\b((?:__repair_phase_)+)({IDENT})\b")).find_all(&clean) {
        set.insert((gr(&clean, &m, 1).to_vec(), gr(&clean, &m, 2).to_vec()));
    }
    let mut names: Vec<(Text, Text)> = set.into_iter().collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.0.len()));
    // Python orders ties by `set` iteration (hash order); where that could matter, keep the Python
    let rename = |names: &[(Text, Text)]| -> Text {
        let mut text = source.to_vec();
        for (prefix, base) in names {
            let old = cat(&[prefix, base]);
            if base.first() == Some(&'_') || !has(&format!(r"\b{}\b", e(&old)), &text) {
                continue;
            }
            let taken: BTreeSet<Text> = re(IDENT).find_all(&blank(&text)).iter().map(|m| blank(&text)[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
            let mut index = 2;
            let mut new = cat(&[base, &cs("_p")]);
            while taken.contains(&new) {
                new = cat(&[base, &cs(&format!("_p{index}"))]);
                index += 1;
            }
            text = sub(&re(&format!(r"\b{}\b", e(&old))), &text, &new);
        }
        text
    };
    let forward = rename(&names);
    let mut flipped = names.clone();
    let mut i = 0;
    while i < flipped.len() {
        let mut j = i;
        while j < flipped.len() && flipped[j].0.len() == flipped[i].0.len() {
            j += 1;
        }
        flipped[i..j].reverse();
        i = j;
    }
    if rename(&flipped) != forward {
        return Err(Fail::Ni);
    }
    Ok(if forward != source { Some(forward) } else { None })
}

/// `_literal_locals(source, name)`.
fn literal_locals(source: &[char], name: &[char]) -> Option<Text> {
    let (clean, opening, end) = body_of(source, name)?;
    let region = sl(&clean, 0, end);
    let decl_re = re_m(r"^[ \t]*(?:register\s+)?(?:[su](?:8|16|32)|int|unsigned\s+int|short|long|char)\s+(__repair_\w+)\s*;[ \t]*\n");
    for decl in decl_re.find_all(region) {
        if decl[0].unwrap() < opening {
            continue;
        }
        let local = gr(region, &decl, 1).to_vec();
        let l = st(&local);
        let sets = re(&format!(r"\b{l}\s*=(?!=)\s*((?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*)\s*;[ \t]*\n?")).find_all(&clean);
        let everything = re(&format!(r"\b{l}\b")).find_all(&clean);
        if sets.len() != 1 || has(&format!(r"(?&)\s*{l}\b|\b{l}\s*(?:\+\+|--|[-+*/|&^<>]=)|(?:\+\+|--)\s*{l}\b"), &clean) {
            continue;
        }
        let assign = &sets[0];
        let reads: Vec<&Caps> = everything.iter().filter(|m| m[0] != decl[2] && m[0] != assign[0]).collect();
        if reads.iter().any(|m| m[0].unwrap() < assign[0].unwrap()) {
            continue;
        }
        let value = gr(&clean, assign, 1).to_vec();
        let mut items: Vec<(usize, usize, bool)> = reads.iter().map(|m| (m[0].unwrap(), m[1].unwrap(), true)).collect();
        items.push((assign[0].unwrap(), assign[1].unwrap(), false));
        items.sort_by_key(|x| std::cmp::Reverse(x.0));
        let mut text = source.to_vec();
        for (s, e_, is_read) in items {
            text = cat(&[&text[..s], if is_read { &value } else { &[] }, &text[e_..]]);
        }
        return Some(cat(&[&text[..decl[0].unwrap()], &text[decl[1].unwrap()..]]));
    }
    None
}

/// `spelling(source, name)`.
pub fn spelling(source: &[char], name: &[char]) -> Option<Text> {
    let (_, opening, end) = body_of(source, name)?;
    let mut body = source[opening..end].to_vec();
    let deref = re(&format!(r"\*\(\(([\w\s]+?\s*\*+)\s*\)\s*\(\(\(char\s*\*\)\s*({IDENT})\)\s*\+\s*(0[xX][0-9a-fA-F]+|\d+)\)\)"));
    let deref0 = re(&format!(r"\*\(\(([\w\s]+?\s*\*+)\s*\)\s*\(\(char\s*\*\)\s*({IDENT})\)\)"));
    let plus0 = re(&format!(r"\(\(\(char\s*\*\)\s*({IDENT})\)\s*\+\s*0\)"));
    for _ in 0..ROUNDS {
        let new = sub_with(&deref, &body, |t, c| {
            let (ty, base, off) = (strip(&t[c[2].unwrap()..c[3].unwrap()]), &t[c[4].unwrap()..c[5].unwrap()], &t[c[6].unwrap()..c[7].unwrap()]);
            if off != ['0'] && off != cs("0x0") {
                cat(&[&cs("*("), ty, &cs(")((char *)"), base, &cs(" + "), off, &cs(")")])
            } else {
                cat(&[&cs("*("), ty, &cs(")"), base])
            }
        });
        let new = sub_with(&deref0, &new, |t, c| cat(&[&cs("*("), strip(&t[c[2].unwrap()..c[3].unwrap()]), &cs(")"), &t[c[4].unwrap()..c[5].unwrap()]]));
        let new = sub_with(&plus0, &new, |t, c| cat(&[&cs("((char *)"), &t[c[2].unwrap()..c[3].unwrap()], &cs(")")]));
        if new == body {
            break;
        }
        body = new;
    }
    let text = cat(&[&source[..opening], &body, &source[end..]]);
    if text != source { Some(text) } else { None }
}

/// `scaffold(source, name, header='')`.
pub fn scaffold(source: &[char], name: &[char]) -> R<Option<Text>> {
    let mut text = source.to_vec();
    for _ in 0..8 {
        text = literal_locals(&text, name).filter(|t| !t.is_empty()).unwrap_or(text);
    }
    if let Some(t) = inline_helpers(&text, name)?.filter(|t| !t.is_empty()) {
        text = t;
    }
    if let Some(t) = phase_names(&text, name)?.filter(|t| !t.is_empty()) {
        text = t;
    }
    if let Some(t) = spelling(&text, name).filter(|t| !t.is_empty()) {
        text = t;
    }
    Ok(if text != source { Some(text) } else { None })
}

/// `plain(source, name, header='')`.
pub fn plain(source: &[char], name: &[char], header: &[char]) -> R<Option<Text>> {
    let mut text = field_views(source, name)?.filter(|t| !t.is_empty()).unwrap_or_else(|| source.to_vec());
    text = scaffold_strip::unfence(&text, name).filter(|t| !t.is_empty()).unwrap_or(text);
    for _ in 0..6 {
        let found = arms::variants(&text, name, true);
        let Some(first) = found.first() else { break };
        text = first.1.clone();
    }
    match scaffold_strip::strip(&text, name, header) {
        None => return Err(Fail::Ni),
        Some(Some(s)) if !s.is_empty() => text = s,
        _ => {}
    }
    Ok(if text != source { Some(text) } else { None })
}

/// `levels(source, name, header='')`.
pub fn levels(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut text = source.to_vec();
    for family in [STRUCTURE, SCAFFOLD, FAMILY] {
        let step = match family {
            STRUCTURE => structure(&text, name),
            SCAFFOLD => scaffold(&text, name),
            _ => plain(&text, name, header),
        };
        match step {
            Ok(Some(t)) if !t.is_empty() => text = t,
            Ok(_) => {}
            Err(Fail::Raise) => continue,
            Err(Fail::Ni) => return Err(Fail::Ni),
        }
        if !seen.contains(&text) {
            seen.push(text.clone());
            out.push((family.to_string(), text.clone()));
        }
    }
    Ok(out)
}

/// `clean(source, name, header='')`.
pub fn clean(source: &[char], name: &[char], header: &[char]) -> R<Option<Text>> {
    Ok(levels(source, name, header)?.pop().map(|x| x.1))
}

fn single_steps(source: &[char], name: &[char], header: &[char]) -> R<Vec<Text>> {
    let mut out: Vec<Text> = arms::variants(source, name, true).into_iter().map(|x| x.1).collect();
    if let Some(u) = scaffold_strip::unfence(source, name) {
        out.push(u);
    }
    match scaffold_strip::strip(source, name, header) {
        None => return Err(Fail::Ni),
        Some(Some(s)) => out.push(s),
        Some(None) => {}
    }
    match scaffold_strip::plain(source, name, header) {
        None => return Err(Fail::Ni),
        Some(Some(s)) => out.push(s),
        Some(None) => {}
    }
    Ok(out)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let found = levels(source, name, header)?;
    if found.is_empty() {
        return Ok(vec![]);
    }
    let taken = single_steps(source, name, header)?;
    Ok(found.into_iter().filter(|(_, t)| !taken.contains(t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let header = || a.get(2).map_or(vec![], |h| text(h));
    let fam = |v: Vec<(String, Text)>| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "clean_rewrite.variants" => Some(variants(&text(a[0]), &text(a[1]), &header()).map_or("ni".into(), fam)),
        "clean_rewrite.levels" => Some(levels(&text(a[0]), &text(a[1]), &header()).map_or("ni".into(), fam)),
        "clean_rewrite.clean" => Some(clean(&text(a[0]), &text(a[1]), &header()).map_or("ni".into(), |r| opt(r, |t| s(&t)))),
        "clean_rewrite.structure" => Some(structure(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| opt(r, |t| s(&t)))),
        "clean_rewrite.plain" => Some(plain(&text(a[0]), &text(a[1]), &header()).map_or("ni".into(), |r| opt(r, |t| s(&t)))),
        "clean_rewrite.scaffold" => Some(scaffold(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| opt(r, |t| s(&t)))),
        "clean_rewrite.spelling" => Some(opt(spelling(&text(a[0]), &text(a[1])), |t| s(&t))),
        _ => None,
    }
}
