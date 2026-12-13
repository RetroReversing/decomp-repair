//! frame_struct_unwrap.py: a hand-built stack frame written as the plain locals the compiler spills.
//! `None` (keep the Python): a used member that is neither address-taken nor given a local (Python raises `KeyError`).
use super::{cs, escape, rx};
use crate::modules::csource::find;
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;
const ID: &str = r"[A-Za-z_]\w*";

fn re(p: &str, flags: u32) -> Regex {
    rx(&[&cs(p)], flags)
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    Some(&t[c[2 * n]?..c[2 * n + 1]?])
}
fn words(t: &[char]) -> Vec<Text> {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect()
}
fn spaced(w: &[Text]) -> Text {
    let mut out = vec![];
    for (i, x) in w.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.extend_from_slice(x);
    }
    out
}
fn without_volatile(kind: &[char]) -> Text {
    let v = cs("volatile");
    spaced(&words(kind).into_iter().filter(|w| *w != v).collect::<Vec<_>>())
}
fn has_sub(t: &[char], p: &[char]) -> bool {
    p.len() <= t.len() && (0..=t.len() - p.len()).any(|i| &t[i..i + p.len()] == p)
}
fn rfind_sub(t: &[char], p: &[char]) -> Option<usize> {
    if p.len() > t.len() { return None; }
    (0..=t.len() - p.len()).rev().find(|&i| &t[i..i + p.len()] == p)
}
fn replace_all(t: &[char], from: &[char], to: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if !from.is_empty() && t[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

type Member = (Text, Text, Text, bool);

/// `_members(text)`; `None` for anything this cannot read plainly (or no members).
fn members(text: &[char]) -> Option<Vec<Member>> {
    let member = re(&format!(r"^\s*([A-Za-z_][\w \t\*]*?)[ \t\*]*({ID})[ \t]*(\[[^\]]+\])?[ \t]*$\Z"), 0);
    let bad = re(r"\b(?:struct|union)\b|[{}()]", 0);
    let mut out = vec![];
    for part in text.split(|&c| c == ';') {
        if part.iter().all(|&c| py_isspace(c)) {
            continue;
        }
        let hit = member.search(part, 0);
        let Some(hit) = hit else { return None };
        if bad.search(part, 0).is_some() {
            return None;
        }
        let name = g(part, &hit, 2).unwrap();
        let cut = rfind_sub(part, name)?;
        let kind = spaced(&words(&part[..cut]));
        let array = g(part, &hit, 3).map(|a| a.to_vec()).unwrap_or_default();
        out.push((kind, name.to_vec(), array, part.contains(&'*')));
    }
    if out.is_empty() { None } else { Some(out) }
}

fn decl(kind: &[char], name: &[char]) -> Text {
    let kind = without_volatile(kind);
    if kind.last() == Some(&'*') { join(&[&kind, name]) } else { join(&[&kind, &cs(" "), name]) }
}

fn parameters(source: &[char], name: &[char], span: (usize, usize)) -> Vec<(Text, Text)> {
    let head = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\(")], 0).search(sl(source, span.0, span.1), 0);
    let Some(head) = head else { return vec![] };
    let start = span.0 + head[1].unwrap();
    let (mut depth, mut at) = (1, start);
    while at < source.len() && depth != 0 {
        match source[at] {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        at += 1;
    }
    let args = sl(source, start, at.saturating_sub(1));
    let comma = re(r",(?![^()]*\))", 0);
    let mut parts = vec![];
    let mut last = 0;
    for m in comma.find_all(args) {
        parts.push(&args[last..m[0].unwrap()]);
        last = m[1].unwrap();
    }
    parts.push(&args[last..]);
    let one = re(&format!(r"([\w \t\*]*?)({ID})\s*$"), 0);
    let mut out: Vec<(Text, Text)> = vec![];
    for part in parts {
        let part = crate::modules::csource::strip(part);
        if let Some(h) = one.search(part, 0) {
            let ty = g(part, &h, 1).unwrap();
            if !ty.iter().all(|&c| py_isspace(c)) {
                let nm = g(part, &h, 2).unwrap().to_vec();
                let ty = spaced(&words(&replace_all(ty, &cs("register"), &cs(" "))));
                match out.iter_mut().find(|(n, _)| *n == nm) {
                    Some(p) => p.1 = ty,
                    None => out.push((nm, ty)),
                }
            }
        }
    }
    out
}

/// `_assigned_once_from_parameter(text, local, parameters)`: (start, end, parameter).
fn assigned_once(text: &[char], local: &[char], params: &[(Text, Text)]) -> Option<(usize, usize, Text)> {
    let sets = rx(&[&cs(r"(?<![\w.>])"), &escape(local), &cs(&format!(r"\s*=(?!=)\s*({ID})\s*;"))], 0).find_all(text);
    if sets.len() != 1 {
        return None;
    }
    let src = g(text, &sets[0], 1).unwrap().to_vec();
    if !params.iter().any(|(n, _)| *n == src) {
        return None;
    }
    let alt = join(&[&escape(local), &cs("|"), &escape(&src)]);
    let writes = rx(
        &[
            &cs(r"(?<![\w.>])(?:"), &alt, &cs(r")\s*(?:=(?!=)|[-+*/|&^%]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*(?:"), &alt,
            &cs(r")\b|&\s*(?:"), &alt, &cs(r")\b"),
        ],
        0,
    );
    if writes.find_all(text).len() != 1 {
        return None;
    }
    Some((sets[0][0].unwrap(), sets[0][1].unwrap(), src))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let text = &source[span.0..span.1];
    let structure = re(&format!(r"^([ \t]*)(?:volatile[ \t]+)?struct\s*\{{([^{{}}]*)\}}[ \t]*({ID})[ \t]*;[ \t]*\n"), MULTILINE);
    let Some(hit) = structure.search(text, 0) else { return Some(vec![]) };
    let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
    let var = g(text, &hit, 3).unwrap().to_vec();
    let Some(mem) = members(g(text, &hit, 2).unwrap()) else { return Some(vec![]) };
    let rest = join(&[&text[..hs], &text[he..]]);
    let ve = escape(&var);
    if rx(&[&cs(r"(?&)\s*"), &ve, &cs(r"\b(?!\s*\.)")], 0).search(&rest, 0).is_some() {
        return Some(vec![]);
    }
    let mut used: Vec<Text> = vec![];
    let mut taken: Vec<Text> = vec![];
    for u in rx(&[&cs(r"((?&)\s*)?\b"), &ve, &cs(&format!(r"\s*\.\s*({ID})"))], 0).find_all(&rest) {
        let f = g(&rest, &u, 2).unwrap().to_vec();
        if !mem.iter().any(|m| m.1 == f) {
            return Some(vec![]);
        }
        used.push(f.clone());
        if u[2].is_some() {
            taken.push(f);
        }
    }
    let member_use = rx(&[&cs(r"\b"), &ve, &cs(&format!(r"\s*\.\s*{ID}"))], 0);
    let stripped = crate::modules::csource::sub(&member_use, &rest, &[]);
    if rx(&[&cs(r"\b"), &ve, &cs(r"\b(?!\s*\.)")], 0).search(&stripped, 0).is_some() {
        return Some(vec![]);
    }
    let whole = &text[hs..he];
    let others = join(&[&source[..span.0], &source[span.1..]]);
    let outside = join(&[&replace_all(text, whole, &[]), &others]);
    let mut local_names: Vec<(Text, Text)> = vec![];
    let mut locals: Vec<(Text, Text)> = vec![];
    for (kind, field, array, _) in &mem {
        if taken.contains(field) || !used.contains(field) {
            continue;
        }
        if !array.is_empty() {
            return Some(vec![]);
        }
        let wanted = if rx(&[&cs(r"\b"), &escape(field), &cs(r"\b")], 0).search(&outside, 0).is_none() {
            field.clone()
        } else {
            join(&[&var, &cs("_"), field])
        };
        match local_names.iter_mut().find(|(f, _)| f == field) {
            Some(p) => p.1 = wanted.clone(),
            None => local_names.push((field.clone(), wanted.clone())),
        }
        locals.push((without_volatile(kind), wanted));
    }
    let kept: Vec<(&Text, &Text, &Text)> = mem.iter().filter(|m| taken.contains(&m.1)).map(|m| (&m.0, &m.1, &m.2)).collect();
    let dropped = mem.iter().any(|m| !used.contains(&m.1));
    let vol = cs("volatile");
    if locals.is_empty() && !dropped && !kept.iter().any(|k| has_sub(k.0, &vol)) {
        return Some(vec![]);
    }
    let mut body: Text = vec![];
    let mut at = 0;
    for u in rx(&[&cs(r"\b"), &ve, &cs(&format!(r"\s*\.\s*({ID})"))], 0).find_all(&rest) {
        body.extend_from_slice(&rest[at..u[0].unwrap()]);
        let f = g(&rest, &u, 1).unwrap();
        if taken.iter().any(|t| t == f) {
            body.extend(join(&[&var, &cs("."), f]));
        } else {
            let (_, l) = local_names.iter().find(|(n, _)| n == f)?;
            body.extend_from_slice(l);
        }
        at = u[1].unwrap();
    }
    body.extend_from_slice(&rest[at..]);
    let indent = g(text, &hit, 1).unwrap();
    let mut declarations: Text = vec![];
    if !kept.is_empty() {
        declarations.extend(join(&[indent, &cs("struct\n"), indent, &cs("{\n")]));
        for (kind, field, array) in &kept {
            declarations.extend(join(&[indent, &cs("  "), &decl(kind, field), array, &cs(";\n")]));
        }
        declarations.extend(join(&[indent, &cs("} "), &var, &cs(";\n")]));
    }
    for (kind, local) in &locals {
        declarations.extend(join(&[indent, &decl(kind, local), &cs(";\n")]));
    }
    let phantom = re(&format!(r"^[ \t]*(?:{ID}[ \t\*]+)+({ID})\[[^\]]+\];[ \t]*\n"), MULTILINE);
    let mut phantoms = vec![];
    for d in phantom.find_all(&body) {
        let n = g(&body, &d, 1).unwrap();
        if rx(&[&cs(r"\b"), &escape(n), &cs(r"\b")], 0).find_all(&body).len() == 1 {
            phantoms.push((d[0].unwrap(), d[1].unwrap()));
        }
    }
    let mut child_body = body.clone();
    for (s, e) in phantoms.iter().rev() {
        child_body = join(&[&child_body[..*s], &child_body[*e..]]);
    }
    let cut = hs.min(child_body.len());
    let child = join(&[&child_body[..cut], &declarations, &child_body[cut..]]);
    let mut out = vec![(cs("frame_struct_unwrap"), join(&[&source[..span.0], &child, &source[span.1..]]))];
    let params = parameters(source, name, span);
    let mut folded = false;
    let mut fold_body = child;
    let wide = re(r"^(?:s32|u32|int|unsigned int|unsigned)\Z", 0);
    let width = |t: &[char]| wide.search(t, 0).is_some() || t.contains(&'*');
    for (kind, local) in &locals {
        let Some((s, e, param)) = assigned_once(&fold_body, local, &params) else { continue };
        let ptype = &params.iter().find(|(n, _)| *n == param).unwrap().1;
        if !(width(kind) && width(ptype)) {
            continue;
        }
        folded = true;
        fold_body = join(&[&fold_body[..s], &fold_body[e..]]);
        let decl_re = rx(&[&cs(r"^[ \t]*"), &escape(kind), &cs(r"[ \t]+"), &escape(local), &cs(r";[ \t]*\n")], MULTILINE);
        fold_body = crate::modules::csource::sub(&decl_re, &fold_body, &[]);
        let use_re = rx(&[&cs(r"(?<![\w.>])"), &escape(local), &cs(r"\b")], 0);
        fold_body = crate::modules::csource::sub(&use_re, &fold_body, &param);
    }
    if folded {
        out.push((cs("frame_struct_param_fold"), join(&[&source[..span.0], &fold_body, &source[span.1..]])));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_struct_unwrap.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
