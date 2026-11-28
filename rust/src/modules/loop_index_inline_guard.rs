//! loop_index_inline_guard.py: a masked loop index kept in a local, and the identical-arm guard around the body.
//! `None` (keep the Python): inputs where the Python raises (`inner[first_end + 1:]` with an unclosed brace, or no `do`
//! left in the rewritten text); both need unbalanced braces and do not occur in balanced C.
use super::{cs, escape, rx};
use crate::modules::csource;
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const ID: &str = r"[A-Za-z_]\w*";
const LIMIT_GLOBALS: usize = 3;

fn re(p: &str, f: u32) -> Regex { rx(&[&cs(p)], f) }
fn join(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn g<'a>(t: &'a [char], c: &Caps, n: usize) -> &'a [char] { csource::grp(t, c, n).unwrap() }
fn gs(t: &[char], c: &Caps, n: usize) -> String { g(t, c, n).iter().collect() }
fn sl(t: &[char], a: usize, b: usize) -> &[char] { csource::sl(t, a, b) }
fn strip(t: &[char]) -> &[char] { csource::strip(t) }
fn lstrip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    &t[a..]
}
fn all_from(r: &Regex, t: &[char], start: usize) -> Vec<Caps> {
    let (mut out, mut pos) = (vec![], start);
    while let Some(c) = r.search(t, pos) {
        pos = c[1].unwrap();
        if c[0] == c[1] { pos += 1; }
        out.push(c);
    }
    out
}

fn close(text: &[char], open_index: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in open_index..text.len() {
        if text[i] == '{' { depth += 1 }
        if text[i] == '}' { depth -= 1 }
        if depth == 0 { return Some(i); }
    }
    None
}

fn statements(text: &[char]) -> Option<Vec<Text>> {
    if re(r"[{}]|\b(?:if|else|do|while|for|switch|goto|return|break|continue)\b", 0).search(text, 0).is_some() { return None; }
    let parts: Vec<Text> = text.split(|&c| c == ';').map(|p| strip(p).to_vec()).collect();
    if !parts[parts.len() - 1].is_empty() { return None; }
    Some(parts[..parts.len() - 1].iter().filter(|p| !p.is_empty()).cloned().collect())
}

struct Arm { index: Text, counter: Text, mask: Text, statements: Vec<Text> }

fn arm_rewrite(st: &[Text]) -> Option<Arm> {
    if st.len() < 3 { return None; }
    let inc = re(&format!(r"(?:({ID})\s*\+=\s*1|({ID})\s*=\s*\2\s*\+\s*1)\Z"), 0).match_at(&st[0], 0)?;
    let last = re(&format!(r"(?:({ID})\s*=\s*\(?\s*({ID})\s*&\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)?)\Z"), 0).match_at(&st[st.len() - 1], 0)?;
    let counter = match g_opt(&st[0], &inc, 1) { Some(c) => c, None => g(&st[0], &inc, 2) }.to_vec();
    let lastt = &st[st.len() - 1];
    let (index, lcounter, mask) = (g(lastt, &last, 1).to_vec(), g(lastt, &last, 2), g(lastt, &last, 3).to_vec());
    let middle = &st[1..st.len() - 1];
    if lcounter != &counter[..] || index == counter { return None; }
    let (is, cs_) = (index.iter().collect::<String>(), counter.iter().collect::<String>());
    let ire = re(&format!(r"\b{is}\b"), 0);
    let cre = re(&format!(r"\b{cs_}\b"), 0);
    if !middle.iter().any(|s| ire.search(s, 0).is_some()) || middle.iter().any(|s| cre.search(s, 0).is_some()) { return None; }
    let masked = format!("{cs_} & {}", mask.iter().collect::<String>());
    let bracket = re(&format!(r"\[\s*{is}\s*\]"), 0);
    let mut rewritten = vec![];
    for s in middle {
        let s1 = csource::sub(&bracket, s, &cs(&format!("[{masked}]")));
        rewritten.push(csource::sub(&ire, &s1, &cs(&format!("({masked})"))));
    }
    rewritten.push(st[0].clone());
    Some(Arm { index, counter, mask, statements: rewritten })
}

fn g_opt<'a>(t: &'a [char], c: &Caps, n: usize) -> Option<&'a [char]> { csource::grp(t, c, n) }

fn globals(clean: &[char], span: (usize, usize), header: &[char]) -> Vec<Text> {
    let hay = join(&[header, &cs("\n"), clean]);
    let scal = re(&format!(r"extern\s+(?:volatile\s+)?(?:const\s+)?(?:s|u)(?:8|16|32)\s+({ID})\s*;"), 0);
    let scalars: Vec<Text> = scal.find_all(&hay).iter().map(|m| g(&hay, m, 1).to_vec()).collect();
    let mut found: Vec<Text> = vec![];
    let region = sl(clean, span.0, span.1);
    for hit in re(&format!(r"^\s*({ID})\s*=[^=]"), MULTILINE).find_all(region) {
        let n = g(region, &hit, 1).to_vec();
        if scalars.contains(&n) && !found.contains(&n) { found.push(n); }
    }
    found
}

