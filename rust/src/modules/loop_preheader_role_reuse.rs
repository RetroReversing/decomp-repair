//! loop_preheader_role_reuse.py: a guarded counting loop's invariants given to locals that earlier parts of the function used.
use super::wave3_m_util::{finditer, grp, join, span};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::BTreeSet;

const FAMILY: &str = "loop_preheader_role_reuse";
const LIMIT: usize = 12;
const ID: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

fn re(p: &str, flags: u32) -> Regex { rx(&[&cs(p)], flags) }
fn st(x: &[char]) -> String { x.iter().collect() }
fn esc(x: &[char]) -> String { st(&escape(x)) }
fn sl(t: &[char], a: usize, b: usize) -> &[char] { if a >= b || a >= t.len() { &t[0..0] } else { &t[a..b.min(t.len())] } }
fn sfrom(t: &[char], a: usize) -> &[char] { if a >= t.len() { &t[0..0] } else { &t[a..] } }

fn is_word(t: &[char]) -> bool { matches!(st(t).as_str(), "s32" | "int" | "signed int" | "long") }
fn half(t: &[char]) -> Option<&'static str> { match st(t).as_str() { "s16" | "short" => Some("s16"), "u16" => Some("u16"), _ => None } }
fn not_type(t: &[char]) -> bool { matches!(st(t).as_str(), "return" | "goto" | "break" | "continue" | "else" | "do") }

