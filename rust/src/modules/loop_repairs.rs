//! loop_repairs.py: bounded induction-variable alternatives, with no loop condition inversion or speculative trip count.
//! `variants(source, name)` answers the candidate sources (at most 4). Back-references and group numbers are as in Python.
use super::csource::{blank, find, strip};
use super::{cs, escape, rx};
use crate::pyre::Regex;

/// `IDENT`.
pub const IDENT: &str = r"[A-Za-z_]\w*";
/// `TYPE`.
pub const TYPE: &str = r"(?:f32|f64|s32|u32|s16|u16|s8|u8|float|double|int|char)";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn g(m: &[Option<usize>], k: usize) -> Option<(usize, usize)> {
    Some((m[2 * k]?, m[2 * k + 1]?))
}

fn gs(t: &[char], m: &[Option<usize>], k: usize) -> String {
    let (a, b) = g(m, k).unwrap();
    t[a..b].iter().collect()
}

fn fullmatch(p: &str, t: &[char]) -> bool {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0).is_some()
}

fn count(word: &str, t: &[char]) -> usize {
    re(&format!(r"\b{word}\b")).find_all(t).len()
}

/// Apply `(start, end, new)` edits last-first at offsets relative to `opening`, and keep the text when it is new.
fn add(result: &mut Vec<Vec<char>>, source: &[char], opening: usize, mut edits: Vec<(usize, usize, Vec<char>)>) {
    let mut text = source.to_vec();
    edits.sort();
    for (a, b, new) in edits.into_iter().rev() {
        let mut next = text[..opening + a].to_vec();
        next.extend(new);
        next.extend_from_slice(&text[opening + b..]);
        text = next;
    }
    if !result.contains(&text) {
        result.push(text);
    }
}

