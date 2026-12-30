//! call_result_dead_carrier.py: a call's result carried by a local the function has finished with, with an address load
//! before the addition (and the one-statement scratch inlined). `variants` answers `None` ("keep the Python") where the
//! Python scanners raise (`c_scan.enclosing_block` / `header_before` on offsets they reject).
use super::c_scan::{enclosing_block, header_before};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::strip;
use crate::pyre::Regex;

type Text = Vec<char>;

const CARRIER: &str = "call_result_dead_carrier";
const INLINE: &str = "call_result_temp_inline";
const LIMIT: usize = 12;

fn named<'a>(r: &Regex, t: &'a [char], m: &[Option<usize>], n: &str) -> &'a [char] {
    group(t, m, r.names[n])
}

fn nspan(r: &Regex, m: &[Option<usize>], n: &str) -> (usize, usize) {
    span(m, r.names[n])
}

fn w(t: &[char]) -> String {
    t.iter().collect()
}

/// `_integers(clean, part)`: `{name: type}` of the `s32`/`int`/`long` locals whose address is not taken (insertion order).
fn integers(clean: &[char], part: &View) -> Vec<(Text, Text)> {
    let region = &clean[part.opening..part.end];
    let decl = re_m(&format!(
        r"^[ \t]*(?P<type>(?:s32|int|long))[ \t]+(?P<names>{IDENT}(?:[ \t]*,[ \t]*{IDENT})*)[ \t]*;"
    ));
    let mut found: Vec<(Text, Text)> = vec![];
    for hit in decl.find_all(region) {
        let kind = named(&decl, region, &hit, "type").to_vec();
        for n in re(IDENT).find_all(named(&decl, region, &hit, "names")) {
            let names = named(&decl, region, &hit, "names");
            let name = group(names, &n, 0).to_vec();
            match found.iter_mut().find(|f| f.0 == name) {
                Some(f) => f.1 = kind.clone(),
                None => found.push((name, kind.clone())),
            }
        }
    }
    found
        .into_iter()
        .filter(|(name, _)| re(&format!(r"(?&)\s*{}\b(?!\s*[\w(])", w(name))).search(region, 0).is_none())
        .collect()
}

fn get<'a>(map: &'a [(Text, Text)], name: &[char]) -> Option<&'a Text> {
    map.iter().find(|f| f.0 == name).map(|f| &f.1)
}

/// `_in_loop(clean, opening, at)`; `Err`: Python raises.
fn in_loop(clean: &[char], opening: usize, at: usize) -> Result<bool, ()> {
    let lo = opening as isize + 1;
    let mut brace = enclosing_block(clean, at as isize, lo).ok_or(())?;
    let loops = re(r"\b(?:for|while|do)\b");
    while brace >= 0 {
        let header = header_before(clean, brace).ok_or(())?;
        if loops.search(&header, 0).is_some() {
            return Ok(true);
        }
        brace = enclosing_block(clean, brace, lo).ok_or(())?;
    }
    Ok(false)
}

/// `_dead_after(clean, part, name, at)`.
fn dead_after(clean: &[char], part: &View, name: &[char], at: usize) -> bool {
    let n = w(name);
    let limited = &clean[..part.end.min(clean.len())];
    let Some(later) = re(&format!(r"(?<![\w.>])(?<!->){n}\b")).search(limited, at) else { return true };
    let (ls, le) = span(&later, 0);
    let before = rstrip(&clean[..ls]);
    let ok = before.last().map_or(true, |c| ";{}".contains(*c));
    if !ok || re(r"\s*=(?!=)").match_at(&clean[le..], 0).is_none() {
        return false;
    }
    let stop = match clean[le..].iter().position(|&c| c == ';') {
        Some(p) => le + p,
        None => clean.len() - 1,
    };
    re(&format!(r"\b{n}\b")).search(slice(clean, le, stop), 0).is_none()
}

