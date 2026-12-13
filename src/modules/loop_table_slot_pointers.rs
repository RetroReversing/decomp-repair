//! loop_table_slot_pointers.py: pointer tables read with one index in a loop: a user pointer for the table, a slot per table.
//! `None` (keep the Python): an initialised declaration whose source text differs from its blanked text in a way
//! `_INIT` no longer matches (the Python then raises `TypeError`).
use super::c_scan;
use super::{cs, escape, rx};
use crate::modules::csource;
use crate::pyre::{Regex, DOTALL, MULTILINE};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";

fn re(p: &str, f: u32) -> Regex { rx(&[&cs(p)], f) }
fn join(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn sl(t: &[char], a: usize, b: usize) -> &[char] { csource::sl(t, a, b) }
fn g<'a>(t: &'a [char], c: &Caps, n: usize) -> &'a [char] { csource::grp(t, c, n).unwrap() }
fn str_(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { str_(&escape(t)) }
fn strip(t: &[char]) -> &[char] { csource::strip(t) }
fn count(t: &[char], c: char) -> usize { t.iter().filter(|&&x| x == c).count() }

/// `_bracket(text, at)`: the `]` closing the `[` at `at` within its statement, or -1.
fn bracket(text: &[char], at: usize) -> isize {
    let close = c_scan::close(text, at as isize, &['['], &[']']).unwrap();
    let stop = [';', '{', '}'].iter().filter_map(|&c| (at..text.len()).find(|&i| text[i] == c)).min().unwrap_or(text.len());
    if 0 <= close && (close as usize) < stop { close } else { -1 }
}

fn names(expr: &[char], var: &[char]) -> bool {
    re(&format!(r"(?<![\w.>]){}\b", esc(var)), 0).search(expr, 0).is_some()
}

fn plain(expr: &[char]) -> bool {
    re(&format!(r"{IDENT}\s*\("), 0).search(expr, 0).is_none() && re(r"(?<![=!<>])=(?!=)|\+\+|--", 0).search(expr, 0).is_none()
}

fn norm(expr: &[char]) -> Text { csource::sub(&re(r"\s+", 0), expr, &[]) }

#[derive(Clone)]
struct Read { end: usize, var: Text, sym: Text, index: Text, kind: u8, rest: Text } // kind: 0 load, 1 sum, 2 element

fn tget<'a>(map: &'a [(Text, Text)], k: &[char]) -> Option<&'a Text> { map.iter().find(|(a, _)| a == k).map(|(_, v)| v) }

fn read(clean: &[char], source: &[char], at: usize, types: &[(Text, Text)]) -> Option<Read> {
    let hit = re(&format!(r"({IDENT})\s*=\s*"), 0).match_at(clean, at)?;
    let var = g(clean, &hit, 1).to_vec();
    let typ = tget(types, &var)?.clone();
    let pos = hit[1].unwrap();
    let staged = re(&format!(r"\(\s*{}\s*\*\s*\)\s*&\s*({IDENT})\s*\[", esc(&typ)), 0).match_at(clean, pos);
    let amp = re(&format!(r"(?&)\s*({IDENT})\s*\["), 0).match_at(clean, pos);
    let bare = re(&format!(r"({IDENT})\s*\["), 0).match_at(clean, pos);
    let head = staged.clone().or(amp.clone()).or(bare)?;
    let sym = g(clean, &head, 1).to_vec();
    if sym == var || tget(types, &sym).is_some() { return None; }
    let open_at = head[1].unwrap() - 1;
    let close = bracket(clean, open_at);
    if close < 0 { return None; }
    let close = close as usize;
    let index = strip(sl(source, open_at + 1, close)).to_vec();
    if names(&index, &var) || !plain(&index) { return None; }
    let semi = (close..clean.len()).find(|&i| clean[i] == ';')?;
    let tail = strip(sl(clean, close + 1, semi)).to_vec();
    let ev = esc(&var);
    if staged.is_some() {
        if !tail.is_empty() { return None; }
        let nxt = re(r"\s*", 0).match_at(clean, semi + 1).unwrap()[1].unwrap();
        let pair = re(&format!(r"{ev}\s*=\s*([^;{{}}]*);"), 0).match_at(clean, nxt)?;
        let second = strip(g(clean, &pair, 1)).to_vec();
        let deref = format!(r"\*\s*\(\s*{}\s*\*\s*\*\s*\)\s*{ev}", esc(&typ));
        let load = re(&format!(r"(?:{deref})\Z"), 0).match_at(&second, 0);
        let summ = re(&format!(r"(?:{deref}\s*([+-].*))\Z"), DOTALL).match_at(&second, 0);
        let elem = re(&format!(r"(?:(?&)\s*\(\s*{deref}\s*\)\s*\[(.*)\])\Z"), DOTALL).match_at(&second, 0);
        let (kind, rest) = if load.is_some() { (0, vec![]) }
        else if let Some(s) = summ.as_ref().filter(|s| { let x = g(&second, s, 1); !names(x, &var) && plain(x) }) { (1, strip(g(&second, s, 1)).to_vec()) }
        else if let Some(e) = elem.as_ref().filter(|e| { let x = g(&second, e, 1); !names(x, &var) && plain(x) && count(x, '[') == count(x, ']') }) { (2, strip(g(&second, e, 1)).to_vec()) }
        else { return None };
        return Some(Read { end: pair[1].unwrap(), var, sym, index, kind, rest });
    }
    if amp.is_some() {
        let element = re(r"(?:\[(.*)\])\Z", DOTALL).match_at(&tail, 0)?;
        let inner = g(&tail, &element, 1);
        if bracket(&tail, 0) != tail.len() as isize - 1 || names(inner, &var) || !plain(inner) { return None; }
        let s = strip(sl(source, close + 1, semi));
        let rest = if s.len() < 2 { vec![] } else { strip(&s[1..s.len() - 1]).to_vec() };
        return Some(Read { end: semi + 1, var, sym, index, kind: 2, rest });
    }
    if tail.is_empty() { return Some(Read { end: semi + 1, var, sym, index, kind: 0, rest: vec![] }); }
    let t1 = &tail[1..];
    if re(r"(?:[+-][^?:]*)\Z", 0).match_at(&tail, 0).is_some() && !names(t1, &var) && plain(t1) && count(&tail, '[') == count(&tail, ']') {
        return Some(Read { end: semi + 1, var, sym, index, kind: 1, rest: strip(sl(source, close + 1, semi)).to_vec() });
    }
    None
}

