//! increment_old_value_copy.py: a loaded value stored plus a constant and tested afterwards, the old value held in a
//! local of its own and the local advanced in place. Complete for every argument.
use super::csource::{sl, strip};
use super::integer_repair_support::{edit, locals_for, view, IDENT, NUMBER};
use super::pattern_repairs::re;
use super::wave3_m_util::{fullmatch, grp, rfind_ch, span};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;
type Edit = (usize, usize, Text);

const FAMILY: &str = "increment_old_value_copy";
const EARLY: &str = "increment_old_value_copy_early";
const IN_PLACE: &str = "increment_in_place_store";
const LIMIT: usize = 8;
const BEHIND: usize = 4;
const AHEAD: usize = 8;
pub const WIDE: &str = r"(?:s32|u32|int|unsigned\s+int|unsigned|signed\s+int)";

fn st(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn keyword(text: &[char]) -> bool {
    re(r"(?:if|else|for|while|do|switch|return|goto|case|default|break|continue)\b").match_at(text, 0).is_some()
}

pub fn assignment(text: &[char]) -> Option<(Text, Text)> {
    let mut depth = 0i64;
    for (at, &c) in text.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let after = text.get(at + 1).copied();
                // `text[at-1:at]` is '' at 0, and '' is `in` any string: an `=` first of all is never an assignment
                let before_ok = at > 0 && !"=<>!+-*/%&|^".contains(text[at - 1]);
                if after != Some('=') && before_ok {
                    return Some((strip(&text[..at]).to_vec(), strip(&text[at + 1..]).to_vec()));
                }
            }
            _ => {}
        }
    }
    None
}

pub fn closes_at_end(text: &[char]) -> bool {
    let mut depth = 0i64;
    for (at, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth == 0 { return at == text.len() - 1; }
    }
    false
}

pub fn strip_wrap(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    let cast = re(&format!(r"\(\s*{WIDE}\s*\)\s*"));
    loop {
        if let Some(c) = cast.match_at(&text, 0) {
            text = strip(&text[c[1].unwrap()..]).to_vec();
        } else if text.first() == Some(&'(') && closes_at_end(&text) {
            text = strip(&text[1..text.len() - 1]).to_vec();
        } else {
            return text;
        }
    }
}

pub fn increment(right: &[char], name: &[char]) -> Option<(String, Text)> {
    let right = strip_wrap(right);
    let n = esc(name);
    if let Some(h) = fullmatch(&[&cs(&format!(r"{n}\s*([+-])\s*({NUMBER})"))], 0, &right) {
        return Some((st(grp(&right, &h, 1).unwrap()), grp(&right, &h, 2).unwrap().to_vec()));
    }
    fullmatch(&[&cs(&format!(r"({NUMBER})\s*\+\s*{n}"))], 0, &right).map(|h| ("+".to_string(), grp(&right, &h, 1).unwrap().to_vec()))
}

pub fn writes(text: &[char], name: &[char]) -> bool {
    let n = esc(name);
    re(&format!(r"(?<![\w.]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.]){n}\s*(?:\+\+|--)|(?:\+\+|--)\s*{n}\b|(?<!&)&\s*{n}\b")).search(text, 0).is_some()
}

fn indent(clean: &[char], at: usize) -> Text {
    let line = rfind_ch(clean, '\n', 0, at).map_or(0, |p| p + 1);
    let lead = sl(clean, line, at);
    if strip(lead).is_empty() { lead.to_vec() } else { cs(" ") }
}

fn fresh(source: &[char], base: &[char]) -> Text {
    let mut name = format!("{}_old", st(base));
    let mut number = 1;
    while re(&format!(r"\b{name}\b")).search(source, 0).is_some() {
        number += 1;
        name = format!("{}_old{number}", st(base));
    }
    cs(&name)
}

fn near(segments: &[(usize, usize, char)], index: usize, stop: usize, reads: &[Vec<Option<usize>>]) -> bool {
    let first = stop + 1 + span(&reads[0], 0).0;
    let count = segments.iter().skip(index + 1).filter(|(_, end, _)| *end < first).count();
    count <= AHEAD
}