/// `variants(source, name)`: candidate sources (Python returns a list of strings).
pub fn variants(source: &[char], name: &[char]) -> Vec<Vec<char>> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    // Python: `clean.find('{', a, b)` is -1 when there is no body; the body is then empty-ish and nothing matches.
    let Some(open) = clean[span.0..span.1].iter().position(|&c| c == '{') else { return vec![] };
    let opening = span.0 + open;
    let body = &clean[opening..span.1];
    if body.contains(&'#') || re(r"\bvolatile\b|__repair_cursor").search(body, 0).is_some() {
        return vec![];
    }
    // A narrowly recognized string-style latch: test the loaded byte before advancing the cursor.
    let latch_re = re(&format!(
        r"\b({IDENT})\s*:\s*({IDENT})\s*\+=\s*1\s*;\s*if\s*\(\s*({IDENT})\s*==\s*0\s*\)\s*return\s+NULL\s*;\s*\3\s*=\s*\*\s*\2\s*;\s*if\s*\(\s*\3\s*==\s*({IDENT})\s*\)\s*return\s+\2\s*;\s*goto\s+\1\s*;"
    ));
    if let Some(latch) = latch_re.search(body, 0) {
        let (label, pointer, value, needle) = (gs(body, &latch, 1), gs(body, &latch, 2), gs(body, &latch, 3), gs(body, &latch, 4));
        let (l0, l1) = g(&latch, 0).unwrap();
        if count(&label, body) == 2 && fullmatch(&format!(r"\s*}}\s*return\s+{}\s*;\s*}}", esc(&cs(&pointer))), &body[l1..]) {
            let replacement = format!(
                "{label}: if({value}==0) return NULL; {pointer}++; {value}=*{pointer}; if({value}!={needle}) goto {label};"
            );
            let mut out = source[..opening + l0].to_vec();
            out.extend(cs(&replacement));
            out.extend_from_slice(&source[opening + l1..]);
            return vec![out];
        }
    }
    if re(r"\b(?:goto|continue|break)\b").search(body, 0).is_some() {
        return vec![];
    }
    let loops = re(r"\bdo\s*\{").find_all(body);
    if loops.len() != 1 {
        return vec![];
    }
    let (loop_start, loop_end) = g(&loops[0], 0).unwrap();
    let (mut depth, mut end) = (1i64, loop_end);
    while end < body.len() && depth != 0 {
        depth += (body[end] == '{') as i64 - (body[end] == '}') as i64;
        end += 1;
    }
    if depth != 0 {
        return vec![];
    }
    let Some(condition) = re(&format!(r"\s*while\s*\(\s*({IDENT})\s*<\s*({IDENT})\s*\)\s*;")).match_at(&body[end..], 0) else {
        return vec![];
    };
    let index = gs(&body[end..], &condition, 1);
    let bound = gs(&body[end..], &condition, 2);
    let cond_end = condition[1].unwrap();
    let inner = &body[loop_end..end - 1];
    let prefix = &body[..loop_start];
    if re(&format!(r"\b{index}\s*=\s*0\s*;")).search(prefix, 0).is_none() {
        return vec![];
    }
    if re(&format!(r"\b{index}\s*(?:\+\+|\+=|=)|\+\+\s*{index}\b")).find_all(inner).len() != 1 {
        return vec![];
    }
    if re(&format!(r"\b{index}\s*(?:\+\+|\+=\s*1)\s*;")).search(inner, 0).is_none() {
        return vec![];
    }
    let mut result: Vec<Vec<char>> = vec![];

    let step_re = re(&format!(r"\b({IDENT})\s*\+=\s*(\d+)\s*;"));
    for step in step_re.find_all(inner).into_iter().take(3) {
        let pointer = gs(inner, &step, 1);
        let Ok(stride) = gs(inner, &step, 2).parse::<u64>() else { continue };
        if pointer == index || !(1..=64).contains(&stride) {
            continue;
        }
        let mut decl = re(&format!(r"\b({TYPE})\s*\*\s*{pointer}\s*=\s*({IDENT})\s*;")).search(prefix, 0);
        let mut assign = None;
        if decl.is_none() {
            decl = re(&format!(r"\b({TYPE})\s*\*\s*{pointer}\s*;")).search(prefix, 0);
            assign = re(&format!(r"\b{pointer}\s*=\s*({IDENT})\s*;")).search(prefix, 0);
        }
        // `decl.lastindex == 1 and not assign`: the declaration came from the second pattern and no assignment was found
        let Some(decl) = decl else { continue };
        let from_second = decl.get(4).copied().flatten().is_none();
        if from_second && assign.is_none() {
            continue;
        }
        let base = match &assign {
            Some(a) => gs(prefix, a, 1),
            None => gs(prefix, &decl, 2),
        };
        let accesses = re(&format!(r"\b{pointer}\s*\[\s*(\d+)\s*\]")).find_all(inner);
        let (s0, s1) = g(&step, 0).unwrap();
        let mut covered: Vec<(usize, usize)> = accesses.iter().map(|m| g(m, 0).unwrap()).collect();
        covered.push((s0, s1));
        let word = re(&format!(r"\b{pointer}\b"));
        if accesses.is_empty()
            || word.find_all(inner).iter().any(|m| {
                let p = m[0].unwrap();
                !covered.iter().any(|&(a, b)| a <= p && p < b)
            })
        {
            continue;
        }
        // No uses after the loop, escaped pointers, or hidden reassignments outside this one loop.
        let after = end + cond_end;
        if word.search(&body[after.min(body.len())..], 0).is_some() {
            continue;
        }
        let before_uses = word.find_all(prefix).len();
        if before_uses != if assign.is_some() { 2 } else { 1 } {
            continue;
        }
        let (d0, d1) = g(&decl, 0).unwrap();
        let mut edits = vec![(d0, d1, vec![]), (loop_end + s0, loop_end + s1, vec![])];
        if let Some(a) = &assign {
            let (a0, a1) = g(a, 0).unwrap();
            edits.push((a0, a1, vec![]));
        }
        let dtype = gs(prefix, &decl, 1);
        for m in &accesses {
            let (m0, m1) = g(m, 0).unwrap();
            edits.push((loop_end + m0, loop_end + m1, cs(&format!("(({dtype} *){base})[{index}*{stride}+{}]", gs(inner, m, 1)))));
        }
        add(&mut result, source, opening, edits);
    }

    // Reverse direction: only explicit base[index*stride+constant] loads/stores with typed base.
    let access = re(&format!(r"\b({IDENT})\s*\[\s*{index}\s*\*\s*(\d+)\s*(?:\+\s*(\d+))?\s*\]"));
    if let Some(first) = access.search(inner, 0) {
        if !strip_end_paren(prefix) {
            let base = gs(inner, &first, 1);
            let Ok(stride) = gs(inner, &first, 2).parse::<u64>() else { return finish(result, source, opening, &clean, span, name, body, end, cond_end, &bound) };
            let mut hay: Vec<char> = clean[span.0..opening].to_vec();
            hay.extend_from_slice(prefix);
            let decl = re(&format!(r"\b({TYPE})\s*\*\s*{base}\b")).search(&hay, 0);
            let hits: Vec<_> = access
                .find_all(inner)
                .into_iter()
                .filter(|m| gs(inner, m, 1) == base && gs(inner, m, 2).parse::<u64>().ok() == Some(stride))
                .collect();
            if let Some(decl) = decl {
                if (1..=64).contains(&stride) && !hits.is_empty() && count(&base, inner) == hits.len() {
                    // Place initialization before do, preserving the original entry guard.
                    let mut edits = vec![
                        (1, 1, cs(&format!("\n{} *__repair_cursor;\n", gs(&hay, &decl, 1)))),
                        (loop_start, loop_start, cs(&format!("__repair_cursor = {base};\n"))),
                        (end - 1, end - 1, cs(&format!("\n__repair_cursor += {stride};\n"))),
                    ];
                    for m in &hits {
                        let (m0, m1) = g(m, 0).unwrap();
                        let c = g(m, 3).map(|_| gs(inner, m, 3)).unwrap_or_else(|| "0".into());
                        edits.push((loop_end + m0, loop_end + m1, cs(&format!("__repair_cursor[{c}]"))));
                    }
                    add(&mut result, source, opening, edits);
                }
            }
        }
    }
    finish(result, source, opening, &clean, span, name, body, end, cond_end, &bound)
}