fn loop_top(clean: &[char], at: usize, start: usize) -> isize {
    let opening = c_scan::enclosing_block(clean, at as isize, start as isize).unwrap();
    if opening < 0 { return -1; }
    let header = c_scan::header_before(clean, opening).unwrap();
    if c_scan::loop_header().search(&header, 0).is_none() { return -1; }
    let o = opening as usize;
    let ws = re(r"[ \t]*\n?", 0).match_at(sl(clean, o + 1, clean.len()), 0).unwrap()[1].unwrap();
    (o + 1 + ws) as isize
}

fn fresh(word: &str, taken: &mut BTreeSet<String>) -> String {
    let (mut name, mut n) = (word.to_string(), 2);
    while taken.contains(&name) { name = format!("{word}{n}"); n += 1; }
    taken.insert(name.clone());
    name
}

fn cast(r: &Read, types: &[(Text, Text)], elements: &[(Text, Text)]) -> String {
    let ty = tget(types, &r.var).unwrap();
    if tget(elements, &r.sym) == Some(ty) { String::new() } else { format!("({} **) ", str_(ty)) }
}

fn decl_rx() -> Regex { re(&format!(r"[ \t]*(?:const[ \t]+)?{IDENT}(?:[ \t]*\*+[ \t]*|[ \t]+){IDENT}[ \t]*(?:\[[^\];\n]*\][ \t]*)*;[ \t]*\n"), 0) }
fn init_rx() -> Regex { re(&format!(r"([ \t]*)((?:const[ \t]+)?{IDENT}(?:[ \t]*\*+[ \t]*|[ \t]+))({IDENT})[ \t]*=(?!=)[ \t]*([^;{{}}\n]*);[ \t]*\n"), 0) }

fn declaration(clean: &[char], at: usize) -> Option<(Caps, bool)> {
    let kw = ["return", "goto", "else", "case", "do", "while", "for", "if", "switch"];
    let first = re(&format!(r"[ \t]*(?:const[ \t]+)?({IDENT})"), 0);
    for (pattern, initialised) in [(decl_rx(), false), (init_rx(), true)] {
        if let Some(hit) = pattern.match_at(clean, at) {
            let whole = &clean[hit[0].unwrap()..hit[1].unwrap()];
            let w = first.match_at(whole, 0).unwrap();
            if !kw.contains(&str_(g(whole, &w, 1)).as_str()) { return Some((hit, initialised)); }
        }
    }
    None
}

