//! local_pointer_web_split.py: a pointer local assigned twice in one block, split into one variable per assignment.
use super::arm_block_support::{brace_pairs, local_declaration, mentions, statements};
use super::csource::{find_char, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, rstrip, slice, slice_from, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "local_pointer_web_split";

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn s(t: &str) -> Text {
    t.chars().collect()
}

/// `_enclosing(pairs, at)`: the innermost `(open, close)` holding `at`.
fn enclosing(pairs: &[(usize, usize)], at: usize) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for &(o, c) in pairs {
        if o < at && at < c && best.map_or(true, |b| o > b.0) {
            best = Some((o, c));
        }
    }
    best
}

/// `_in_loop(clean, pairs, block, function_open)`.
fn in_loop(clean: &[char], pairs: &[(usize, usize)], block: (usize, usize), function_open: usize) -> bool {
    let mut opening = Some(block.0);
    let loop_head = re(r"\b(?:for|while)$");
    let do_head = re(r"\bdo$");
    while let Some(o) = opening {
        if o <= function_open {
            break;
        }
        let head = rstrip(&clean[..o]);
        if head.last() == Some(&')') {
            let (mut depth, mut at) = (0i64, head.len());
            while at > 0 {
                at -= 1;
                depth += (head[at] == ')') as i64 - (head[at] == '(') as i64;
                if depth == 0 {
                    break;
                }
            }
            if loop_head.search(rstrip(&clean[..at]), 0).is_some() {
                return true;
            }
        } else if do_head.search(head, 0).is_some() {
            return true;
        }
        opening = enclosing(pairs, o).map(|b| b.0);
    }
    false
}

/// `variants(source, name)`; `None` where `brace_pairs`'s kernel hands back.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut out: Vec<(String, Text)> = vec![];
    let Some(part) = view(source, name) else { return Some(out) };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize)? {
        Some(p) if !p.is_empty() => p,
        _ => return Some(out),
    };
    let labels = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*:(?![:>])"));
    if re(r"\bgoto\b").search(body, 0).is_some()
        || labels.find_all(body).iter().any(|m| {
            let w: String = group(body, m, 1).iter().collect();
            w != "case" && w != "default"
        })
    {
        return Some(out);
    }
    let assign = re(&format!(r"({IDENT})\s*=(?!=)\s*([^;{{}}]+);\Z"));
    let mut sorted = pairs.clone();
    sorted.sort();
    for block in sorted {
        if block.0 == part.opening {
            continue;
        }
        let units = statements(clean, block.0 as isize + 1, block.1 as isize)?;
        let mut assigns: Vec<(Text, Vec<(usize, usize)>)> = vec![];
        for (start, end) in units {
            let text = strip(slice(clean, start, end));
            if let Some(hit) = assign.match_at(text, 0) {
                let var = group(text, &hit, 1).to_vec();
                match assigns.iter_mut().find(|(n, _)| *n == var) {
                    Some((_, sites)) => sites.push((start, end)),
                    None => assigns.push((var, vec![(start, end)])),
                }
            }
        }
        for (var, sites) in &assigns {
            if sites.len() < 2 {
                continue;
            }
            let Some((type_, stars)) = local_declaration(clean, part.opening, var) else { continue };
            if stars.is_empty() || re(&format!(r"(?&)\s*{}\b", esc(var))).search(body, 0).is_some() {
                continue;
            }
            if in_loop(clean, &pairs, block, part.opening) {
                continue;
            }
            for number in 2..=sites.len() {
                let (start, _) = sites[number - 1];
                let between = slice(clean, sites[number - 2].1, start);
                if mentions(between, var).is_empty() {
                    continue;
                }
                if !mentions(slice(clean, block.1 + 1, part.end), var).is_empty() {
                    continue;
                }
                let fresh: Text = {
                    let mut f = var.clone();
                    f.extend(s(&number.to_string()));
                    f
                };
                if re(&format!(r"\b{}\b", esc(&fresh))).search(clean, 0).is_some() {
                    continue;
                }
                let mut edits: Vec<Edit> = vec![];
                for at in mentions(slice(clean, start, block.1), var) {
                    edits.push((start + at, start + at + var.len(), fresh.clone()));
                }
                let nl = (find_char(clean, '\n', part.opening) + 1) as usize;
                let lead = re(r"[ \t]*").match_at(slice_from(source, nl), 0).unwrap()[1].unwrap();
                let indent: Text = if lead == 0 { s("  ") } else { slice_from(source, nl)[..lead].to_vec() };
                let mut ins = indent;
                ins.extend_from_slice(&type_);
                ins.push(' ');
                ins.extend_from_slice(&stars);
                ins.extend_from_slice(&fresh);
                ins.extend(s(";\n"));
                edits.push((nl, nl, ins));
                let text = edit(source, &edits);
                if text != source && !out.iter().any(|r| r.1 == text) {
                    out.push((FAMILY.into(), text));
                }
            }
        }
    }
    let _ = (cs, py_isspace);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_pointer_web_split.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s_(&cs(f)), s_(t)])),
            None => "ni".into(),
        }),
        n if n.starts_with("local_pointer_web_split.") => Some("ni".into()),
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
