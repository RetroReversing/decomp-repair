//! narrow_table_addend.py: a signed halfword table value added into a narrower store, read through a wide local first.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, span};
use std::collections::BTreeSet;

const FAMILY: &str = "narrow_table_addend";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const SIGNED: &str = r"(?:s8|s16|short|signed\s+short|signed\s+char)";

type Text = Vec<char>;

fn statement() -> crate::pyre::Regex {
    re(&format!(
        r"(?m)^([ \t]*)(\(?\s*\*\s*\(\s*(?:u8|s8|u16|s16|unsigned\s+short|short|unsigned\s+char)\s*\*\s*\)(?:[^;{{}}\n=]|=(?!=))*?\)?)[ \t]*([-+|&^])=[ \t]*(({IDENT})\s*\[[^;{{}}\n]*\])[ \t]*;[ \t]*\n"
    ))
}

fn signed_tables(clean: &[char], opening: usize, end: usize, header: &[char]) -> BTreeSet<Text> {
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&clean[..opening]);
    context.extend_from_slice(&clean[end..]);
    re(&format!(r"(?m)^[ \t]*(?:extern\s+)?{SIGNED}\s+({IDENT})\s*\["))
        .find_all(&context)
        .iter()
        .map(|m| group(&context, m, 1).to_vec())
        .collect()
}

fn s(t: &str) -> Text {
    t.chars().collect()
}

/// `widen(source, name, header='', only=None)`: every qualifying statement rewritten with a wide local (or only the
/// `only`th); `None` when nothing qualifies.
pub fn widen(source: &[char], name: &[char], header: &[char], only: Option<usize>) -> Option<Text> {
    let (start, stop) = find(source, name)?;
    let clean = blank(source);
    let opening = clean[start..stop.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + start)?;
    let end = close(&clean, opening, '{', '}')?;
    if re(r"\b(?:volatile|asm)\b").search(slice(&clean, opening, end), 0).is_some() {
        return None;
    }
    let tables = signed_tables(&clean, opening, end, header);
    let call = re(&format!(r"\+\+|--|{IDENT}\s*\("));
    let mut hits: Vec<Vec<Option<usize>>> = finditer(&statement(), &clean, opening + 1, end)
        .into_iter()
        .filter(|m| {
            tables.contains(group(&clean, m, 5)) && {
                let (a, b) = span(m, 4);
                call.search(slice(source, a, b), 0).is_none()
            }
        })
        .collect();
    if let Some(i) = only {
        hits = hits.into_iter().skip(i).take(1).collect();
    }
    if hits.is_empty() {
        return None;
    }
    let mut text = source.to_vec();
    let mut declarations: Text = vec![];
    for (number, hit) in hits.iter().enumerate().rev() {
        let wide = format!("__repair_wide{}", number + 1);
        let mut d = s(&format!("    s32 {wide};\n"));
        d.extend_from_slice(&declarations);
        declarations = d;
        let indent = group(&clean, hit, 1);
        let (ls, le) = span(hit, 2);
        let lhs = slice(source, ls, le);
        let (rs, re_) = span(hit, 4);
        let rhs = slice(source, rs, re_);
        let op = group(&clean, hit, 3)[0];
        let mut new: Text = vec![];
        new.extend_from_slice(indent);
        new.extend(s(&format!("{wide} = ")));
        new.extend_from_slice(rhs);
        new.extend(s(";\n"));
        new.extend_from_slice(indent);
        new.extend_from_slice(lhs);
        new.extend(s(&format!(" {op}= {wide};\n")));
        let mut t = text[..hit[0].unwrap()].to_vec();
        t.extend(new);
        t.extend_from_slice(&text[hit[1].unwrap()..]);
        text = t;
    }
    let head = start + text[start..].iter().position(|&c| c == '{')? + 1;
    while declarations.last() == Some(&'\n') {
        declarations.pop();
    }
    let mut out = text[..head].to_vec();
    out.push('\n');
    out.extend(declarations);
    out.extend_from_slice(slice_from(&text, head));
    Some(out)
}

/// `variants(source, name, header='')`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    let Some(everything) = widen(source, name, header, None) else { return result };
    let marker = s("__repair_wide");
    let count = everything.windows(marker.len()).filter(|w| *w == &marker[..]).count() / 2;
    if count > 1 {
        result.push((FAMILY.into(), everything));
    }
    for index in 0..count.min(LIMIT) {
        if let Some(one) = widen(source, name, header, Some(index)) {
            if !one.is_empty() && one != source && !result.iter().any(|r| r.1 == one) {
                result.push((FAMILY.into(), one));
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_table_addend.widen" => {
            let only = if a[3] == "none" { None } else { Some(int(a[3]) as usize) };
            Some(opt(widen(&text(a[0]), &text(a[1]), &text(a[2]), only), |t| s_(&t)))
        }
        "narrow_table_addend.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s_(&super::cs(f)), s_(t)])))
        }
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
