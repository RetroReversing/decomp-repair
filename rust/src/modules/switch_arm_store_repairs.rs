//! switch_arm_store_repairs.py: `v = X;` in every switch arm and one `G = v;` after the switch becomes `G = X;` in every
//! arm. Complete for every argument (no keep-Python domain).
use super::csource::{blank, find};
use super::loop_address_hoist_repairs::bracket;
use super::pattern_repairs::{re, slice, slice_from};
use super::wave3_m_util::{grp, strip};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "switch_arm_store";
const IDENT: &str = r"[A-Za-z_]\w*";
const EFFECT: &str = r"\b(?!sizeof\b|case\b)[A-Za-z_]\w*\s*\(|\+\+|--|(?<![=!<>])=(?!=)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn next(text: &[char], mut at: usize) -> usize {
    while at < text.len() && py_isspace(text[at]) {
        at += 1;
    }
    at
}

fn top_breaks(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let brk = re(r"break\s*;");
    let (mut spans, mut depth, mut at) = (vec![], 0i64, start);
    while at < end {
        let c = clean[at];
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
        } else if depth == 0 {
            if let Some(hit) = brk.match_at(clean, at) {
                if !(at > start && (clean[at - 1].is_alphanumeric() || clean[at - 1] == '_')) {
                    spans.push((at, hit[1].unwrap()));
                    at = hit[1].unwrap();
                    continue;
                }
            }
        }
        at += 1;
    }
    spans
}

fn last_statement(text: &[char]) -> Option<(usize, Text)> {
    if text.contains(&'{') || text.contains(&'}') {
        return None;
    }
    let pieces = re(r"[^;]+;").find_all(text);
    let last = pieces.last()?;
    Some((last[0].unwrap(), slice(text, last[0].unwrap(), last[1].unwrap()).to_vec()))
}

fn encloses_plainly(clean: &[char], close: usize, floor: usize) -> bool {
    let (mut depth, mut at) = (0i64, close as isize);
    while at >= floor as isize {
        let c = clean[at as usize];
        if c == '}' {
            depth += 1;
        } else if c == '{' {
            depth -= 1;
            if depth == 0 {
                let mut before = &clean[..at as usize];
                while let Some(&l) = before.last() {
                    if py_isspace(l) { before = &before[..before.len() - 1] } else { break }
                }
                return matches!(before.last(), Some(';') | Some('{') | Some('}')) && at != 0;
            }
        }
        at -= 1;
    }
    false
}

type Arm = (Text, Text, (usize, usize));

fn arms(clean: &[char], brace: usize, stop: usize) -> Option<Vec<Arm>> {
    let inner_start = brace + 1;
    let breaks = top_breaks(clean, inner_start, stop);
    if breaks.len() < 2 || !strip(slice(clean, breaks.last().unwrap().1, stop)).is_empty() {
        return None;
    }
    let labels_re = re(r"\s*(?:(?:case\s+[^:;{}]+|default)\s*:\s*)+");
    let assign_re = re(&format!(r"(?s)\s*({IDENT})\s*=(?!=)\s*(.+?)\s*$"));
    let mut out: Vec<Arm> = vec![];
    let mut floor = inner_start;
    for (first, last) in breaks {
        let text = slice(clean, floor, first);
        let labels = labels_re.match_at(text, 0)?;
        let le = labels[1].unwrap();
        let body = slice_from(text, le);
        let (fstart, ftext) = last_statement(body)?;
        if !strip(slice_from(body, fstart + ftext.len())).is_empty() {
            return None;
        }
        let mut stmt: &[char] = &ftext;
        while stmt.last() == Some(&';') {
            stmt = &stmt[..stmt.len() - 1];
        }
        let assign = assign_re.match_at(stmt, 0)?;
        let lead = ftext.iter().take_while(|&&c| py_isspace(c)).count();
        let base = floor + le + fstart + lead;
        out.push((grp(stmt, &assign, 1).unwrap().to_vec(), grp(stmt, &assign, 2).unwrap().to_vec(), (base, floor + le + fstart + ftext.len())));
        floor = last;
    }
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (start..end.min(clean.len())).find(|&k| clean[k] == '{') else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(slice(&clean, start, end), 0).is_some() {
        return vec![];
    }
    let mut switches: Vec<(usize, usize)> = vec![];
    for m in re(r"\bswitch\s*\(").find_all(slice(&clean, opening, end)) {
        let paren = opening + m[1].unwrap() - 1;
        let close = bracket(&clean, paren, '(', ')');
        if close < 0 {
            continue;
        }
        let brace = next(&clean, close as usize + 1);
        if brace < end && clean[brace] == '{' {
            let stop = bracket(&clean, brace, '{', '}');
            if stop > 0 {
                switches.push((brace, stop as usize));
            }
        }
    }
    let store_re = re(&format!(r"\s*({IDENT})\s*=(?!=)\s*({IDENT})\s*;"));
    for (brace, stop) in switches {
        let Some(arms) = arms(&clean, brace, stop) else { continue };
        if arms.is_empty() || arms.iter().any(|a| a.0 != arms[0].0) {
            continue;
        }
        let var = arms[0].0.clone();
        let mut at = stop + 1;
        loop {
            at = next(&clean, at);
            if at < end && clean[at] == '}' && encloses_plainly(&clean, at, opening) {
                at += 1;
                continue;
            }
            break;
        }
        let Some(store) = store_re.match_at(&clean, at) else { continue };
        let (target, svar) = (grp(&clean, &store, 1).unwrap().to_vec(), grp(&clean, &store, 2).unwrap());
        if svar != var.as_slice() || target == var {
            continue;
        }
        let region = slice(&clean, opening, end);
        if re(&format!(r"(?<![\w.>]){}\b", esc(&var))).find_all(region).len() != arms.len() + 2 {
            continue;
        }
        let t = esc(&target);
        let mention = re(&format!(r"(?<![\w.>]){t}\b|{EFFECT}"));
        if arms.iter().any(|a| mention.search(&a.1, 0).is_some()) {
            continue;
        }
        let decl = super::pattern_repairs::re_m(&format!(
            r"^[ \t]*(?!return\b|goto\b|else\b)[A-Za-z_][\w \t*]*[ \t*]{t}[ \t]*(?:\[[^\]]*\])?[ \t]*(?:=[^;]*)?;"
        ));
        if decl.search(region, 0).is_some() {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for a in &arms {
            let mut r = target.clone();
            r.extend(cs(" = "));
            r.extend_from_slice(&a.1);
            r.push(';');
            edits.push((a.2 .0, a.2 .1, r));
        }
        let (ss, se) = (store[0].unwrap(), store[1].unwrap());
        let line = (0..ss).rev().find(|&k| clean[k] == '\n').map_or(0, |k| k + 1);
        let tail = match (se..clean.len()).find(|&k| clean[k] == '\n') {
            Some(k) => k + 1,
            None => clean.len(),
        };
        let alone = strip(slice(&clean, line, ss)).is_empty() && strip(slice(&clean, se, tail)).is_empty();
        edits.push(if alone { (line, tail, vec![]) } else { (ss, se, vec![]) });
        let mut text = source.to_vec();
        edits.sort();
        for (first, last, new) in edits.into_iter().rev() {
            let mut t2 = slice(&text, 0, first).to_vec();
            t2.extend(new);
            t2.extend_from_slice(slice_from(&text, last));
            text = t2;
        }
        return vec![(FAMILY.to_string(), text)];
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_arm_store_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
