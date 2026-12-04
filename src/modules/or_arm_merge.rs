//! or_arm_merge.py: `if (a) S else if (b) S` written as the `if (a || b) S` the game had.
use super::{cs, rx};
use crate::modules::{c_scan, csource};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

const LIMIT: usize = 8;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

/// `' '.join(text.split())`.
fn squeeze(t: &[char]) -> Text {
    let mut out = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

struct Pats {
    iff: Regex,
    else_if: Regex,
    kept: Regex,
    loose: Regex,
}

fn pats() -> Pats {
    Pats {
        iff: rx(&[&cs(r"\bif\s*\(")], 0),
        else_if: rx(&[&cs(r"\s*else\s+if\s*\(")], 0),
        kept: rx(&[&cs(r"\b(?:case|default|static|if|else|for|while|do|switch)\b|\b[A-Za-z_]\w*\s*:(?!:)\s*[^;?]*;")], 0),
        loose: rx(&[&cs(r"\?|(?<![=!<>])=(?!=)|,(?![^()]*\))")], 0),
    }
}

/// `_arm(clean, paren, limit)`: (condition start, condition end, body start, body end) of the `if` whose `(` is at `paren`.
fn arm(p: &Pats, clean: &[char], paren: usize, limit: usize) -> Option<(usize, usize, usize, usize)> {
    let end = c_scan::close(clean, paren as isize, &['('], &[')'])?;
    if end < 0 {
        return None;
    }
    let end = end as usize;
    let mut body = end + 1;
    while body < limit && py_isspace(clean[body]) {
        body += 1;
    }
    let braced = clean.get(body) == Some(&'{');
    let (tail, inside): (isize, &[char]);
    if braced {
        let t = c_scan::close(clean, body as isize, &['{'], &['}'])?;
        tail = t;
        inside = if t >= 0 { &clean[body + 1..t as usize] } else { &[] };
    } else {
        let t = if body <= limit { clean[body..limit].iter().position(|&c| c == ';').map(|q| (q + body) as isize) } else { None };
        tail = t.unwrap_or(-1);
        inside = if tail >= 0 { &clean[body..tail as usize + 1] } else { &[] };
    }
    if tail < 0 || p.kept.search(inside, 0).is_some() || (!braced && inside.contains(&'{')) {
        return None;
    }
    Some((paren + 1, end, body, tail as usize + 1))
}

fn sites(p: &Pats, source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize, Text)> {
    let (mut out, mut done) = (vec![], lo);
    let limited = &clean[..hi];
    let mut pos = lo;
    while let Some(m) = p.iff.search(limited, pos) {
        pos = m[1].unwrap();
        let start = m[0].unwrap();
        if start < done {
            continue;
        }
        let Some(head) = arm(p, clean, m[1].unwrap() - 1, hi) else { continue };
        let body = squeeze(&source[head.2..head.3]);
        let mut conditions = vec![strip(&source[head.0..head.1]).to_vec()];
        let mut end = head.3;
        while end <= hi {
            let Some(other) = p.else_if.match_at(limited, end) else { break };
            let Some(a) = arm(p, clean, other[1].unwrap() - 1, hi) else { break };
            if squeeze(&source[a.2..a.3]) != body {
                break;
            }
            conditions.push(strip(&source[a.0..a.1]).to_vec());
            end = a.3;
        }
        if conditions.len() == 1 || conditions.iter().any(|c| p.loose.search(&csource::blank(c), 0).is_some()) {
            continue;
        }
        let mut joined: Text = vec![];
        for (i, c) in conditions.iter().enumerate() {
            if i > 0 {
                joined.extend(cs(" || "));
            }
            if c.windows(2).any(|w| w == ['&', '&']) {
                joined.push('(');
                joined.extend_from_slice(c);
                joined.push(')');
            } else {
                joined.extend_from_slice(c);
            }
        }
        out.push((start, end, join(&[&cs("if ("), &joined, &cs(") "), &source[head.2..head.3]])));
        done = end;
    }
    out
}

fn apply(source: &[char], sites: &[(usize, usize, Text)]) -> Text {
    let mut s = source.to_vec();
    for (start, end, text) in sites.iter().rev() {
        s = join(&[&s[..*start], text, &s[*end..]]);
    }
    s
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = csource::find(source, name) else { return vec![] };
    if !source.windows(4).any(|w| w == ['e', 'l', 's', 'e']) {
        return vec![];
    }
    let p = pats();
    let st = sites(&p, source, &csource::blank(source), span.0, span.1);
    if st.is_empty() {
        return vec![];
    }
    let merged = apply(source, &st);
    let mut result = vec![(cs("or_arm_merge"), merged.clone())];
    let vol = rx(&[&cs(r"^([ \t]*extern\s+(?:[\w]+\s+)*?)volatile\s+((?:[\w]+\s+)*[\w]+\s*;)")], MULTILINE);
    let plain = csource::sub_with(&vol, &merged, |t, m| join(&[&t[m[2].unwrap()..m[3].unwrap()], &t[m[4].unwrap()..m[5].unwrap()]]));
    if plain != merged {
        result.push((cs("or_arm_merge_plain"), plain));
    }
    if st.len() > 1 {
        for site in &st {
            result.push((cs("or_arm_merge"), apply(source, std::slice::from_ref(site))));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "or_arm_merge.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
