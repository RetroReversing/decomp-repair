//! loop_entry_reload.py: a do-while whose test variable is read before the loop and again at its end, written as the while.
//! `None` (keep the Python) only where `c_scan`'s walkers do (an index Python would raise on): never seen on real text.
use super::c_scan::{close, enclosing_block, header_before, normal, own_loop_statements};
use super::csource::{blank, find, grp, sl, strip, sub};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;

const FAMILY: &str = "loop_entry_reload";
const ID: &str = r"[A-Za-z_]\w*";
type S = Vec<char>;

fn constant() -> String { format!(r"{ID}\s*=\s*-?\w+\s*;") }

fn finditer(re: &Regex, t: &[char], start: usize, end: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..end.min(t.len())];
    let (mut out, mut pos, mut adv) = (vec![], start, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        out.push(c);
    }
    out
}

fn texts(re: &Regex, t: &[char]) -> Vec<S> {
    re.find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn rstrip_len(t: &[char]) -> usize { t.iter().rposition(|c| !py_isspace(*c)).map_or(0, |i| i + 1) }

fn opener(clean: &[char], closing: usize) -> isize {
    let mut depth = 0i64;
    for i in (0..=closing.min(clean.len().saturating_sub(1))).rev() {
        if clean[i] == '}' { depth += 1; } else if clean[i] == '{' {
            depth -= 1;
            if depth == 0 { return i as isize; }
        }
    }
    -1
}

/// `_end_statements(clean, v, end)`: `(start of `v = E;`, E, [constant statements after it])`.
fn end_statements(clean: &[char], v: &[char], end: usize) -> Option<(usize, S, Vec<S>)> {
    let c = constant();
    let re = rx(&[&cs(r"(?<![\w.>])("), &escape(v), &cs(r"\s*=\s*([^;{}=]+?)\s*;)((?:\s*"), &cs(&c), &cs(r")*)\s*$")], 0);
    let t = &clean[..end.min(clean.len())];
    let hit = re.search(t, 0)?;
    let e = strip(&t[hit[4].unwrap()..hit[5].unwrap()]).to_vec();
    let read = rx(&[&cs(r"^(?:\*\s*\(?\s*\w+\s*\)?|\w+\s*\[[^\]\n;]*\])$")], 0);
    let bad = rx(&[&cs(r"\+\+|--|\w\s*\(")], 0);
    if read.match_at(&e, 0).is_none() || bad.search(&t[hit[4].unwrap()..hit[5].unwrap()], 0).is_some() { return None; }
    let cre = rx(&[&cs(&c)], 0);
    Some((hit[2].unwrap(), e, texts(&cre, &t[hit[6].unwrap()..hit[7].unwrap()])))
}

fn if_header() -> Regex { rx(&[&cs(r"\bif\s*\([^;{}]*\)\s*$")], 0) }

/// `_unguarded`: `(start, end, statements)` of an `if (c) { S } else { S }` guard before `before`.
fn unguarded(clean: &[char], source: &[char], before: usize) -> Option<(usize, usize, S)> {
    let stop = rstrip_len(&clean[..before.min(clean.len())]);
    if stop == 0 || clean[stop - 1] != '}' { return None; }
    let else_open = opener(clean, stop - 1);
    if else_open < 0 { return None; }
    let else_open = else_open as usize;
    if rx(&[&cs(r"\belse\s*$")], 0).search(&clean[..else_open], 0).is_none() { return None; }
    let a = rstrip_len(&clean[..else_open]);
    let l = rstrip_len(&clean[..a.saturating_sub(4)]);
    if l == 0 || clean[l - 1] != '}' { return None; }
    let if_open = opener(clean, l - 1);
    if if_open < 0 { return None; }
    let if_open = if_open as usize;
    let h = if_header();
    let m = h.search(&clean[..if_open], 0)?;
    let first = sl(clean, if_open + 1, l - 1);
    let second = sl(clean, else_open + 1, stop - 1);
    if normal(first) != normal(second) { return None; }
    Some((m[0].unwrap(), stop, sl(source, if_open + 1, l - 1).to_vec()))
}

/// `_proved`: the first test `expr != 0` is taken. `None` where the c_scan walkers hand over.
fn proved(clean: &[char], loop_start: usize, lo: usize, v: &[char], expr: &[char]) -> Option<bool> {
    let mut block = enclosing_block(clean, loop_start as isize, lo as isize)?;
    let ifre = rx(&[&cs(r"if\s*\(\s*(.+?)\s*\)\Z")], DOTALL);
    let ptr = rx(&[&cs(r"\*\s*\(?\s*(\w+)\s*\)?\Z")], 0);
    let ne = rx(&[&cs(r"\s*!=\s*0$")], 0);
    while block >= 0 {
        let header = header_before(clean, block)?;
        if let Some(h) = ifre.match_at(&header, 0) {
            let cond0 = strip(grp(&header, &h, 1).unwrap()).to_vec();
            let cond = strip(&sub(&ne, &cond0, &[])).to_vec();
            if cond == v { return Some(true); }
            if let Some(p) = ptr.match_at(expr, 0) {
                let name = grp(expr, &p, 1).unwrap();
                let bre = rx(&[&cs(r"\b"), name, &cs(r"\s*=\s*(&?\s*\w+)\s*;")], 0);
                let seg = &clean[lo..(block as usize).max(lo)];
                for m in bre.find_all(seg) {
                    let base = strip(grp(seg, &m, 1).unwrap()).to_vec();
                    let bs: String = base.iter().collect();
                    let c: String = cond.iter().collect();
                    if c == format!("{bs}[0]") || c == format!("*{bs}") || c == format!("*({bs})") { return Some(true); }
                    if base.first() == Some(&'&') && cond == strip(&base[1..]) { return Some(true); }
                }
            }
        }
        block = enclosing_block(clean, block, lo as isize)?;
    }
    Some(false)
}

fn indent_of(t: &[char]) -> S {
    let re = rx(&[&cs(r"([ \t]*)$")], 0);
    let m = re.search(t, 0).unwrap();
    t[m[2].unwrap()..m[3].unwrap()].to_vec()
}

fn cat(parts: &[&[char]]) -> S { parts.iter().flat_map(|p| p.iter().copied()).collect() }

fn top_of_while(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Vec<S>> {
    let mut out = vec![];
    let wre = rx(&[&cs(r"\bwhile\s*\(")], 0);
    let brace_re = rx(&[&cs(r"\s*\{")], 0);
    let do_re = rx(&[&cs(r"\bdo\s*$")], 0);
    let c = constant();
    let cre = rx(&[&cs(&c)], 0);
    for hit in finditer(&wre, clean, opening, end) {
        let head_close = close(clean, hit[1].unwrap() as isize - 1, &cs("("), &cs(")"))?;
        let brace = if head_close >= 0 { brace_re.match_at(clean, head_close as usize + 1) } else { brace_re.match_at(clean, 0) };
        let Some(brace) = brace else { continue };
        if head_close < 0 || do_re.search(&clean[..hit[0].unwrap()], 0).is_some() { continue; }
        let body_open = brace[1].unwrap() - 1;
        let body_close = close(clean, body_open as isize, &cs("{"), &cs("}"))?;
        if body_close < 0 { continue; }
        let body_close = body_close as usize;
        if !own_loop_statements(clean, body_open as isize + 1, body_close as isize, &cs("continue"))?.is_empty() { continue; }
        let tre = rx(&[&cs(&format!(r"((?:\s*{c})+)\s*$"))], 0);
        let pre_re = rx(&[&cs(&format!(r"((?:{c}\s*)+)$"))], 0);
        let inner = &clean[body_open + 1..body_close];
        let (Some(tail), Some(pre)) = (tre.search(inner, 0), pre_re.search(&clean[..hit[0].unwrap()], 0)) else { continue };
        let tail_txt = &inner[tail[2].unwrap()..tail[3].unwrap()];
        let wanted: Vec<S> = texts(&cre, tail_txt).iter().map(|x| normal(x)).collect();
        let pre_txt = &clean[pre[2].unwrap()..pre[3].unwrap()];
        let pm = cre.find_all(pre_txt);
        let skip = pm.len().saturating_sub(wanted.len());
        let before = &pm[skip..];
        let got: Vec<S> = before.iter().map(|m| normal(&pre_txt[m[0].unwrap()..m[1].unwrap()])).collect();
        if got != wanted { continue; }
        let names: Vec<S> = wanted.iter().map(|w| strip(w.split(|&c| c == '=').next().unwrap()).to_vec()).collect();
        let after = &clean[body_close..end.min(clean.len())];
        if names.iter().any(|n| rx(&[&cs(r"(?<![\w.>])"), &escape(n), &cs(r"\b")], 0).search(after, 0).is_some()) { continue; }
        let indent = indent_of(&source[..hit[0].unwrap()]);
        let inner_ind = cat(&[&indent, &cs("  ")]);
        let (ts, te) = (body_open + 1 + tail[2].unwrap(), body_open + 1 + tail[3].unwrap());
        let mut top: S = vec![];
        for cc in texts(&cre, &source[ts..te]) {
            top.extend_from_slice(&inner_ind);
            top.extend(cc);
            top.push('\n');
        }
        let start = pre[2].unwrap() + before[0][0].unwrap();
        let mid = &source[body_open + 1..ts];
        let mid = {
            let a = mid.iter().position(|c| *c != '\n').unwrap_or(mid.len());
            let b = mid.iter().rposition(|c| *c != '\n').map_or(a, |i| i + 1).max(a);
            &mid[a..b]
        };
        out.push(cat(&[&source[..start], &source[hit[0].unwrap()..body_open + 1], &cs("\n"), &top, mid, &cs("\n"), &indent, &source[body_close..]]));
    }
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(S, S)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let do_re = rx(&[&cs(r"\bdo\s*\{")], 0);
    let while_re = rx(&[&cs(r"\s*while\s*\(\s*([^;{}]+?)\s*\)\s*;")], 0);
    let cond_re = rx(&[&cs(&format!(r"({ID})(?:\s*!=\s*0)?\Z"))], 0);
    let mut out: Vec<(S, S)> = vec![];
    for hit in finditer(&do_re, &clean, opening, span.1) {
        let body_open = hit[1].unwrap() - 1;
        let body_close = close(&clean, body_open as isize, &cs("{"), &cs("}"))?;
        let tail = if body_close > 0 { while_re.match_at(&clean, body_close as usize + 1) } else { None };
        let Some(tail) = tail else { continue };
        let body_close = body_close as usize;
        let cond_txt = strip(&clean[tail[2].unwrap()..tail[3].unwrap()]).to_vec();
        let Some(cond) = cond_re.match_at(&cond_txt, 0) else { continue };
        if !own_loop_statements(&clean, body_open as isize + 1, body_close as isize, &cs("continue"))?.is_empty() { continue; }
        let v = cond_txt[cond[2].unwrap()..cond[3].unwrap()].to_vec();
        let Some((end_at, expr, constants)) = end_statements(&clean, &v, body_close) else { continue };
        if end_at < body_open { continue; }
        let hs = hit[0].unwrap();
        let guard = unguarded(&clean, source, hs);
        let before;
        let start;
        if let Some(g) = &guard {
            let gb = blank(&g.2);
            before = end_statements(&gb, &v, rstrip_len(&g.2));
            if before.is_none() { continue; }
            start = g.0;
        } else {
            before = end_statements(&clean, &v, rstrip_len(&clean[..hs]));
            match &before { Some(b) => start = b.0, None => continue }
        }
        let before = before.unwrap();
        if before.1 != expr || before.2.iter().map(|c| normal(c)).collect::<Vec<_>>() != constants.iter().map(|c| normal(c)).collect::<Vec<_>>() { continue; }
        if !proved(&clean, start, opening, &v, &expr)? { continue; }
        let indent = indent_of(&source[..hs]);
        let inner = cat(&[&indent, &cs("  ")]);
        let body = {
            let b = sl(source, body_open + 1, end_at);
            b[..rstrip_len(b)].to_vec()
        };
        let mut text: S = vec![];
        if !constants.is_empty() {
            for c in &constants { text.extend_from_slice(&indent); text.extend_from_slice(strip(c)); text.push('\n'); }
            text = text[indent.len()..].to_vec();
        }
        let mut lp = cat(&[&indent, &cs("while ("), &expr, &cs(" != 0)\n"), &indent, &cs("{\n"), &inner, &v, &cs(" = "), &expr, &cs(";\n"), &body, &cs("\n")]);
        for c in &constants { lp.extend_from_slice(&inner); lp.extend_from_slice(strip(c)); lp.push('\n'); }
        lp.extend_from_slice(&indent);
        lp.push('}');
        let te = tail[1].unwrap();
        out.push((cs(FAMILY), cat(&[&source[..start], &text, &lp, &source[te..]])));
        let later = &clean[te.min(clean.len())..span.1.max(te.min(clean.len())).min(clean.len())];
        let any_read = constants.iter().any(|c| {
            let n = strip(c.split(|&x| x == '=').next().unwrap()).to_vec();
            rx(&[&cs(r"(?<![\w.>])"), &escape(&n), &cs(r"\b")], 0).search(later, 0).is_some()
        });
        if !constants.is_empty() && !any_read {
            let mut top: S = vec![];
            for c in &constants { top.extend_from_slice(&inner); top.extend_from_slice(strip(c)); top.push('\n'); }
            let lp = cat(&[&indent, &cs("while ("), &expr, &cs(" != 0)\n"), &indent, &cs("{\n"), &top, &inner, &v, &cs(" = "), &expr, &cs(";\n"), &body, &cs("\n"), &indent, &cs("}")]);
            out.push((cs(FAMILY), cat(&[&source[..start], &lp, &source[te..]])));
        }
    }
    for t in top_of_while(source, &clean, opening, span.1)? { out.push((cs(FAMILY), t)); }
    Some(out.into_iter().filter(|x| x.1 != source).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_entry_reload.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
