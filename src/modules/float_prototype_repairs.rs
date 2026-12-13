//! float_prototype_repairs.py: a float parameter in the prototype of a callee m2c declared without parameters.
//! Complete for every argument; where the Python raises (a call whose bracket never closes) the answer is `ni`.
use super::csource::{blank, find};
use super::m2cfix::split_top_level;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::wave3_m_util::{find_ch, fullmatch, rfind_ch, strip};
use super::cs;
use std::collections::HashMap;

type Text = Vec<char>;
type Types = HashMap<Text, Text>;

const FAMILY: &str = "float_prototype";
const IDENT: &str = r"[A-Za-z_]\w*";

fn txt(t: &[char]) -> String { t.iter().collect() }
fn is_float(t: &[char]) -> bool { t == ['f', '3', '2'] || txt(t) == "float" }
fn is_double(t: &[char]) -> bool { txt(t) == "f64" || txt(t) == "double" }
fn is_ident(t: &[char]) -> bool { fullmatch(&[&cs(IDENT)], 0, t).is_some() }

/// `_declared_types(text)`.
fn declared_types(t: &[char]) -> Types {
    let pat = re_m(&format!(r"(?:^|[,(;{{]\s*)\s*((?:unsigned\s+|signed\s+|const\s+)?{IDENT})((?:\s*\*)*)\s*({IDENT})\s*(?=[,;)=\[])"));
    let mut types = Types::new();
    for m in finditer(&pat, t, 0, t.len()) {
        let ty = group(t, &m, 1);
        if !["return", "goto", "case", "else", "do", "sizeof"].contains(&txt(ty).as_str()) {
            let mut v = ty.to_vec();
            v.extend(group(t, &m, 2).iter().filter(|&&c| c != ' '));
            types.insert(group(t, &m, 3).to_vec(), v);
        }
    }
    types
}

/// `_whole(text)`.
fn whole(t: &[char]) -> bool {
    if fullmatch(&[&cs(&format!(r"(?&)?\s*{IDENT}"))], 0, t).is_some() { return true; }
    t.first() == Some(&'(') && close(t, 0, '(', ')') == Some(t.len())
}

/// `_float_load(arg)`.
fn float_load(arg: &[char]) -> bool {
    if let Some(f) = re(r"M2C_FIELD\s*\(").match_at(arg, 0) {
        return close(arg, f[1].unwrap() - 1, '(', ')') == Some(arg.len())
            && re(r",\s*(?:f32|float)\s*\*\s*,[^,]*\)$").search(arg, 0).is_some();
    }
    if arg.first() != Some(&'*') { return false; }
    let mut rest = strip(&arg[1..]).to_vec();
    if rest.first() == Some(&'(') && close(&rest, 0, '(', ')') == Some(rest.len()) {
        rest = strip(&rest[1..rest.len() - 1]).to_vec();
    }
    match re(r"\(\s*(?:volatile\s+)?(?:f32|float)\s*\*\s*\)\s*").match_at(&rest, 0) {
        Some(c) => whole(&rest[c[1].unwrap()..]),
        None => false,
    }
}

/// `_argument_type(arg, types)`.
fn argument_type(arg: &[char], types: &Types) -> Option<Text> {
    let arg = strip(arg);
    if let Some(c) = re(r"\(\s*(f32|float|f64|double)\s*\)").match_at(arg, 0) {
        return Some(cs(if is_float(group(arg, &c, 1)) { "f32" } else { "f64" }));
    }
    if fullmatch(&[&cs(r"-?\d+\.\d*(?:[eE][-+]?\d+)?f")], 0, arg).is_some() { return Some(cs("f32")); }
    if is_ident(arg) { return types.get(arg).cloned(); }
    if float_load(arg) { return Some(cs("f32")); }
    None
}

/// `_retype_param(source, name, param, kind)`; `None` when the Python raises.
fn retype_param(source: &[char], name: &[char], param: &[char], kind: &str) -> Option<Text> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = find_ch(&clean, '{', span.0, span.1)?;
    let head = &source[span.0..opening];
    let pat = re(&format!(r"(?:unsigned\s+|signed\s+)?{IDENT}\s+{}\b", txt(param)));
    let mut out = source[..span.0].to_vec();
    match pat.search(head, 0) {
        Some(m) => {
            out.extend_from_slice(&head[..m[0].unwrap()]);
            out.extend(cs(&format!("{kind} {}", txt(param))));
            out.extend_from_slice(&head[m[1].unwrap()..]);
        }
        None => out.extend_from_slice(head),
    }
    out.extend_from_slice(&source[opening..]);
    Some(out)
}