fn declarations_end(clean: &[char], mut at: usize) -> usize {
    let blank = re(r"[ \t]*\n", 0);
    loop {
        if let Some(b) = blank.match_at(clean, at) { at = b[1].unwrap(); continue; }
        match declaration(clean, at) { Some((hit, _)) => at = hit[1].unwrap(), None => return at }
    }
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut order: Vec<usize> = (0..edits.len()).collect();
    order.sort_by(|&a, &b| (edits[b].0, b).cmp(&(edits[a].0, a)));
    let mut text = source.to_vec();
    for i in order {
        let (lo, hi, new) = &edits[i];
        text = join(&[sl(&text, 0, *lo), new, sl(&text, *hi, text.len())]);
    }
    text
}

fn split_initialisers(source: &[char], name: &[char]) -> Option<Option<Text>> {
    let Some((start, end)) = csource::find(source, name) else { return Some(None) };
    let clean = csource::blank(source);
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let blank = re(r"[ \t]*\n", 0);
    let init = init_rx();
    for brace in re(r"\{", 0).find_all(sl(&clean, start, end)) {
        let opening = start + brace[0].unwrap();
        let header = c_scan::header_before(&clean, opening as isize).unwrap();
        if c_scan::loop_header().search(&header, 0).is_none() { continue; }
        let mut at = opening + 1 + re(r"[ \t]*\n?", 0).match_at(sl(&clean, opening + 1, clean.len()), 0).unwrap()[1].unwrap();
        let (mut assigns, mut splits): (Text, Vec<(usize, usize, Text)>) = (vec![], vec![]);
        loop {
            if let Some(b) = blank.match_at(&clean, at) { at = b[1].unwrap(); continue; }
            let Some((hit, initialised)) = declaration(&clean, at) else { break };
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            if initialised {
                let text = &source[hs..he];
                let part = init.match_at(text, 0)?;
                let p2 = { let p = g(text, &part, 2); let mut b = p.len(); while b > 0 && crate::scan::py_isspace(p[b - 1]) { b -= 1; } &p[..b] };
                let sep = if p2.last() == Some(&'*') { "" } else { " " };
                splits.push((hs, he, join(&[g(text, &part, 1), p2, &cs(sep), g(text, &part, 3), &cs(";\n")])));
                assigns.extend(join(&[g(text, &part, 1), g(text, &part, 3), &cs(" = "), strip(g(text, &part, 4)), &cs(";\n")]));
            }
            at = he;
        }
        if !splits.is_empty() {
            edits.extend(splits);
            edits.push((at, at, assigns));
        }
    }
    if edits.is_empty() { return Some(None); }
    Some(Some(apply(source, &edits)))
}