/// `prefix.rstrip().endswith(')')`.
fn strip_end_paren(prefix: &[char]) -> bool {
    let t = strip(prefix);
    // rstrip only: strip() also drops leading blanks, which cannot change what the last character is
    t.last() == Some(&')')
}

#[allow(clippy::too_many_arguments)]
fn finish(
    mut result: Vec<Vec<char>>,
    source: &[char],
    opening: usize,
    clean: &[char],
    span: (usize, usize),
    name: &[char],
    body: &[char],
    end: usize,
    cond_end: usize,
    bound: &str,
) -> Vec<Vec<char>> {
    let _ = source;
    let tail = &body[(end + cond_end).min(body.len())..];
    if fullmatch(r"\s*}", tail) && re(&format!(r"\bvoid\s+{}\s*\(", esc(name))).search(&clean[span.0..opening], 0).is_some() {
        let guard_re = re(&format!(r"\bif\s*\(\s*{bound}\s*>\s*0\s*\)\s*do\b"));
        for text in result.clone() {
            if let Some(guard) = guard_re.search(&text[opening..], 0) {
                let (a, b) = (opening + guard[0].unwrap(), opening + guard[1].unwrap());
                let mut t = text[..a].to_vec();
                t.extend(cs(&format!("if({bound}<=0)return;do")));
                t.extend_from_slice(&text[b..]);
                result.push(t);
            }
        }
    }
    result.truncate(4);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |v| s(v))),
        _ => None,
    }
}
