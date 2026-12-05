//! branch_call_support.py: conservative spans and scalar facts for branch/call lowering candidates (`facts`, `pure`, `call`,
//! `prototype`, `local_expression`). `facts` returns the view, the flow and the scalar names; a nesting beyond
//! `local_flow::MAX_DEPTH` is handed back (`Err(TooDeep)`).
use super::csource::blank;
use super::integer_abi::scalar;
use super::integer_repair_support::{split_args, view, Decl, View, IDENT, INTEGER};
use super::local_flow::{Flow, Node, TooDeep};
use super::pattern_repairs::{close, finditer, re, re_m, rstrip, slice};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use crate::pyre::DOTALL;
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FORBIDDEN: &str = r"\b(?:volatile|asm|__asm__|setjmp|longjmp|_setjmp|sigsetjmp)\b";
const WORDS: [&str; 9] = ["char", "short", "int", "long", "signed", "unsigned", "float", "double", "void"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn is32(t: Option<(u32, bool)>) -> bool {
    matches!(t, Some((32, _)))
}

fn decl_re() -> crate::pyre::Regex {
    re(&format!(r"\b({INTEGER})\s+({IDENT})\s*(?:=\s*([^;{{}}]+))?;"))
}

/// What `facts` returns: the function's view, its flow and `scalars` (name to type spelling, in the dict's order).
pub struct Facts {
    pub part: View,
    pub flow: Flow,
    pub scalars: Vec<(Text, Text)>,
}

fn set_scalar(scalars: &mut Vec<(Text, Text)>, k: Text, v: Text) {
    match scalars.iter_mut().find(|(n, _)| *n == k) {
        Some(e) => e.1 = v,
        None => scalars.push((k, v)),
    }
}

/// `facts(source, name, header='', arch=None)`: `Ok(None)` is the Python's `None`.
pub fn facts(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Option<Facts>, TooDeep> {
    let Some(part) = view(source, name) else { return Ok(None) };
    let body = part.body().to_vec();
    if re(FORBIDDEN).search(&body, 0).is_some() || re_m(r"^\s*#\s*(?:line\b|\d)").search(source, 0).is_some() {
        return Ok(None);
    }
    let mut joined = header.to_vec();
    joined.push('\n');
    joined.extend_from_slice(source);
    let context = blank(&joined);
    let macros: BTreeSet<Text> =
        re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&context).iter().map(|m| context[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    let used: BTreeSet<Text> = re(IDENT).find_all(&body).iter().map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    if !macros.is_disjoint(&used) {
        return Ok(None);
    }
    let clean = part.clean.clone();
    let mut declarations: Vec<Decl> = vec![];
    let mut records: Vec<(usize, usize)> = vec![];
    for r in re(&format!(r"\b(?:struct|union)(?:\s+{IDENT})?\s*\{{")).find_all(&body) {
        let start = part.opening + r[1].unwrap();
        if let Some(stop) = close(&clean, start, '{', '}') {
            records.push((start, stop));
        }
    }
    let dr = decl_re();
    let decl_of = |m: &[Option<usize>], base: &[char]| (base[m[4].unwrap()..m[5].unwrap()].to_vec(), base[m[2].unwrap()..m[3].unwrap()].to_vec());
    for m in finditer(&dr, &clean, part.opening + 1, part.end - 1) {
        let (ds, de) = (m[0].unwrap(), m[1].unwrap());
        if records.iter().any(|&(a, b)| a < ds && ds < b) {
            continue;
        }
        let prefix = rstrip(&clean[..ds]);
        if !matches!(prefix.last(), None | Some(';' | '{' | '}')) {
            continue;
        }
        let (variable, ty) = decl_of(&m, &clean);
        let v = esc(&variable);
        let shadows = re(&format!(r"\b(?:{IDENT})(?:\s+\**\s*|\s*\*+\s*){v}\s*(?=[;=,\[])")).find_all(&body).len();
        let siblings: Vec<(Text, Text)> =
            dr.find_all(&body).iter().map(|d| decl_of(d, &body)).filter(|(n, _)| *n == variable).collect();
        if shadows != siblings.len()
            || siblings.iter().any(|(_, t)| *t != ty)
            || re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{v}\b")).search(&body, 0).is_some()
        {
            continue;
        }
        if is32(scalar(&ty, &context, arch, &[])) {
            declarations.push(Decl { start: ds, end: de, type_span: (m[2].unwrap(), m[3].unwrap()), name_span: (m[4].unwrap(), m[5].unwrap()) });
        }
    }
    let Some(flow) = Flow::build(part.clone(), &declarations)? else { return Ok(None) };
    let signature = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*$", esc(name))).search(slice(&clean, 0, part.opening), 0);
    let mut scalars: Vec<(Text, Text)> = vec![];
    for d in &declarations {
        set_scalar(&mut scalars, d.name(&part).to_vec(), d.type_(&part).to_vec());
    }
    if let Some(sig) = signature {
        let params = clean[sig[2].unwrap()..sig[3].unwrap()].to_vec();
        for (a, b) in split_args(&params) {
            let Some(p) = fullmatch(&[&cs(&format!(r"\s*(.+?)\s+({IDENT})\s*"))], 0, &params[a..b]) else { continue };
            let seg = &params[a..b];
            let ty = &seg[p[2].unwrap()..p[3].unwrap()];
            let pname = &seg[p[4].unwrap()..p[5].unwrap()];
            let pe = esc(pname);
            if is32(scalar(ty, &context, arch, &[]))
                && re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{pe}\b")).search(&body, 0).is_none()
                && re(&format!(r"\b{IDENT}\s+\**\s*{pe}\s*(?=[;=,\[])")).search(&body, 0).is_none()
            {
                set_scalar(&mut scalars, pname.to_vec(), ty.to_vec());
            }
        }
    }
    Ok(Some(Facts { part, flow, scalars }))
}

/// `pure(text)`: no loads, calls, assignments, comma expressions, increments or opaque C extensions.
pub fn pure(text: &[char]) -> bool {
    !strip(text).is_empty()
        && re(&format!(r"->|\.|\[|[=,{{}};?:]|\+\+|--|{IDENT}\s*\(")).search(text, 0).is_none()
        && fullmatch(&[&cs(r"[\w\s()+\-*/%&|^~<>]*")], 0, text).is_some()
        && re(&format!(r"(?:^|[+(\-])\s*[*&]\s*{IDENT}")).search(text, 0).is_none()
}

/// `call(part, node)`: `(assigned local or None, callee, arguments)` of a complete statement call.
pub fn call(part: &View, node: &Node) -> Option<(Option<Text>, Text, Vec<Text>)> {
    let text = &part.clean[node.start..node.end];
    let hit = fullmatch(&[&cs(&format!(r"\s*(?:({IDENT})\s*=\s*)?({IDENT})\s*\((.*)\)\s*;\s*"))], DOTALL, text)?;
    let callee = &text[hit[4].unwrap()..hit[5].unwrap()];
    if ["if", "for", "while", "switch", "return", "sizeof"].iter().any(|k| cs(k) == callee) {
        return None;
    }
    let inner = &text[hit[6].unwrap()..hit[7].unwrap()];
    let args = split_args(inner).iter().map(|&(a, b)| strip(&inner[a..b]).to_vec()).collect();
    let assigned = hit[2].map(|a| text[a..hit[3].unwrap()].to_vec());
    Some((assigned, callee.to_vec(), args))
}

/// `prototype(context, name, arch=None)`: `(return type spelling, parameter type spellings)` of a consistent explicit prototype.
pub fn prototype(context: &[char], name: &[char], arch: Option<&[char]>) -> Option<(Text, Vec<Text>)> {
    let clean = blank(context);
    let pat = re(&format!(
        r"(?:^|(?<=[;}}]))\s*(?:extern\s+)?({IDENT}(?:\s+{IDENT})*\s*\**\s*)\b{}\s*\(([^;{{}}]*)\)\s*;",
        esc(name)
    ));
    let mut signatures: Vec<(Text, Vec<Text>)> = vec![];
    for m in pat.find_all(&clean) {
        let plist = &clean[m[4].unwrap()..m[5].unwrap()];
        let mut types: Vec<Text> = vec![];
        for (a, b) in split_args(plist) {
            let mut spelling = strip(&plist[a..b]).to_vec();
            let named = fullmatch(&[&cs(&format!(r"(.+?)(?:\s+|(?<=\*))({IDENT})"))], 0, &spelling);
            if let Some(n) = named {
                let first = strip(&spelling[n[2].unwrap()..n[3].unwrap()]).to_vec();
                let second = &spelling[n[4].unwrap()..n[5].unwrap()];
                if !WORDS.iter().any(|w| cs(w) == second)
                    && (scalar(&first, context, arch, &[]).is_some() || fullmatch(&[&cs(&format!(r"{IDENT}\s*\*"))], 0, &first).is_some())
                {
                    spelling = first;
                }
            }
            if fullmatch(&[&cs(&format!(r"{IDENT}(?:\s+{IDENT})*\s*\**"))], 0, &spelling).is_none() {
                return None;
            }
            types.push(spelling);
        }
        if types.is_empty() || (types.len() == 1 && types[0] == cs("void")) {
            return None;
        }
        signatures.push((strip(&clean[m[2].unwrap()..m[3].unwrap()]).to_vec(), types));
    }
    if !signatures.is_empty() && signatures.iter().all(|s| *s == signatures[0]) { Some(signatures[0].clone()) } else { None }
}

/// `local_expression(text, part, scalars, context, arch, arithmetic=False)`.
pub fn local_expression(text: &[char], part: &View, scalars: &[(Text, Text)], context: &[char], arch: Option<&[char]>, arithmetic: bool) -> bool {
    if !pure(text) {
        return false;
    }
    let words: BTreeSet<Text> = re(&format!(r"\b{IDENT}\b")).find_all(text).iter().map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let mut allowed: BTreeSet<Text> = scalars.iter().map(|(k, _)| k.clone()).collect();
    if !arithmetic {
        let before = slice(&part.clean, 0, part.opening);
        let signature = re(&format!(r"\b{IDENT}\s*\(([^{{}};]*)\)\s*$")).search(before, 0);
        let mut scope = part.body().to_vec();
        if let Some(sig) = signature {
            scope.push(' ');
            scope.extend_from_slice(&before[sig[2].unwrap()..sig[3].unwrap()]);
        }
        for m in re(&format!(r"\b{IDENT}\s*\*+\s*({IDENT})\s*(?=[;=,)]|$)")).find_all(&scope) {
            allowed.insert(scope[m[2].unwrap()..m[3].unwrap()].to_vec());
        }
        let ctx = blank(context);
        for m in re(&format!(r"\b({IDENT})\s*\([^;{{}}]*\)\s*;")).find_all(&ctx) {
            allowed.insert(ctx[m[2].unwrap()..m[3].unwrap()].to_vec());
        }
    }
    let extra = ["signed", "unsigned", "int", "short", "long"];
    words.iter().all(|w| allowed.contains(w) || scalar(w, context, arch, &[]).is_some() || extra.iter().any(|e| cs(e) == w.as_slice()))
}

/// Wire form of a `Facts` answer: `(opening, end, flow, [(name, type)...])`.
fn encode_facts(f: &Facts) -> String {
    use super::fmt::*;
    tuple(&[
        f.part.opening.to_string(),
        f.part.end.to_string(),
        super::local_flow::encode(&f.flow),
        list(&f.scalars, |(k, v)| tuple(&[s(k), s(v)])),
    ])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let arch_of = |x: &str| if x == "none" { None } else { Some(text(x)) };
    Some(match name {
        "branch_call_support.pure" => b(pure(&text(a[0]))),
        "branch_call_support.prototype" => {
            let arch = arch_of(a[2]);
            opt(prototype(&text(a[0]), &text(a[1]), arch.as_deref()), |(r, ts)| tuple(&[s(&r), list(&ts, |t| s(t))]))
        }
        "branch_call_support.facts" => {
            let arch = arch_of(a[3]);
            match facts(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref()) {
                Err(_) => "ni".into(),
                Ok(None) => "none".into(),
                Ok(Some(f)) => encode_facts(&f),
            }
        }
        "branch_call_support.call" => {
            let arch = arch_of(a[3]);
            match facts(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref()) {
                Err(_) => "ni".into(),
                Ok(None) => "none".into(),
                Ok(Some(f)) => list(&f.flow.nodes, |n| {
                    opt(call(&f.part, n), |(x, y, z)| tuple(&[opt(x, |t| s(&t)), s(&y), list(&z, |t| s(t))]))
                }),
            }
        }
        "branch_call_support.local_expression" => {
            let arch = arch_of(a[3]);
            match facts(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref()) {
                Err(_) => "ni".into(),
                Ok(None) => "none".into(),
                Ok(Some(f)) => {
                    let mut joined = text(a[2]);
                    joined.push('\n');
                    joined.extend(text(a[0]));
                    let context = blank(&joined);
                    b(local_expression(&text(a[4]), &f.part, &f.scalars, &context, arch.as_deref(), boolean(a[5])))
                }
            }
        }
        _ => return None,
    })
}