/// The local `_blank`: comments keep their newlines, strings and char literals become spaces.
fn blank(text: &[char]) -> Text {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    let starts = |i: usize, p: &str| text[i..].starts_with(&cs(p));
    while i < text.len() {
        if starts(i, "/*") {
            let j = (i + 2..text.len()).find(|&j| starts(j, "*/")).map_or(text.len(), |j| j + 2);
            out.extend(text[i..j].iter().map(|&c| if c == '\n' { '\n' } else { ' ' }));
            i = j;
        } else if starts(i, "//") {
            let j = (i..text.len()).find(|&j| text[j] == '\n').unwrap_or(text.len());
            out.extend(std::iter::repeat(' ').take(j - i));
            i = j;
        } else if text[i] == '"' || text[i] == '\'' {
            let (q, mut j) = (text[i], i + 1);
            while j < text.len() && text[j] != q { j += if text[j] == '\\' { 2 } else { 1 }; }
            let j = (j + 1).min(text.len());
            out.extend(std::iter::repeat(' ').take(j - i));
            i = j;
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

/// `_python_close`: the index where the depth returns to 0 (the first character itself, when it is neither bracket).
fn close(clean: &[char], at: usize, a: char, b: char) -> Option<usize> {
    let mut depth = 0i64;
    for i in at..clean.len() {
        depth += (clean[i] == a) as i64 - (clean[i] == b) as i64;
        if depth == 0 { return Some(i); }
    }
    None
}

fn body(source: &[char], name: &[char]) -> Option<(Text, usize, usize)> {
    let clean = blank(source);
    for m in re(&format!(r"\b{}\s*\(", esc(name)), 0).find_all(&clean) {
        let paren = close(&clean, m[1].unwrap() - 1, '(', ')');
        let brace = paren.and_then(|p| re(r"\s*\{", 0).match_at(sfrom(&clean, p + 1), 0));
        if let (Some(p), Some(b)) = (paren, brace) {
            let opening = p + b[1].unwrap();
            if let Some(closing) = close(&clean, opening, '{', '}') { return Some((clean, opening, closing)); }
        }
    }
    None
}

fn mentions(clean: &[char], name: &[char], start: usize, end: usize) -> Vec<usize> {
    let scope = sl(clean, start, end);
    let r = re(&format!(r"(?<![\w.>]){}\b", esc(name)), 0);
    let colon = re(r"\s*:(?!:)", 0);
    let goto = re(r"\bgoto\s*$", 0);
    r.find_all(scope).into_iter().filter(|m| {
        let (ms, me) = span(m, 0);
        colon.match_at(sfrom(clean, start + me), 0).is_none() && goto.search(&clean[..start + ms], 0).is_none()
    }).map(|m| start + m[0].unwrap()).collect()
}

fn loops(clean: &[char], opening: usize, closing: usize) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    let scope = sl(clean, opening, closing);
    for m in re(r"\b(do|for|while)\b", 0).find_all(scope) {
        let at = opening + m[0].unwrap();
        let word = grp(scope, &m, 1).unwrap().to_vec();
        if word == cs("do") {
            let brace = re(r"\s*\{", 0).match_at(sfrom(clean, at + 2), 0);
            let end = brace.and_then(|b| close(clean, at + 2 + b[1].unwrap() - 1, '{', '}'));
            let tail = end.and_then(|e| re(r"\s*while\s*\(", 0).match_at(sfrom(clean, e + 1), 0));
            if let (Some(e), Some(t)) = (end, tail) {
                let paren = close(clean, e + 1 + t[1].unwrap() - 1, '(', ')');
                spans.push((at, paren.unwrap_or(e) + 1));
            }
            continue;
        }
        if re(r"\}\s*$", 0).search(sl(clean, opening, at), 0).is_some() { continue; }
        let paren = re(r"\s*\(", 0).match_at(sfrom(clean, at + word.len()), 0);
        let shut = paren.and_then(|p| close(clean, at + word.len() + p[1].unwrap() - 1, '(', ')'));
        let brace = shut.and_then(|s| re(r"\s*\{", 0).match_at(sfrom(clean, s + 1), 0).map(|b| (s, b)));
        if let Some((s, b)) = brace {
            spans.push((at, close(clean, s + b[1].unwrap(), '{', '}').unwrap_or(closing) + 1));
        }
    }
    spans
}

fn bare_argument(clean: &[char], name: &[char], start: usize, end: usize) -> bool {
    re(&format!(r"\b{ID}\s*\((?:[^;()]*,)?\s*{}\s*[,)]", esc(name)), 0).search(sl(clean, start, end), 0).is_some()
}

type Edit = (usize, usize, Text);
fn apply(source: &[char], mut edits: Vec<Edit>) -> Text {
    edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    let mut src = source.to_vec();
    for (start, end, text) in edits {
        src = join(&[sl(&src, 0, start), &text, sfrom(&src, end)]);
    }
    src
}

struct Decl { indent: Text, ty: Text, stars: Text, name: Text, start: usize, end: usize, ty_start: usize, name_end: usize }

fn decl_of(clean: &[char], m: &Caps) -> Decl {
    Decl { indent: grp(clean, m, 1).unwrap().to_vec(), ty: grp(clean, m, 2).unwrap().to_vec(), stars: grp(clean, m, 3).unwrap().to_vec(),
           name: grp(clean, m, 4).unwrap().to_vec(), start: m[0].unwrap(), end: m[1].unwrap(), ty_start: m[4].unwrap(), name_end: m[9].unwrap() }
}

struct Loop { do_at: usize, bound: Text, bound_at: usize, scaled: Text, cast: (usize, usize), constant: Option<(usize, Text)>, indent: Text }

fn tx(source: &[char], a: usize, b: usize) -> Text { sl(source, a, b).to_vec() }

#[allow(clippy::too_many_arguments)]
fn child(source: &[char], clean: &[char], closing: usize, decls: &[(Text, Decl)], lp: &Loop, start_name: &Text, counter: &Option<Text>, flag: &Text, later: &[usize]) -> Text {
    let d_of = |n: &Text| &decls.iter().find(|(k, _)| k == n).unwrap().1;
    let mut edits: Vec<Edit> = vec![];
    let mut taken: BTreeSet<Text> = re(ID, 0).find_all(clean).iter().map(|m| grp(clean, m, 0).unwrap().to_vec()).collect();
    if !later.is_empty() {
        let mut fresh = flag.clone();
        fresh.extend(cs("_late"));
        while taken.contains(&fresh) { fresh.push('_'); }
        taken.insert(fresh.clone());
        let d = d_of(flag);
        edits.push((d.end, d.end, join(&[&d.indent, &d.ty, &cs(" "), &fresh, &cs(";\n")])));
        for &h in later { edits.push((h, h + flag.len(), fresh.clone())); }
    }
    let s = d_of(start_name);
    if !s.stars.is_empty() {
        let ptype = join(&[&s.ty, &cs(" "), &s.stars]);
        edits.push((s.ty_start, s.name_end, join(&[&cs("s32 "), start_name])));
        let assign_re = re(&format!(r"{}\s*=(?!=)\s*([^;]+);", esc(start_name)), 0);
        for h in mentions(clean, start_name, s.end, closing) {
            if let Some(a) = assign_re.match_at(sfrom(clean, h), 0) {
                let (rs, re_) = (h + a[2].unwrap(), h + a[3].unwrap());
                edits.push((rs, re_, join(&[&cs("(s32) "), &tx(source, rs, re_)])));
            } else {
                edits.push((h, h + start_name.len(), join(&[&cs("(("), &ptype, &cs(") "), start_name, &cs(")")])));
            }
        }
    }
    let mut count = lp.bound.clone();
    if let Some(counter) = counter {
        count = counter.clone();
        let b = d_of(&lp.bound);
        edits.push((b.start, b.end, vec![]));
        let assign_re = re(&format!(r"{}\s*=(?!=)\s*([^;]+);", esc(&lp.bound)), 0);
        for h in mentions(clean, &lp.bound, b.end, closing) {
            if h == lp.bound_at { continue; }
            edits.push((h, h + lp.bound.len(), counter.clone()));
            if let (Some(a), Some(hv)) = (assign_re.match_at(sfrom(clean, h), 0), half(&b.ty)) {
                let (rs, re_) = (h + a[2].unwrap(), h + a[3].unwrap());
                edits.push((rs, re_, join(&[&cs(&format!("({hv}) ")), &tx(source, rs, re_)])));
            }
        }
    }
    let ind = st(&lp.indent);
    let mut pre = cs(&format!("{} = (s32) {};\n{ind}", st(flag), st(&lp.scaled)));
    if let Some((cstart, ck)) = &lp.constant {
        let mut k = cs("scale");
        while taken.contains(&k) { k.push('_'); }
        pre.extend(cs(&format!("{} = {};\n{ind}", st(&k), st(ck))));
        let d = d_of(&lp.scaled);
        edits.push((d.end, d.end, join(&[&d.indent, &cs("f32 "), &k, &cs(";\n")])));
        let at = lp.do_at + cstart;
        edits.push((at, at + ck.len(), k));
    }
    pre.extend(cs(&format!("{} = {};\n{ind}", st(start_name), st(&count))));
    edits.push((lp.do_at, lp.do_at, pre));
    edits.push((lp.do_at + lp.cast.0, lp.do_at + lp.cast.1, flag.clone()));
    edits.push((lp.bound_at, lp.bound_at + lp.bound.len(), start_name.clone()));
    apply(source, edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((clean, opening, closing)) = body(source, name) else { return vec![] };
    let decl_re = re(&format!(r"^([ \t]*)((?:unsigned\s+|signed\s+)?{ID})\s*(\**)\s*({ID})\s*;[ \t]*\n"), MULTILINE);
    let mut decls: Vec<(Text, Decl)> = vec![];
    for m in finditer(&decl_re, &clean, opening + 1, closing) {
        let d = decl_of(&clean, &m);
        if !not_type(&d.ty) && !decls.iter().any(|(k, _)| *k == d.name) { decls.push((d.name.clone(), d)); }
    }
    let get = |n: &Text| decls.iter().find(|(k, _)| k == n).map(|(_, d)| d);
    let lps = loops(&clean, opening, closing);
    let mut out: Vec<(Text, Text)> = vec![];
    let scope = sl(&clean, opening, closing);
    let tail_re = re(&format!(r"\s*while\s*\(\s*{ID}(?:\.{ID})?\s*<\s*({ID})\s*\)\s*;"), 0);
    let cast_re = re(&format!(r"\(\s*\(\s*s32\s*\)\s*({ID})\s*\)|\(\s*s32\s*\)\s*({ID})\b"), 0);
    let float_re = re(r"(?<![\w.])(\d+\.\d*f)\b", 0);
    let uses = |local: &Text| mentions(&clean, local, get(local).unwrap().end, closing);
    for m in re(r"\bdo\s*\{", 0).find_all(scope) {
        let do_at = opening + m[0].unwrap();
        let Some(body_end) = close(&clean, opening + m[1].unwrap() - 1, '{', '}') else { continue };
        let Some(tail) = tail_re.match_at(sfrom(&clean, body_end + 1), 0) else { continue };
        let bound = grp(sfrom(&clean, body_end + 1), &tail, 1).unwrap().to_vec();
        if get(&bound).is_none() { continue; }
        let bound_at = body_end + 1 + tail[2].unwrap();
        let text = sl(&clean, do_at, body_end);
        let Some(cast) = cast_re.search(text, 0) else { continue };
        let scaled = match (grp(text, &cast, 1), grp(text, &cast, 2)) {
            (Some(x), _) if !x.is_empty() => x.to_vec(),
            (_, Some(y)) => y.to_vec(),
            _ => continue,
        };
        let Some(sd) = get(&scaled) else { continue };
        if sd.ty != cs("f32") || !sd.stars.is_empty() { continue; }
        if re(&format!(r"(?<![\w.>]){}\s*=(?!=)", esc(&scaled)), 0).search(text, 0).is_some() { continue; }
        let hits = mentions(&clean, &bound, get(&bound).unwrap().end, closing);
        let guard = (opening..=do_at.saturating_sub(2)).rev().find(|&i| i + 2 <= do_at && clean[i] == 'i' && clean[i + 1] == 'f');
        let (Some(guard), false) = (guard, hits.is_empty()) else { continue };
        let region = hits[0].min(guard);
        let constant = float_re.search(text, 0).map(|f| (f[2].unwrap(), grp(text, &f, 1).unwrap().to_vec()));
        let ind_m = re(r"([ \t]*)$", 0).search(sl(source, 0, do_at), 0).unwrap();
        let indent = grp(sl(source, 0, do_at), &ind_m, 1).unwrap().to_vec();
        let lp = Loop { do_at, bound: bound.clone(), bound_at, scaled: scaled.clone(), cast: (cast[0].unwrap(), cast[1].unwrap()), constant, indent };

        let mut starts: Vec<Text> = vec![];
        for (n, d) in &decls {
            if *n == bound || *n == scaled || !(!d.stars.is_empty() || is_word(&d.ty)) { continue; }
            let u = uses(n);
            if u.is_empty() || *u.last().unwrap() >= region || !bare_argument(&clean, n, opening, region) { continue; }
            starts.push(n.clone());
        }
        starts.sort_by_key(|n| (get(n).unwrap().stars.is_empty(), -(*uses(n).last().unwrap() as i64)));
        let word_bound = is_word(&get(&bound).unwrap().ty) && get(&bound).unwrap().stars.is_empty();
        let mut flags: Vec<(Text, Vec<usize>)> = vec![];
        for (n, d) in &decls {
            if !is_word(&d.ty) || !d.stars.is_empty() || *n == bound { continue; }
            let own = uses(n);
            let home = lps.iter().find(|(s, e)| !own.is_empty() && *s <= own[0] && own[0] < *e).copied();
            if let Some(h) = home {
                if h.1 <= region && re(&format!(r"(?<![\w.>]){}\s*=\s*1\s*;", esc(n)), 0).search(sl(&clean, h.0, h.1), 0).is_some() {
                    flags.push((n.clone(), own.iter().copied().filter(|&x| x > h.1).collect()));
                }
            }
        }
        for start_name in starts.iter().take(2) {
            let s_hits = uses(start_name);
            let mut counters: Vec<Option<Text>> = if word_bound { vec![None] } else {
                let mut v = vec![];
                for (n, d) in &decls {
                    if !is_word(&d.ty) || !d.stars.is_empty() || *n == bound || n == start_name { continue; }
                    let u = uses(n);
                    if !u.is_empty() && *u.last().unwrap() < hits[0] && u[0] < *s_hits.last().unwrap() && *u.last().unwrap() > s_hits[0] { v.push(Some(n.clone())); }
                }
                v
            };
            counters.sort_by_key(|n| match n {
                None => false,
                Some(n) => {
                    let e = esc(n);
                    !re(&format!(r"\+\+\s*{e}\b|(?<![\w.>]){e}\s*(?:\+\+|\+=\s*1\b)"), 0).search(scope, 0).is_some()
                }
            });
            for counter in counters.iter().take(2) {
                for (flag, later) in flags.iter().take(3) {
                    if Some(flag) == counter.as_ref() || flag == start_name { continue; }
                    let ch = child(source, &clean, closing, &decls, &lp, start_name, counter, flag, later);
                    if ch != source && out.iter().all(|(_, t)| *t != ch) { out.push((cs(FAMILY), ch)); }
                    if out.len() >= LIMIT { return out; }
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_preheader_role_reuse.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
