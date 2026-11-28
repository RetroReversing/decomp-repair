//! loop_returns_joined_result.py: a loop that leaves the function by several `return`s, written to leave it at one
//! `return` through a result local. Complete for every argument.
use super::csource::{strip, sub};
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, lstrip, re, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "loop_returns_joined_result";
const INTEGERS: &str = r"(?:u8|u16|u32|s8|s16|s32|int|char|short|unsigned|signed)";
const DECL: &str = r"(?:(?:unsigned|signed|const|struct|volatile)\s+)*(?!return\b|goto\b|else\b|break\b|continue\b)[A-Za-z_]\w*[\s*]+[A-Za-z_]\w*\s*(?:\[[^\]]*\])?\s*(?:=[^;]*)?;";
const TYPE: &str = r"(?:^|[;}])\s*((?:(?:unsigned|signed|static|const)\s+)*(?:u8|u16|u32|s8|s16|s32|int|short|char|long|unsigned|f32)(?:\s+(?:int|char|short|long))?|[A-Za-z_]\w*\s*\*+)\s+$";

fn is_ident_text(t: &[char]) -> String {
    t.iter().collect()
}

/// `_fresh(text, base)`.
fn fresh(text: &[char], base: &str) -> String {
    let (mut name, mut n) = (base.to_string(), 0);
    while re(&format!(r"\b{name}\b")).search(text, 0).is_some() {
        n += 1;
        name = format!("{base}_{n}");
    }
    name
}

/// `_unfenced(source, name)`.
fn unfenced(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let fence = re(&format!(r"({IDENT})\s*=\s*({IDENT})\s*;\s*do\s*\{{\s*({IDENT})\s*=\s*\1\s*;"));
    let region = &part.clean[..part.end.min(part.clean.len())];
    let hit = fence.search(region, part.opening)?;
    let (hs, he) = span(&hit, 0);
    let opening = hs + part.clean[hs..he].iter().position(|&c| c == '{').unwrap();
    let end = close(&part.clean, opening, '{', '}')?;
    let tail = re(r"\s*while\s*\(\s*0\s*\)\s*;").match_at(&part.clean, end)?;
    let te = tail[1].unwrap();
    let mut body = slice(source, he, end - 1).to_vec();
    let mut rest = slice(&part.clean, 0, hs).to_vec();
    rest.extend_from_slice(slice(&part.clean, te, part.end));
    let rest = sub(&re(&format!(r"\b{INTEGERS}\s+\w+\s*;")), &rest, &[]);
    let (a, src, c) = (group(&part.clean, &hit, 1), group(&part.clean, &hit, 2), group(&part.clean, &hit, 3));
    for n in [a, c] {
        if re(&format!(r"\b{}\b", is_ident_text(n))).search(&rest, 0).is_some() {
            return None;
        }
    }
    for n in [a, c] {
        body = sub(&re(&format!(r"\b{}\b", is_ident_text(n))), &body, src);
    }
    let mut out = slice(source, 0, hs).to_vec();
    out.extend_from_slice(strip(&body));
    out.extend_from_slice(slice_from(source, te));
    if out.is_empty() { None } else { Some(out) }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let source: Text = unfenced(source, name).unwrap_or_else(|| source.to_vec());
    let source = &source[..];
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    if strip(body).is_empty() || re(r"\bswitch\b").search(body, 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let esc: String = escape(name).iter().collect();
    let Some(head) = re(&format!(r"\b{esc}\s*\(")).search(clean, 0) else { return vec![] };
    let mut before_head = slice(clean, 0, head[0].unwrap()).to_vec();
    before_head.push(' ');
    let Some(kind) = re(TYPE).search(&before_head, 0) else { return vec![] };
    if re(r"\b(?:for|while|do)\b").search(body, 0).is_none() {
        return vec![];
    }
    let rtype: String = group(&before_head, &kind, 1).split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.iter().collect::<String>()).collect::<Vec<_>>().join(" ");
    if rtype == "static" || re(r"\bvoid\b").search(&cs(&rtype), 0).is_some() {
        return vec![];
    }
    let ret_re = re(r"\breturn\b\s*([^;]*?)\s*;");
    let returns = finditer(&ret_re, clean, part.opening + 1, part.end - 1);
    if returns.len() < 2 {
        return vec![];
    }
    for hit in &returns {
        let before = rstrip(slice(clean, part.opening + 1, hit[0].unwrap()));
        if before.is_empty() || !matches!(before[before.len() - 1], ';' | '{' | '}') {
            return vec![];
        }
        let after = lstrip(slice(clean, hit[1].unwrap(), part.end));
        if after.is_empty() || after[0] != '}' {
            return vec![];
        }
        if group(clean, hit, 1).is_empty() {
            return vec![];
        }
    }
    let ret = fresh(clean, "ret");
    let done = fresh(clean, "done");
    let (ws, decl) = (re(r"\s*"), re(DECL));
    let mut at = part.opening + 1;
    loop {
        let skip = ws.match_at(clean, at).unwrap()[1].unwrap();
        match decl.match_at(clean, skip) {
            Some(d) => at = d[1].unwrap(),
            None => break,
        }
    }
    let ex = |hit: &Vec<Option<usize>>| group(clean, hit, 1).to_vec();
    let edits: Vec<Edit> = returns.iter().map(|h| (h[0].unwrap(), h[1].unwrap(), cs(&format!("{ret} = {}; goto {done};", is_ident_text(&ex(h)))))).collect();
    let closer = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}').unwrap();
    let tail: Edit = (closer, closer, cs(&format!("{done}:\n    return {ret};\n")));
    let mut out: Vec<Text> = vec![];
    for init in [" = 0", ""] {
        let mut e = edits.clone();
        e.push((at, at, cs(&format!("\n    {rtype} {ret}{init};"))));
        e.push(tail.clone());
        out.push(edit(source, &e));
    }
    let num = re(&format!(r"{NUMBER}\Z"));
    let mut literals: Vec<Text> = vec![];
    for h in &returns {
        let e = ex(h);
        if num.match_at(&e, 0).is_some() && !literals.contains(&e) {
            literals.push(e);
        }
    }
    for literal in literals.iter().take(2) {
        let kept: Vec<Edit> = returns
            .iter()
            .map(|h| {
                let e = ex(h);
                let r = if e == *literal { format!("goto {done};") } else { format!("{ret} = {}; goto {done};", is_ident_text(&e)) };
                (h[0].unwrap(), h[1].unwrap(), cs(&r))
            })
            .collect();
        let mut e = kept;
        e.push((at, at, cs(&format!("\n    {rtype} {ret} = {};", is_ident_text(literal)))));
        e.push(tail.clone());
        out.push(edit(source, &e));
    }
    let mut uniq: Vec<Text> = vec![];
    for t in out {
        if !uniq.contains(&t) { uniq.push(t); }
    }
    uniq.into_iter().map(|c| (cs(FAMILY), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_returns_joined_result.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => Some("ni".into()),
    }
}
