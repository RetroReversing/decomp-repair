//! switch_empty_case.py: an empty case that goes where the default goes. `None`: Python's `int(v, 0)` raises (a decimal with
//! a leading zero) or a label beyond 128 bits: keep the Python.
use super::csource::strip;
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, re, rstrip};
use super::wave3_m_util::{grp, int0};

type Text = Vec<char>;

const FAMILY: &str = "switch_empty_case";
const MAX_CHILDREN: usize = 24;

fn close(clean: &[char], mut i: usize, opening: char, closing: char) -> Option<usize> {
    let mut depth = 0i64;
    while i < clean.len() {
        if clean[i] == opening {
            depth += 1;
        } else if clean[i] == closing {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

pub fn switches(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize, Text)> {
    let mut found = vec![];
    for hit in finditer(&re(r"(?<![\w])switch\s*\("), clean, opening, end) {
        let Some(paren) = close(clean, hit[1].unwrap() - 1, '(', ')') else { continue };
        let Some(brace) = clean[paren..].iter().position(|&c| c == '{').map(|p| p + paren) else { continue };
        if !strip(&clean[paren + 1..brace]).is_empty() {
            continue;
        }
        if let Some(e) = close(clean, brace, '{', '}') {
            found.push((brace, e));
        }
    }
    found
        .iter()
        .map(|&(brace, end)| {
            let mut body = clean[brace..end].to_vec();
            for &(inner, inner_end) in &found {
                if brace < inner && inner_end < end {
                    for k in inner..inner_end {
                        body[k - brace] = ' ';
                    }
                }
            }
            (brace, end, body)
        })
        .collect()
}

/// `variants(source, name)`; `None` keeps the Python (see the module comment).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let case = re(r"(?<![\w])case\s+(-?(?:0[xX][0-9A-Fa-f]+|\d+))\s*:");
    let other = re(r"(?<![\w])case\b");
    let mut out: Vec<(String, Text)> = vec![];
    for (brace, end, body) in switches(&part.clean, part.opening, part.end) {
        let hits = finditer(&case, &body, 0, body.len());
        let mut values: Vec<i128> = vec![];
        for h in &hits {
            let g = grp(&body, h, 1).unwrap();
            let (neg, digits) = if g[0] == '-' { (true, &g[1..]) } else { (false, g) };
            let v = int0(digits).ok()??; // Err: Python raises; Ok(None): too big
            values.push(if neg { -(v as i128) } else { v as i128 });
        }
        values.sort();
        values.dedup();
        if values.len() < 4 || hits.len() != finditer(&other, &body, 0, body.len()).len() {
            continue;
        }
        let default = re(r"(?<![\w])default\s*:").search(&body, 0);
        let mut gaps: Vec<i128> = values.windows(2).filter(|w| w[1] - w[0] > 1).map(|w| w[0] + 1).collect();
        if values[0] > 0 {
            gaps.push(values[0] - 1);
        }
        gaps.push(values[values.len() - 1] + 1);
        for value in gaps {
            let label = if -10 < value && value < 10 {
                format!("case {value}:")
            } else if value < 0 {
                format!("case -{:#x}:", -value)
            } else {
                format!("case {value:#x}:")
            };
            let (at, text) = if let Some(d) = &default {
                (brace + d[0].unwrap(), format!("{label} "))
            } else {
                let before = rstrip(&body);
                let ends = re(r"(?:\bbreak|\bcontinue|\breturn\b[^;{}]*|\bgoto\s+\w+)\s*;$").search(before, 0).is_some();
                (end, format!("{}{label} break; ", if ends { "" } else { "break; " }))
            };
            let mut child = source[..at].to_vec();
            child.extend(text.chars());
            child.extend_from_slice(&source[at..]);
            out.push((FAMILY.to_string(), child));
            if out.len() >= MAX_CHILDREN {
                return Some(out);
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_empty_case.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