/// `variants(source, name, header='')`; `header` `None` is the Python's `None` (its `+` raises: `None` answer).
pub fn variants(source: &[char], name: &[char], header: Option<&[char]>) -> Option<Vec<(Text, Text)>> {
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let limited = &clean[..span.1];
    let if_rx = re(&format!(r"if\s*\(\s*({ID})\s*\)\s*\{{"), 0);
    for d in all_from(&re(r"\bdo\s*\{", 0), limited, span.0) {
        let (do_start, do_end) = (d[0].unwrap(), d[1].unwrap());
        let Some(end) = close(&clean, do_end - 1) else { continue };
        if end == 0 { continue; }
        if re(r"\s*while\s*\(", 0).match_at(sl(&clean, end + 1, clean.len()), 0).is_none() { continue; }
        let body = (do_end, end);
        let inner = &clean[body.0..body.1];
        let guard = if_rx.match_at(lstrip(inner), 0);
        let arms: Vec<(usize, usize)>;
        if guard.is_some() {
            let first = inner.iter().position(|&c| c == '{').unwrap();
            let first_end = close(inner, first)?;
            let Some(after) = re(r"\s*else\s*\{", 0).match_at(&inner[first_end + 1..], 0) else { continue };
            let second = first_end + 1 + after[1].unwrap() - 1;
            let Some(second_end) = close(inner, second) else { continue };
            if !strip(&inner[second_end + 1..]).is_empty() || !lstrip(&inner[..first]).starts_with(&['i', 'f']) { continue; }
            arms = vec![(body.0 + first + 1, body.0 + first_end), (body.0 + second + 1, body.0 + second_end)];
        } else {
            arms = vec![body];
        }
        let mut rewrites: Vec<Arm> = vec![];
        for &(a, b) in &arms {
            let st = statements(&clean[a..b]);
            let rewrite = match st { Some(s) if !s.is_empty() => arm_rewrite(&s), _ => None };
            match rewrite { Some(r) => rewrites.push(r), None => { rewrites.clear(); break; } }
        }
        if rewrites.is_empty() { continue; }
        if !rewrites.iter().all(|r| r.index == rewrites[0].index && r.counter == rewrites[0].counter && r.mask == rewrites[0].mask) { continue; }
        let (index, counter, mask) = (rewrites[0].index.clone(), rewrites[0].counter.clone(), rewrites[0].mask.clone());
        let (is, cs_) = (index.iter().collect::<String>(), counter.iter().collect::<String>());
        let pre_rx = re(&format!(r"^[^\S\n]*{is}\s*=\s*\(?\s*{cs_}\s*&\s*{}\s*\)?\s*;[^\S\n]*\n", escape(&mask).iter().collect::<String>()), MULTILINE);
        let pre = pre_rx.search(&clean[..do_start], 0);
        let ire = re(&format!(r"\b{is}\b"), 0);
        let pre_all = ire.find_all(sl(&clean, span.0, span.1)).len();
        let decl_rx = re(&format!(r"^[^\S\n]*(?:s|u)(?:8|16|32)\s+{is}\s*;[^\S\n]*\n"), MULTILINE);
        let declaration = decl_rx.search(sl(&clean, span.0, do_start), 0);
        let expected = 1 + declaration.is_some() as usize + arms.iter().map(|&(a, b)| ire.find_all(sl(&clean, a, b)).len()).sum::<usize>();
        let Some(pre) = pre else { continue };
        if pre_all != expected || pre[0].unwrap() < span.0 { continue; }
        let mut result: Vec<(Text, Text)> = vec![];
        let ls = source[..arms[0].0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let lead = re(r"[^\S\n]*", 0).match_at(&source[ls..], 0).unwrap();
        let mut indent = source[ls..ls + lead[1].unwrap()].to_vec();
        indent.extend(cs("  "));
        let mut pieces: Vec<(usize, usize, Text)> = vec![];
        for (&(a, b), arm) in arms.iter().zip(&rewrites) {
            let mut t = cs("\n");
            t.extend(arm.statements.iter().map(|s| join(&[&indent, s, &cs(";")])).collect::<Vec<_>>().join(&'\n'));
            t.extend(cs("\n"));
            t.extend_from_slice(&indent[..indent.len() - 2]);
            pieces.push((a, b, t));
        }
        let mut text = source.to_vec();
        pieces.sort_by(|a, b| b.cmp(a));
        for (a, b, new) in pieces { text = join(&[&text[..a], &new, &text[b..]]); }
        text = join(&[&text[..pre[0].unwrap()], &text[pre[1].unwrap()..]]);
        if let Some(dc) = &declaration {
            text = join(&[sl(&text, 0, span.0 + dc[0].unwrap()), sl(&text, span.0 + dc[1].unwrap(), text.len())]);
        }
        result.push((cs("loop_index_inline"), text.clone()));
        if let Some(gd) = &guard {
            let lead = lstrip(inner);
            let cond = gs(lead, gd, 1);
            let condition = re(&format!(r"(\bif\s*\(\s*){cond}(\s*\))"), 0);
            let in_source = condition.search(source, body.0);
            let dopos = (0..text.len().saturating_sub(1)).skip(span.0).find(|&i| text[i] == 'd' && text[i + 1] == 'o')?;
            let in_inlined = condition.search(&text, dopos);
            for gn in globals(&clean, span, header?).into_iter().take(LIMIT_GLOBALS) {
                let gname: String = gn.iter().collect();
                if gname == cond { continue; }
                let (Some(is_), Some(ii)) = (&in_source, &in_inlined) else { continue };
                result.push((cs("identical_guard_global"), join(&[&source[..is_[0].unwrap()], g(source, is_, 1), &gn, g(source, is_, 2), &source[is_[1].unwrap()..]])));
                result.push((cs("loop_index_inline_guard"), join(&[&text[..ii[0].unwrap()], g(&text, ii, 1), &gn, g(&text, ii, 2), &text[ii[1].unwrap()..]])));
            }
        }
        return Some(result);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_index_inline_guard.variants" => {
            let header = if a.get(2).is_none_or(|x| *x == "none") { None } else { Some(text(a[2])) };
            let Some(r) = variants(&text(a[0]), &text(a[1]), header.as_deref()) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)])))
        }
        _ => None,
    }
}