fn rewrites_one(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((start, end)) = csource::find(source, name) else { return vec![] };
    let clean = csource::blank(source);
    if re(r"\b(?:volatile|asm|__asm__)\b", 0).search(sl(&clean, start, end), 0).is_some() { return vec![]; }
    let Some(opening) = (start..end.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let body = sl(&clean, opening, end);
    let mut types: Vec<(Text, Text)> = vec![];
    let mut decl_end: Vec<(Text, usize)> = vec![];
    for hit in re(&format!(r"^[ \t]*(?:const\s+)?({IDENT})\s*\*\s*({IDENT})\s*;[ \t]*\n"), MULTILINE).find_all(body) {
        let (t, v) = (g(body, &hit, 1).to_vec(), g(body, &hit, 2).to_vec());
        if !["return", "goto", "else"].contains(&str_(&t).as_str()) {
            if tget(&types, &v).is_none() { types.push((v.clone(), t)); }
            if !decl_end.iter().any(|(k, _)| *k == v) { decl_end.push((v, opening + hit[1].unwrap())); }
        }
    }
    let mut elements: Vec<(Text, Text)> = vec![];
    for m in re(&format!(r"\bextern\s+(?:const\s+)?({IDENT})\s*\*\s*({IDENT})\s*\["), 0).find_all(&clean) {
        let (t, n) = (g(&clean, &m, 1).to_vec(), g(&clean, &m, 2).to_vec());
        match elements.iter_mut().find(|(k, _)| *k == n) { Some(e) => e.1 = t, None => elements.push((n, t)) }
    }
    let taken: BTreeSet<String> = re(IDENT, 0).find_all(&clean).iter().map(|m| str_(&clean[m[0].unwrap()..m[1].unwrap()])).collect();
    let mut result: Vec<Text> = vec![];
    let region = sl(&clean, opening, end);
    for line in re(r"^([ \t]*)(?=\S)", MULTILINE).find_all(region) {
        let at = opening + line[1].unwrap();
        let mut reads: Vec<Read> = vec![];
        let mut pos = at;
        while let Some(r) = read(&clean, source, pos, &types) {
            pos = r.end;
            reads.push(r);
            let rest = sl(&clean, pos, clean.len());
            if re(r"[ \t]*\n", 0).match_at(rest, 0).is_some() { pos += re(r"[ \t]*\n[ \t]*", 0).match_at(rest, 0).unwrap()[1].unwrap(); }
        }
        let uniq = |f: &dyn Fn(&Read) -> Text| reads.iter().map(f).collect::<BTreeSet<Text>>().len();
        if reads.len() < 2 || uniq(&|r| norm(&r.index)) != 1 || uniq(&|r| r.var.clone()) != reads.len() || uniq(&|r| r.sym.clone()) != reads.len() { continue; }
        if reads.iter().any(|r| reads.iter().any(|o| names(&r.index, &o.var))) { continue; }
        let top = loop_top(&clean, at, opening);
        if top < 0 { continue; }
        let top = declarations_end(&clean, top as usize).min(at);
        let indent = g(region, &line, 1).to_vec();
        let mut run_end = reads[reads.len() - 1].end;
        run_end += re(r"[ \t]*\n?", 0).match_at(sl(source, run_end, source.len()), 0).unwrap()[1].unwrap();
        let line_start = at - indent.len();
        let top_indent = { let s = sl(source, top, source.len()); let m = re(r"[ \t]*", 0).match_at(s, 0).unwrap(); s[..m[1].unwrap()].to_vec() };
        let first_decl = reads.iter().map(|r| decl_end.iter().find(|(k, _)| *k == r.var).unwrap().1).min().unwrap();
        let pad = {
            let ls = source[..first_decl.saturating_sub(1).min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let s = &source[ls..];
            let m = re(r"[ \t]*", 0).match_at(s, 0).unwrap();
            str_(&s[..m[1].unwrap()])
        };
        let ind = str_(&indent);
        let tl = str_(&top_indent);
        for (hi, hoist) in reads.iter().enumerate() {
            let mut local = taken.clone();
            let table = fresh(&format!("{}_table", str_(&hoist.var)), &mut local);
            let slots: Vec<String> = reads.iter().map(|r| fresh(&format!("{}_slot", str_(&r.var)), &mut local)).collect();
            let table_line = format!("{table} = {}{};\n", cast(hoist, &types, &elements), str_(&hoist.sym));
            let mut decls = format!("{pad}{} **{table};\n", str_(tget(&types, &hoist.var).unwrap()));
            for (i, r) in reads.iter().enumerate() { decls.push_str(&format!("{pad}{} **{};\n", str_(tget(&types, &r.var).unwrap()), slots[i])); }
            let mut second: Vec<usize> = vec![hi];
            second.extend((0..reads.len()).filter(|&i| i != hi));
            let firsts: Vec<usize> = (0..reads.len()).collect();
            for order in [&firsts, &second] {
                let mut run = String::new();
                for &i in order.iter() {
                    let r = &reads[i];
                    if i == hi { run.push_str(&format!("{ind}{} = &{table}[{}];\n", slots[i], str_(&r.index))); }
                    else { run.push_str(&format!("{ind}{} = {}&{}[{}];\n", slots[i], cast(r, &types, &elements), str_(&r.sym), str_(&r.index))); }
                }
                for &i in order.iter() {
                    let r = &reads[i];
                    let (var, slot, rest) = (str_(&r.var), &slots[i], str_(&r.rest));
                    run.push_str(&match r.kind {
                        0 => format!("{ind}{var} = *{slot};\n"),
                        1 => format!("{ind}{var} = *{slot} {rest};\n"),
                        _ => format!("{ind}{var} = &(*{slot})[{rest}];\n"),
                    });
                }
                for place in ["top", "run"] {
                    let edits: Vec<(usize, usize, Text)> = if place == "run" || top == line_start {
                        vec![(first_decl, first_decl, cs(&decls)), (line_start, run_end, cs(&format!("{ind}{table_line}{run}")))]
                    } else {
                        vec![(first_decl, first_decl, cs(&decls)), (top, top, cs(&format!("{tl}{table_line}"))), (line_start, run_end, cs(&run))]
                    };
                    let text = apply(source, &edits);
                    if text != source && !result.contains(&text) { result.push(text); }
                }
            }
        }
    }
    result
}

/// `rewrites(source, name)`.
pub fn rewrites(source: &[char], name: &[char]) -> Option<Vec<Text>> {
    let mut result = rewrites_one(source, name);
    if let Some(split) = split_initialisers(source, name)? {
        let more: Vec<Text> = rewrites_one(&split, name).into_iter().filter(|t| !result.contains(t)).collect();
        result.extend(more);
    }
    result.truncate(LIMIT);
    Some(result)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    Some(rewrites(source, name)?.into_iter().map(|t| (cs("loop_table_slot_pointers"), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_table_slot_pointers.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)])))
        }
        _ => None,
    }
}