/// `variants(source, name)`; `None` when the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span.0, span.1) else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let outside = &clean[..span.0];
    let signature = &clean[span.0..opening];
    // `signature[rfind('(') + 1:rfind(')')]` with Python's -1 for "absent"
    let a = rfind_ch(signature, '(', 0, signature.len()).map_or(0, |p| p + 1) as isize;
    let b = rfind_ch(signature, ')', 0, signature.len()).map_or(-1, |p| p as isize);
    let n = signature.len() as isize;
    let bb = if b < 0 { (b + n).max(0) } else { b.min(n) };
    let params_text: Text = if a < bb { signature[a as usize..bb as usize].to_vec() } else { vec![] };
    let mut wrapped = cs("(");
    wrapped.extend(&params_text);
    wrapped.push(')');
    let params = declared_types(&wrapped);
    let mut types = params.clone();
    for (k, v) in declared_types(&clean[opening..end]) { types.insert(k, v); }
    let body = &clean[opening..end];
    let mut result: Vec<(Text, Text)> = vec![];
    let decl_re = re_m(&format!(r"^[ \t]*((?:extern\s+)?(?:unsigned\s+|signed\s+)?{IDENT}(?:\s*\*)*)\s*({IDENT})\s*\(\s*\)\s*;"));
    for decl in finditer(&decl_re, outside, 0, outside.len()) {
        let callee = group(outside, &decl, 2);
        let mut calls: Vec<Vec<Text>> = vec![];
        let call_re = re(&format!(r"\b{}\s*\(", txt(callee)));
        for call in call_re.find_all(body) {
            let paren = opening + call[1].unwrap() - 1;
            let closing = close(&clean, paren, '(', ')')?;
            let inner = &clean[paren + 1..closing - 1];
            calls.push(if strip(inner).is_empty() { vec![] } else { split_top_level(inner).iter().map(|a| strip(a).to_vec()).collect() });
        }
        if calls.is_empty() || calls.iter().any(|c| c.len() != calls[0].len()) || calls[0].is_empty() { continue; }
        let arity = calls[0].len();
        let (mut kinds, mut promote): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
        let mut broke = false;
        for i in 0..arity {
            let seen: Vec<Option<Text>> = calls.iter().map(|c| argument_type(&c[i], &types)).collect();
            if seen.iter().flatten().any(|t| is_double(t)) { broke = true; break; }
            if seen.iter().flatten().any(|t| is_float(t)) {
                kinds.push(cs("f32"));
                for c in &calls {
                    if is_ident(&c[i]) {
                        if let Some(t) = params.get(&c[i]) {
                            let s = txt(t);
                            if s.starts_with("s32") || s.starts_with("int") || s.starts_with("u32") { promote.push(c[i].clone()); }
                        }
                    }
                }
            } else {
                let k = if is_ident(&calls[0][i]) { types.get(&calls[0][i]).filter(|t| !t.is_empty()).cloned() } else { None };
                kinds.push(k.unwrap_or_else(|| cs("s32")));
            }
        }
        if broke || !kinds.iter().any(|k| k == &cs("f32")) { continue; }
        let at = decl[4].unwrap();
        let paren = find_ch(&clean, '(', at, clean.len())?;
        let join = |ks: &[Text]| -> Text { ks.join(&cs(", ")[..]) };
        let mut proto = source[..paren + 1].to_vec();
        proto.extend(join(&kinds));
        let shut = find_ch(&clean, ')', paren, clean.len())?;
        proto.extend_from_slice(&source[shut..]);
        result.push((cs(FAMILY), proto.clone()));
        let mut uniq: Vec<Text> = vec![];
        for p in &promote { if !uniq.contains(p) { uniq.push(p.clone()); } }
        let mine: Vec<Text> = uniq.into_iter().filter(|p| {
            let n = re(&format!(r"(?<![\w.>]){}\b", txt(p))).find_all(body).len();
            n == calls.iter().map(|c| c.iter().filter(|x| *x == p).count()).sum::<usize>()
        }).collect();
        if !mine.is_empty() {
            let mut floated = proto;
            for p in &mine { floated = retype_param(&floated, name, p, "f32")?; }
            for (i, k) in kinds.iter_mut().enumerate() {
                if calls.iter().any(|c| mine.contains(&c[i])) { *k = cs("f32"); }
            }
            let fc = blank(&floated);
            let paren = find_ch(&fc, '(', decl[4].unwrap(), fc.len())?;
            let shut = find_ch(&fc, ')', paren, fc.len())?;
            let mut t = floated[..paren + 1].to_vec();
            t.extend(join(&kinds));
            t.extend_from_slice(&floated[shut..]);
            result.push((cs(FAMILY), t));
        }
    }
    let _ = slice;
    result.truncate(4);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_prototype_repairs.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