fn j(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

#[allow(clippy::too_many_arguments)]
fn site(source: &[char], part: &super::integer_repair_support::View, segments: &[(usize, usize, char)], index: usize, begin: usize, stop: usize,
        left: &[char], var: &[char], decl: &super::integer_repair_support::Decl, sign: &str, constant: &[char], label: &Regex) -> Vec<(String, Text)> {
    let clean = &part.clean;
    let after = sl(clean, stop + 1, part.end - 1).to_vec();
    if writes(&after, var) || label.search(&after, 0).is_some() { return vec![]; }
    let v = esc(var);
    let reads = re(&format!(r"(?<![\w.])(?<!->){v}\b(?!\s*:)")).find_all(&after);
    let mut loaded: Option<usize> = None;
    let lo = index.saturating_sub(BEHIND);
    let lo = lo.max(0);
    let mut back = index as isize - 1;
    while back >= lo as isize {
        let (start, end, mark) = segments[back as usize];
        let text = strip(sl(clean, start, end)).to_vec();
        if mark != ';' { break; }
        if keyword(&text) {
            if writes(&text, var) { break; }
            back -= 1;
            continue;
        }
        let assigned = assignment(&text);
        if let Some((l, r)) = &assigned {
            if l == var {
                if re(&format!(r"(?<![\w.]){v}\b")).search(r, 0).is_none() { loaded = Some(back as usize); }
                break;
            }
        }
        if writes(&text, var) { break; }
        back -= 1;
    }
    let mut out = vec![];
    let ind = indent(clean, begin);
    let inc = j(&[var, &cs(" = "), var, &cs(&format!(" {sign} ")), constant, &cs(";")]);
    if !reads.is_empty() {
        let Some(loaded) = loaded else { return vec![] };
        if !near(segments, index, stop, &reads) { return vec![]; }
        let old = fresh(source, var);
        let ty = decl.type_(part);
        let declare: Edit = (decl.end, decl.end, j(&[&cs("\n"), &indent(clean, decl.start), ty, &cs(" "), &old, &cs(";")]));
        let flips: Vec<Edit> = reads.iter().map(|h| { let (a, b) = span(h, 0); (stop + 1 + a, stop + 1 + b, old.clone()) }).collect();
        let copy = j(&[&old, &cs(" = "), var, &cs(";")]);
        let store = j(&[left, &cs(" = "), var, &cs(";")]);
        let mut e = vec![declare.clone(), (begin, stop + 1, j(&[&copy, &cs("\n"), &ind, &inc, &cs("\n"), &ind, &store]))];
        e.extend(flips.iter().cloned());
        out.push((FAMILY.to_string(), edit(source, &e)));
        if loaded != index - 1 {
            let at = segments[loaded].1 + 1;
            let mut e = vec![declare, (at, at, j(&[&cs("\n"), &ind, &copy])), (begin, stop + 1, j(&[&inc, &cs("\n"), &ind, &store]))];
            e.extend(flips);
            out.push((EARLY.to_string(), edit(source, &e)));
        }
    } else if let Some(loaded) = loaded {
        for back in loaded + 1..index {
            let (start, end, _) = segments[back];
            let t = strip(sl(clean, start, end)).to_vec();
            if let Some(c) = fullmatch(&[&cs(&format!(r"({IDENT})\s*=\s*{v}"))], 0, &t) {
                let c1 = esc(grp(&t, &c, 1).unwrap());
                if re(&format!(r"(?<![\w.]){c1}\b")).search(&after, 0).is_some() {
                    out.push((IN_PLACE.to_string(), edit(source, &[(begin, stop + 1, j(&[&inc, &cs("\n"), &ind, left, &cs(" = "), var, &cs(";")]))])));
                    break;
                }
            }
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|volatile)\b").search(part.body(), 0).is_some() { return vec![]; }
    let clean = &part.clean;
    let wide = cs(WIDE);
    let mut scalars: Vec<(Text, super::integer_repair_support::Decl)> = vec![];
    for d in locals_for(&part) {
        if fullmatch(&[&wide], 0, d.type_(&part)).is_some() {
            let n = d.name(&part).to_vec();
            match scalars.iter_mut().find(|(k, _)| *k == n) { Some(slot) => slot.1 = d, None => scalars.push((n, d)) }
        }
    }
    if scalars.is_empty() { return vec![]; }
    let segments = crate::scan::segments(clean, part.opening as isize + 1, part.end as isize - 1).unwrap_or_default();
    let label = rx(&[&cs(&format!(r"^[ \t]*(?!(?:case|default)\b){IDENT}[ \t]*:(?!:)"))], MULTILINE);
    let mut results: Vec<(String, Text)> = vec![];
    for (index, &(begin, stop, mark)) in segments.iter().enumerate() {
        let text0 = strip(sl(clean, begin, stop));
        if mark != ';' { continue; }
        let probe: Text = if text0.is_empty() { cs(";") } else { text0.to_vec() };
        if keyword(&probe) { continue; }
        let text = text0.to_vec();
        let Some((left, right)) = assignment(&text) else { continue };
        for (var, decl) in &scalars {
            let Some((sign, constant)) = increment(&right, var) else { continue };
            if re(&format!(r"\b{}\b", st(var))).search(&left, 0).is_some() { continue; }
            results.extend(site(source, &part, &segments, index, begin, stop, &left, var, decl, &sign, &constant, &label));
        }
    }
    let mut found: Vec<(String, Text)> = vec![];
    for (family, text) in results {
        if text != source && !found.iter().any(|(_, t)| *t == text) { found.push((family, text)); }
    }
    found.truncate(LIMIT);
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "increment_old_value_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
