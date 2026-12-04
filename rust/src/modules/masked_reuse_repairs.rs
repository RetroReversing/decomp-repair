//! masked_reuse_repairs.py: reuse a dead 32-bit local for a narrowed value. Complete (`Flow` nesting beyond
//! `local_flow::MAX_DEPTH` is handed back as `ni`).
use super::integer_repair_support::{edit, refs, IDENT};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{finditer, re, rstrip, lstrip};
use super::{cs, escape};

type Text = Vec<char>;

const LIMIT: usize = 24;
const WIDE: [&str; 5] = ["s32", "u32", "int", "signed int", "unsigned int"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `re.sub(r'_\d+$', '', text)` (ASCII digits; `$` also before a final newline, which names never carry).
fn stem(t: &[char]) -> Text {
    let mut end = t.len();
    while end > 0 && t[end - 1].is_ascii_digit() {
        end -= 1;
    }
    if end < t.len() && end > 0 && t[end - 1] == '_' { t[..end - 1].to_vec() } else { t.to_vec() }
}

/// `variants(source, name)`; `None`: hand back to the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let flow = match analyze_checked(source, name, None, false) {
        Err(_) => return None,
        Ok(None) => return Some(vec![]),
        Ok(Some(f)) => f,
    };
    let part = &flow.part;
    let clean = &part.clean;
    let count = |t: &[char], c: char| t.iter().filter(|&&x| x == c).count();
    let wide: Vec<&_> = flow
        .locals
        .iter()
        .filter(|d| {
            let ty: String = d.type_(part).iter().collect();
            let before = &clean[part.opening..d.start];
            WIDE.contains(&ty.as_str()) && count(before, '{') == count(before, '}') + 1
        })
        .collect();
    let cast = re(&format!(r"\(\s*(?:u16|unsigned\s+short|u8|unsigned\s+char)\s*\)\s*({IDENT})\b"));
    let mask = re(&format!(r"\b({IDENT})\s*&\s*(?:0[xX](?:[fF]{{2}}|[fF]{{4}})|255|65535)[uU]?\b"));
    let follow = re(r"\+\+|--|\[|\.|->|\(");
    let assign = re(&format!(r"\s*{IDENT}\s*=(?!=)"));
    let keyword = re(r"\s*(?:return|case|default)\b");
    let mut choices: Vec<(bool, i64, Text)> = vec![];
    for (is_mask, pattern) in [(false, &cast), (true, &mask)] {
        for m in finditer(pattern, clean, part.opening, part.end) {
            let (ms, me) = (m[0].unwrap(), m[1].unwrap());
            let value = clean[m[2].unwrap()..m[3].unwrap()].to_vec();
            let before = rstrip(&clean[..ms]);
            let after = lstrip(&clean[me..]);
            if is_mask
                && !((before.last() == Some(&'(') && after.first() == Some(&')')) || (before.last() == Some(&'=') && after.first() == Some(&';')))
            {
                continue;
            }
            if !is_mask && follow.match_at(after, 0).is_some() {
                continue;
            }
            let Some(node) = flow.at(ms) else { continue };
            let prefix = rstrip(&clean[..node.start]);
            let statement = &clean[node.start..node.end];
            if !matches!(prefix.last(), Some(';' | '{' | '}' | ':'))
                || rstrip(statement).last() != Some(&';')
                || keyword.match_at(statement, 0).is_some()
                || assign.match_at(statement, 0).is_none()
            {
                continue;
            }
            if !flow.locals.iter().any(|d| d.name(part) == value.as_slice()) {
                continue;
            }
            for dest in &wide {
                let variable = dest.name(part).to_vec();
                if variable == value
                    || dest.end > node.start
                    || re(&format!(r"\b{}\b", esc(&variable))).search(statement, 0).is_some()
                    || !flow.dead(&variable, node.start)
                {
                    continue;
                }
                let later: Vec<(usize, usize)> = refs(part, dest).into_iter().filter(|h| h.0 > me).collect();
                let same_stem = stem(&variable) == stem(&value);
                let distance = match later.first() {
                    Some(h) => h.0 as i64 - ms as i64,
                    None => part.end as i64,
                };
                let mut inserted = variable.clone();
                inserted.extend(cs(" = "));
                inserted.extend_from_slice(&source[ms..me]);
                inserted.extend(cs(";\n    "));
                let candidate = edit(source, &[(ms, me, variable.clone()), (node.start, node.start, inserted)]);
                choices.push((!same_stem, distance, candidate));
            }
        }
    }
    choices.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<&Text> = vec![];
    for (_, _, text) in &choices {
        if !seen.contains(&text) {
            seen.push(text);
            out.push((cs("masked_value_reuse"), text.clone()));
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_reuse_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