fn carriers(source: &[char], part: &View) -> Result<Vec<(String, Text)>, ()> {
    let clean = &part.clean;
    let ints = integers(clean, part);
    let mut result = vec![];
    let address = format!(r"(?P<pointer>{IDENT})[ \t]*=[ \t]*(?P<address>(?&)?[ \t]*{IDENT})[ \t]*;");
    let sum = format!(
        r"(?P<result>{IDENT})[ \t]*=[ \t]*(?P<call>{IDENT}\s*\((?:[^();]|\([^();]*\))*\))\s*(?P<rest>[+\-]\s*(?:0[xX][0-9A-Fa-f]+|\d+))[ \t]*;"
    );
    for pattern in [re(&format!(r"(?<![\w.>]){address}\s*{sum}")), re(&format!(r"(?<![\w.>]){sum}\s*{address}"))] {
        for hit in finditer(&pattern, clean, part.opening, part.end) {
            let target = named(&pattern, clean, &hit, "result");
            let pointer = named(&pattern, clean, &hit, "pointer");
            let call_text = named(&pattern, clean, &hit, "call");
            let Some(kind) = get(&ints, target) else { continue };
            let (hs, he) = span(&hit, 0);
            if pointer == target
                || get(&ints, pointer).is_some()
                || in_loop(clean, part.opening, hs)?
                || re(&format!(r"\b(?:{}|{})\b", w(pointer), w(target))).search(call_text, 0).is_some()
            {
                continue;
            }
            let line_start = clean[..hs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let indent: String = clean[line_start..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
            let (cs0, ce0) = nspan(&pattern, &hit, "call");
            let (as0, ae0) = nspan(&pattern, &hit, "address");
            let (rs0, re0) = nspan(&pattern, &hit, "rest");
            let (call, addr, rest) = (w(&source[cs0..ce0]), w(&source[as0..ae0]), w(&source[rs0..re0]));
            for (name, other) in &ints {
                if name == target
                    || other != kind
                    || re(&format!(r"\b{}\b", w(name))).search(&clean[hs..he], 0).is_some()
                    || !dead_after(clean, part, name, he)
                {
                    continue;
                }
                let text = format!(
                    "{} = {call};\n{indent}{} = {addr};\n{indent}{} = {} {rest};",
                    w(name),
                    w(pointer),
                    w(target),
                    w(name)
                );
                result.push((CARRIER.to_string(), edit(source, &[(hs, he, text.chars().collect())])));
            }
        }
    }
    Ok(result)
}

fn inlines(source: &[char], part: &View) -> Result<Vec<(String, Text)>, ()> {
    let clean = &part.clean;
    let ints = integers(clean, part);
    let mut result = vec![];
    let stage = re(&format!(
        r"(?<=[;{{}}])(?P<lead>\s*)(?P<temp>{IDENT})[ \t]*=(?!=)(?P<expr>[^;{{}}=]*);(?P<gap>\s*)(?P<use>[^;{{}}]*;)"
    ));
    let limited = &clean[..part.end.min(clean.len())];
    let mut at = part.opening + 1;
    loop {
        let Some(hit) = stage.search(limited, at) else { return Ok(result) };
        let (es, ee) = nspan(&stage, &hit, "expr");
        at = ee + 1;
        let (ts, _) = nspan(&stage, &hit, "temp");
        let (us, ue) = nspan(&stage, &hit, "use");
        let temp = named(&stage, clean, &hit, "temp");
        let usetext = &clean[us..ue];
        let expr_clean = &clean[es..ee];
        let t = w(temp);
        let mentions = re(&format!(r"(?<![\w.]){t}\b")).find_all(usetext);
        if get(&ints, temp).is_none()
            || mentions.len() != 1
            || re(&format!(r"\b{t}\b")).search(expr_clean, 0).is_some()
            || re(r"\s*(?:if|for|while|do|switch|return|goto|else)\b").match_at(usetext, 0).is_some()
            || re(&format!(r"\+\+|--|(?&)\s*{t}\b|\b{t}\s*(?:[+\-*/%&|^]|<<|>>)?=(?!=)|&&|\|\||\?")).search(usetext, 0).is_some()
            || re(r"\+\+|--").search(expr_clean, 0).is_some()
            || re(&format!(r"{IDENT}\s*\(")).search(usetext, 0).is_some()
            // a label between lets a jump reach the use without the assignment
            || finditer(&re(r"\b(\w+)\s*:"), usetext, 0, usetext.len()).iter().any(|m| {
                let label: String = group(usetext, m, 1).iter().collect();
                re(&format!(r"\bgoto\s+{label}\s*;")).search(clean, 0).is_some()
            })
            || in_loop(clean, part.opening, ts)?
            || !dead_after(clean, part, temp, ue)
        {
            continue;
        }
        let mut expr: Text = strip(&source[es..ee]).to_vec();
        if !(expr.first() == Some(&'(') && expr.last() == Some(&')')) {
            let mut wrapped = vec!['('];
            wrapped.extend_from_slice(&expr);
            wrapped.push(')');
            expr = wrapped;
        }
        let offset = us + mentions[0][0].unwrap();
        let edits: Vec<Edit> = vec![(ts, us, vec![]), (offset, offset + temp.len(), expr)];
        result.push((INLINE.to_string(), edit(source, &edits)));
    }
}

/// `variants(source, name)`; `None`: keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut out = carriers(source, &part).ok()?;
    out.extend(inlines(source, &part).ok()?);
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_result_dead_carrier.variants" => match variants(&text(a[0]), &text(a[1])) {
            None => Some("ni".into()),
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        },
        _ => None,
    }
}
