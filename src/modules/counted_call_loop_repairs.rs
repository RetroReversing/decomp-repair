//! counted_call_loop_repairs.py: m2c's counted search loop around a call, written as the `for` loop it came from.
use super::csource::{blank, find, strip, sub};
use super::m2cfix::split_top_level;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::cs;
use crate::pyre::Regex;

type Text = Vec<char>;
const FAMILY: &str = "counted_call_loop";
const IDENT: &str = r"[A-Za-z_]\w*";

fn shape() -> Regex {
    re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<i>{IDENT}) = 0;[ \t]*\n[ \t]*(?P<arg>{IDENT}) = 0 & 0x(?P<mask>FFFF|FF);[ \t]*\n[ \t]*(?P<loop>{IDENT}):[ \t]*\n[ \t]*(?P=i) \+= 1;[ \t]*\n[ \t]*if \((?P<call>[^\n]*?) == 0\) \{{[ \t]*\n[ \t]*(?P=arg) = (?P=i) & 0x(?P=mask);[ \t]*\n[ \t]*if \(\(u32\) \((?P=i) & 0x(?P=mask)\) >= (?P<limit>0x[0-9A-Fa-f]+|\d+)U?\) \{{[ \t]*\n[ \t]*return (?P<left>[^;\n]+);[ \t]*\n[ \t]*\}}[ \t]*\n[ \t]*goto (?P=loop);[ \t]*\n[ \t]*\}}[ \t]*\n[ \t]*return (?P<found>[^;\n]+);[ \t]*\n"
    ))
}

fn loop_form() -> Regex {
    re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<i>{IDENT}) = 0;[ \t]*\n[ \t]*(?P<arg>{IDENT}) = 0 & 0x(?P<mask>FFFF|FF);[ \t]*\n[ \t]*for \(;;\) \{{[ \t]*\n[ \t]*(?P=i) \+= 1;[ \t]*\n[ \t]*if \((?P<call>[^\n]*?) != 0\) \{{[ \t]*\n[ \t]*break;[ \t]*\n[ \t]*\}}[ \t]*\n[ \t]*(?P=arg) = (?P=i) & 0x(?P=mask);[ \t]*\n[ \t]*if \(\(u32\) \((?P=i) & 0x(?P=mask)\) >= (?P<limit>0x[0-9A-Fa-f]+|\d+)U?\) \{{[ \t]*\n[ \t]*return (?P<left>[^;\n]+);[ \t]*\n[ \t]*\}}[ \t]*\n[ \t]*\}}[ \t]*\n[ \t]*return (?P<found>[^;\n]+);[ \t]*\n"
    ))
}

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// `_widen_prototype(text, call, counter, kind)`: `None` when the Python raises (a call without its `)`).
fn widen_prototype(text: &[char], call: &[char], counter: &[char], kind: &str) -> Option<Text> {
    let Some(callee) = re(&format!(r"\s*({IDENT})\s*\(")).match_at(call, 0) else { return Some(text.to_vec()) };
    let open = call.iter().position(|&c| c == '(').unwrap();
    let last = call.iter().rposition(|&c| c == ')')?;
    let args = split_top_level(slice(call, open + 1, last));
    let position = args.iter().position(|a| strip(a) == counter);
    let proto = re_m(&format!(r"^([^\n;{{}}]*\b{}\s*\()([^()]*)(\)\s*;)", s(group(call, &callee, 1)))).search(text, 0);
    let (Some(position), Some(proto)) = (position, proto) else { return Some(text.to_vec()) };
    let mut params = split_top_level(group(text, &proto, 2));
    if position >= params.len() {
        return Some(text.to_vec());
    }
    let current = strip(&params[position]).to_vec();
    if !["u8", "s8", "char", "unsigned char"].iter().any(|k| current == cs(k)) {
        return Some(text.to_vec());
    }
    params[position] = if kind != "u8" { cs(kind) } else { current };
    let (a, b) = span(&proto, 2);
    let mut out = text[..a].to_vec();
    out.extend(params.iter().map(|p| strip(p).to_vec()).collect::<Vec<_>>().join(&cs(", ")[..]));
    out.extend_from_slice(&text[b..]);
    Some(out)
}

