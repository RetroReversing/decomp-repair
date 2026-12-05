//! lockstep_pointer_fold.py: a second pointer that walks a loop in lockstep with the first, written as an offset from the
//! first. Complete for every argument.
use super::csource::{rfind_char, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "lockstep_pointer_fold";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn size(word: &str) -> Option<u32> {
    Some(match word {
        "u8" | "s8" | "char" | "void" => 1,
        "u16" | "s16" | "short" => 2,
        "u32" | "s32" | "int" | "f32" | "float" => 4,
        _ => return None,
    })
}

fn emptied_if() -> crate::pyre::Regex {
    re_m(&format!(
        r"^[ \t]*if[ \t]*\([ \t]*{IDENT}[ \t]*\)[ \t]*\n[ \t]*\{{[ \t\n]*\}}[ \t]*\n[ \t]*else[ \t]*\n[ \t]*\{{[ \t\n]*\}}[ \t]*\n"
    ))
}

/// `(pointee word, declared type text)` of a one-star local `T *name;`.
fn pointer(clean: &[char], base: usize, end: usize, name: &[char]) -> Option<(String, String)> {
    let r = re_m(&format!(r"^[ \t]*((?:unsigned\s+)?{IDENT})[ \t]*\*[ \t]*{}[ \t]*;", st(&escape(name))));
    let region = slice(clean, base, end);
    let hit = r.search(region, 0)?;
    let g = group(region, &hit, 1);
    let word = g.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).last()?;
    let squashed = sub(&re(r"\s+"), g, &[' ']);
    Some((st(word), format!("{} *", st(&squashed))))
}

fn loops(clean: &[char], base: usize, end: usize) -> Vec<(usize, usize)> {
    let mut found = vec![];
    let region = slice(clean, base, end);
    let r = re(r"\bdo\s*\{");
    let w = re(r"\s*while\s*\([^;]*\)\s*;");
    for hit in r.find_all(region) {
        let opening = base + hit[1].unwrap() - 1;
        if let Some(stop) = close(clean, opening, '{', '}') {
            if w.match_at(slice(clean, stop, end), 0).is_some() {
                found.push((opening, stop));
            }
        }
    }
    found
}

fn line(clean: &[char], start: usize, stop: usize) -> (usize, usize) {
    let line_start = (rfind_char(clean, '\n', start) + 1) as usize;
    if super::wave3_m_util::strip(&clean[line_start..start]).is_empty() {
        if let Some(t) = re(r"[ \t]*\n").match_at(slice(clean, stop, clean.len()), 0) {
            return (line_start, stop + t[1].unwrap());
        }
    }
    (start, stop)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, base, end) = (&part.clean, part.opening + 1, part.end);
    let mut result: Vec<(String, Text)> = vec![];
    let mut done: Vec<Text> = vec![];
    let step_re = re(&format!(r"(?<![\w.>*])({IDENT})[ \t]*\+=[ \t]*({NUMBER})[ \t]*;"));
    for (opening, stop) in loops(clean, base, end) {
        let region = &clean[opening..stop];
        let steps: Vec<(Text, Text, usize, usize)> = step_re
            .find_all(region)
            .iter()
            .map(|m| (group(region, m, 1).to_vec(), group(region, m, 2).to_vec(), m[0].unwrap() + opening, m[1].unwrap() + opening))
            .collect();
        for (q, amount, q_start, q_end) in &steps {
            if done.contains(q) {
                continue;
            }
            for (walk, walk_amount, w_start, w_end) in &steps {
                if walk == q || walk_amount != amount {
                    continue;
                }
                if let Some(edits) = fold(clean, base, end, opening, stop, q, walk, (*q_start, *q_end), (*w_start, *w_end)) {
                    done.push(q.clone());
                    let plain = edit(source, &edits);
                    result.push((FAMILY.to_string(), plain.clone()));
                    let emptied = sub(&emptied_if(), &plain, &[]);
                    if emptied != plain {
                        result.push((FAMILY.to_string(), emptied));
                    }
                    break;
                }
            }
        }
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn fold(clean: &[char], base: usize, end: usize, opening: usize, stop: usize, q: &[char], walk: &[char], q_step: (usize, usize), w_step: (usize, usize)) -> Option<Vec<Edit>> {
    let (qk, wk) = (pointer(clean, base, end, q)?, pointer(clean, base, end, walk)?);
    if size(&qk.0).is_none() || size(&qk.0) != size(&wk.0) {
        return None;
    }
    let (qe, we) = (st(&escape(q)), st(&escape(walk)));
    let set_re = re(&format!(r"(?<![\w.>*]){qe}[ \t]*=(?!=)[ \t]*([^;]*);"));
    let region = slice(clean, base, end);
    let sets: Vec<(usize, usize, Text)> = set_re.find_all(region).iter().map(|s| (base + s[0].unwrap(), base + s[1].unwrap(), group(region, s, 1).to_vec())).collect();
    if sets.is_empty() {
        return None;
    }
    let derived_re = re(&format!(r"(?:{we}[ \t]*\+[ \t]*({NUMBER})[ \t]*)\Z"));
    let mut offsets: Vec<Text> = vec![];
    for (start, _, rest) in &sets {
        let d = derived_re.match_at(rest, 0)?;
        if *start > opening {
            return None;
        }
        let o = group(rest, &d, 1).to_vec();
        if !offsets.contains(&o) {
            offsets.push(o);
        }
    }
    if offsets.len() != 1 {
        return None;
    }
    let offset = st(&offsets[0]);
    let write = re(&format!(r"(?<![\w.>*]){we}[ \t]*(?:[-+*/|&^]|<<|>>)?=(?!=)"));
    if write.search(slice(clean, sets[sets.len() - 1].1, opening), 0).is_some() {
        return None;
    }
    let (low, high) = if q_step <= w_step { (q_step, w_step) } else { (w_step, q_step) };
    let word = re(&format!(r"\b{qe}\b"));
    if word.search(slice(clean, low.1, high.0), 0).is_some() {
        return None;
    }
    let mut spans: Vec<(usize, usize)> = sets.iter().map(|s| (s.0, s.1)).collect();
    spans.push(q_step);
    let mut reads = vec![];
    let decl = re(&format!(r"(?:[ \t]*(?:unsigned\s+)?{IDENT}[ \t]*\*[ \t]*)\Z"));
    let semi = re(r"[ \t]*;");
    for hit in word.find_all(region) {
        let position = base + hit[0].unwrap();
        if spans.iter().any(|&(s, e)| s <= position && position < e) {
            continue;
        }
        if opening < position && position < stop {
            reads.push(position);
        } else {
            let after = slice(clean, base + hit[1].unwrap(), base + hit[1].unwrap() + 4);
            let ls = (rfind_char(clean, '\n', position) + 1) as usize;
            if !(semi.match_at(after, 0).is_some() && decl.match_at(&clean[ls..position], 0).is_some()) {
                return None;
            }
        }
    }
    let mut replacement = format!("({} + {offset})", st(walk));
    if qk.0 != wk.0 {
        replacement = format!("(({}) {replacement})", qk.1);
    }
    let mut edits: Vec<Edit> = reads.iter().map(|&p| (p, p + q.len(), cs(&replacement))).collect();
    for &(s, e) in &spans {
        let (a, b) = line(clean, s, e);
        edits.push((a, b, vec![]));
    }
    Some(edits)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "lockstep_pointer_fold.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