/// `variants(source, name)`. `None`: the Python raises (`_widen_prototype` on a call with no `)`).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let mut result: Vec<(String, Text)> = vec![];
    // (match, group numbers: i, arg, mask, loop-or-none, call, limit, left, found, indent)
    let mut hits: Vec<(Vec<Option<usize>>, bool)> = finditer(&shape(), &clean, opening, end).into_iter().map(|m| (m, true)).collect();
    hits.extend(finditer(&loop_form(), &clean, opening, end).into_iter().map(|m| (m, false)));
    let declarations = re_m(r"^[ \t]*(?![ \t])(?!(?:return|goto|break|continue)\b)[\w ]+?[\s*]+\w+\s*;[ \t]*$");
    for (hit, with_loop) in &hits {
        // group numbers in each form
        let (g_indent, g_i, g_arg, g_mask) = (1, 2, 3, 4);
        let (g_loop, g_call, g_limit, g_left, g_found) = if *with_loop { (5, 6, 7, 8, 9) } else { (0, 5, 6, 7, 8) };
        let (i, arg) = (group(&clean, hit, g_i), group(&clean, hit, g_arg));
        let body = slice(&clean, opening, end);
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let mut rest = slice(body, 0, hs - opening).to_vec();
        rest.extend_from_slice(&body[(he - opening).min(body.len())..]);
        let rest = sub(&declarations, &rest, &[]);
        if re(&format!(r"\b(?:{}|{})\b", s(i), s(arg))).search(&rest, 0).is_some() {
            continue;
        }
        if *with_loop && re(&format!(r"\bgoto\s+{}\s*;", s(group(&clean, hit, g_loop)))).find_all(body).len() != 1 {
            continue;
        }
        let (cs_, ce) = span(hit, g_call);
        let call = &source[cs_..ce];
        let arg_re = re(&format!(r"\b{}\b", s(arg)));
        if arg_re.find_all(call).len() != 1 || re(&format!(r"\b{}\b", s(i))).search(call, 0).is_some() {
            continue;
        }
        let call = sub(&arg_re, call, i);
        let indent = group(&clean, hit, g_indent);
        let mut inner = indent.to_vec();
        inner.extend(cs("    "));
        let kind = if group(&clean, hit, g_mask) == cs("FFFF") { "u16" } else { "u8" };
        let mut lp: Text = vec![];
        for part in [
            indent, &cs("for ("), i, &cs(" = 0; "), i, &cs(" < "), group(&clean, hit, g_limit), &cs("; "), i, &cs("++) {\n"),
            &inner, &cs("if ("), &call, &cs(" != 0) {\n"),
            &inner, &cs("    return "), strip(group(&clean, hit, g_found)), &cs(";\n"),
            &inner, &cs("}\n"),
            indent, &cs("}\n"),
            indent, &cs("return "), strip(group(&clean, hit, g_left)), &cs(";\n"),
        ] {
            lp.extend_from_slice(part);
        }
        let mut text = source[..hs].to_vec();
        text.extend_from_slice(&lp);
        text.extend_from_slice(&source[he..]);
        // the counter takes the mask's width; the copy goes
        let counter_decl = re_m(&format!(r"^([ \t]*)[\w ]+?\s+{}\s*;", s(i))).search(&text, 0);
        if let Some(m) = counter_decl {
            let mut t = text[..m[0].unwrap()].to_vec();
            t.extend_from_slice(group(&text, &m, 1));
            t.extend(cs(kind));
            t.push(' ');
            t.extend_from_slice(i);
            t.push(';');
            t.extend_from_slice(&text[m[1].unwrap()..]);
            text = t;
        }
        if let Some(m) = re_m(&format!(r"^[ \t]*[\w ]+?\s+{}\s*;[ \t]*\n", s(arg))).search(&text, 0) {
            let mut t = text[..m[0].unwrap()].to_vec();
            t.extend_from_slice(&text[m[1].unwrap()..]);
            text = t;
        }
        result.push((FAMILY.to_string(), widen_prototype(&text, &call, i, kind)?));
    }
    result.truncate(2);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counted_call_loop_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[fmt_s(f), s_(t)])),
        }),
        _ => None,
    }
}
fn fmt_s(f: &str) -> String {
    super::fmt::s(&f.chars().collect::<Vec<_>>())
}
fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
