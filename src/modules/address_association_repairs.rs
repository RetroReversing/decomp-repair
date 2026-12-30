//! address_association_repairs.py: bounded byte-pointer address association hypotheses.
//! `variants(source, name)` answers `[('address_association', text), ...]`.
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, IDENT, NUMBER};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, rstrip, span};
use super::register_repairs::unwrap;
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
const LIMIT: usize = 12;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn count(t: &[char], ch: char) -> usize {
    t.iter().filter(|&&c| c == ch).count()
}

fn fullmatch(p: &str, t: &[char]) -> bool {
    re(&format!("(?:{p})\\Z")).match_at(t, 0).is_some()
}

fn index_of(t: &[char], ch: char) -> Option<usize> {
    t.iter().position(|&c| c == ch)
}

/// `terms(text)`: the top-level `+` operands.
pub fn terms(text: &[char]) -> Vec<Text> {
    let text = unwrap(text);
    let mut depth = 0i64;
    for (index, &ch) in text.iter().enumerate() {
        depth += (ch == '(' || ch == '[') as i64 - (ch == ')' || ch == ']') as i64;
        if ch == '+' && depth == 0 {
            if (index > 0 && text[index - 1] == '+') || text.get(index + 1) == Some(&'+') {
                return vec![text];
            }
            let mut out = terms(&text[..index]);
            out.extend(terms(&text[index + 1..]));
            return out;
        }
    }
    vec![text]
}

fn follows_operand(clean: &[char], at: usize, end: usize) -> bool {
    re(r"\s*(?:[\w*+/%&|^.<>=?-]|->)").match_at(&clean[at.min(end)..end], 0).is_some()
}

/// Whether the `(` at `at` opens a term of its own: after a cast, a `*` or a function's name it is their operand, and
/// what follows the parentheses is not added to the address.
fn stands_alone(clean: &[char], at: usize) -> bool {
    matches!(rstrip(&clean[..at]).last(), Some('(' | '=' | ',' | '['))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let Some(span0) = find(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&clean, 0).is_some() {
        return vec![];
    }
    let mut spans = vec![span0];
    let call = re(&format!(r"\b({IDENT})\s*\("));
    let mut calls: BTreeSet<Text> = call.find_all(&clean[span0.0..span0.1]).iter().map(|m| group(&clean[span0.0..span0.1], m, 1).to_vec()).collect();
    let mut macros: BTreeMap<Text, Text> = BTreeMap::new();
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})(?:\([^\n)]*\))?[ \t]+([^\n]+)"));
    for m in define.find_all(&clean) {
        let body = group(&clean, &m, 2);
        if !body.iter().any(|&c| c == '#' || c == '\\') {
            macros.insert(group(&clean, &m, 1).to_vec(), body.to_vec());
        }
    }
    let mut pending: Vec<Text> = calls.iter().cloned().collect();
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    while let Some(key) = pending.pop() {
        if !seen.insert(key.clone()) {
            continue;
        }
        if let Some(body) = macros.get(&key) {
            let nested: BTreeSet<Text> = call.find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
            calls.extend(nested.iter().cloned());
            pending.extend(nested);
        }
    }
    for helper in re(&format!(r"\binline\b[^;{{}}]*?\b({IDENT})\s*\([^;{{}}]*\)\s*{{")).find_all(&clean) {
        let n = group(&clean, &helper, 1).to_vec();
        if calls.contains(&n) {
            if let Some(owned) = find(source, &n) {
                spans.push(owned);
            }
        }
    }
    let mut result: Vec<Text> = vec![];
    let fam = |v: Vec<Text>| -> Vec<(Text, Text)> { v.into_iter().map(|t| (cs("address_association"), t)).collect() };
    let term = format!(r"(?:{IDENT}(?:\s*\*\s*{NUMBER})?|{NUMBER})");
    let pointer_re = re(&format!(r"\b(?:char|u8|s8|unsigned\s+char|signed\s+char)\s*\*\s*({IDENT})\b"));
    let grouped = re(&format!(r"\(\s*(?P<base>{IDENT})\s*\+\s*(?P<index>{IDENT}(?:\s*\*\s*{NUMBER})?)\s*\)\s*\+\s*(?P<n>{NUMBER})(?!\w)"));
    let flat = re(&format!(r"\(\s*(?P<base>{IDENT})\s*\+\s*(?P<n>{NUMBER})\s*\)\s*\+\s*(?P<index>{IDENT})(?!\w)"));
    for &(start, end) in &spans {
        let Some(open_rel) = clean[start..end.min(clean.len())].iter().position(|&c| c == '{') else { continue };
        let opening = start + open_rel;
        if clean[opening..end].contains(&'#') {
            continue;
        }
        let mut searched: Text = clean[start..opening].to_vec();
        searched.extend_from_slice(&clean[opening..end]);
        let pointers: BTreeSet<Text> = pointer_re.find_all(&searched).iter().map(|m| group(&searched, m, 1).to_vec()).collect();
        for base in &pointers {
            let b = st(base);
            let pattern = re(&format!(r"\b{b}\s*\+\s*(?:\(\s*)?(?P<a>{term})\s*\+\s*(?P<b>{term})(?:\s*\))?"));
            let (ga, gb) = (pattern.names["a"], pattern.names["b"]);
            for hit in finditer(&pattern, &clean, opening, end) {
                let a = strip(group(&clean, &hit, ga)).to_vec();
                let bb = strip(group(&clean, &hit, gb)).to_vec();
                let (hs, he) = span(&hit, 0);
                if follows_operand(&clean, he, end) {
                    continue;
                }
                let before = rstrip(&clean[..hs]);
                if !matches!(before.last(), Some('(') | Some('=') | Some(',') | Some('[')) {
                    continue;
                }
                let mut old: Text = source[hs..he].to_vec();
                if count(&old, '(') != count(&old, ')') {
                    old = rstrip(&old).to_vec();
                    while old.last() == Some(&')') && count(&old, ')') > count(&old, '(') {
                        old.pop();
                        old = rstrip(&old).to_vec();
                    }
                }
                let stop = hs + old.len();
                let (displacement, index) = if fullmatch(NUMBER, &a) {
                    (a.clone(), bb.clone())
                } else if fullmatch(NUMBER, &bb) {
                    (bb.clone(), a.clone())
                } else {
                    continue;
                };
                let (d, i) = (st(&displacement), st(&index));
                for expression in [format!("({b} + {d}) + ({i})"), format!("{b} + (({i}) + {d})")] {
                    let candidate = edit(source, &[(hs, stop, cs(&expression))]);
                    if candidate != source && !result.contains(&candidate) {
                        result.push(candidate);
                    }
                }
                if result.len() >= LIMIT {
                    return fam(result);
                }
            }
            let subscript = re(&format!(r"\b{b}\s*\[\s*(?P<index>{IDENT})\s*\+\s*(?P<n>{NUMBER})\s*\]"));
            let (gi, gn) = (subscript.names["index"], subscript.names["n"]);
            for hit in finditer(&subscript, &clean, opening, end) {
                let (hs, he) = span(&hit, 0);
                let text = format!("({b} + {})[{}]", st(group(&clean, &hit, gi)), st(group(&clean, &hit, gn)));
                result.push(edit(source, &[(hs, he, cs(&text))]));
            }
        }
        let (gb, gi, gn) = (grouped.names["base"], grouped.names["index"], grouped.names["n"]);
        for hit in finditer(&grouped, &clean, opening, end) {
            let (hs, he) = span(&hit, 0);
            if pointers.contains(group(&clean, &hit, gb)) && !follows_operand(&clean, he, end) {
                if !stands_alone(&clean, hs) {
                    continue;
                }
                let text = format!("({} + {}) + ({})", st(group(&clean, &hit, gb)), st(group(&clean, &hit, gn)), st(group(&clean, &hit, gi)));
                result.push(edit(source, &[(hs, he, cs(&text))]));
            }
        }
        for om in re(r"\(").find_all(&clean[opening..end]) {
            let begin = opening + om[0].unwrap();
            let stop = match close_paren(&clean, begin) {
                Some(s) if s != 0 && s - begin <= 250 => s,
                _ => continue,
            };
            let parts = terms(&clean[begin..stop]);
            let bases: Vec<&Text> = parts.iter().filter(|p| pointers.contains(*p)).collect();
            let numbers: Vec<&Text> = parts.iter().filter(|p| fullmatch(NUMBER, p)).collect();
            if parts.len() == 3 && bases.len() == 1 && numbers.len() == 1 {
                let index = parts.iter().find(|p| !bases.contains(p) && !numbers.contains(p)).unwrap();
                if fullmatch(&format!(r"{IDENT}(?:\s*\*\s*{NUMBER})?"), index) {
                    let text = format!("(({} + {}) + ({}))", st(bases[0]), st(numbers[0]), st(index));
                    result.push(edit(source, &[(begin, stop, cs(&text))]));
                }
            }
        }
        // a signed computed offset in a raw byte-pointer field load can use an owned inline helper
        let helper = "__repair_byte_address";
        let all_pointers: BTreeSet<Text> = re(&format!(r"\b(?:char|u8|s8)\s*\*\s*({IDENT})\b")).find_all(&clean).iter().map(|m| group(&clean, m, 1).to_vec()).collect();
        if !super::pattern_repairs::contains(&clean, helper) && (start, end) == span0 {
            for cast in re(r"\(\s*(?:u16|s16|u32|s32|short|int)\s*\*\s*\)\s*(?=\()").find_all(&clean[opening..end]) {
                let begin = opening + cast[1].unwrap();
                let stop = match close_paren(&clean, begin) {
                    Some(s) if s != 0 => s,
                    _ => continue,
                };
                let outer = terms(&clean[begin..stop]);
                if outer.len() != 2 || !fullmatch(NUMBER, &outer[1]) {
                    continue;
                }
                let mut left = unwrap(&outer[0]);
                if let Some(m) = re(r"\(\s*(?:char|u8|s8)\s*\*\s*\)\s*").match_at(&left, 0) {
                    left = left[m[1].unwrap()..].to_vec();
                }
                let inner = terms(&left);
                if inner.len() != 2 {
                    continue;
                }
                let Some(base) = inner.iter().find(|p| all_pointers.contains(*p)).cloned() else { continue };
                let offset = if inner[0] == base { &inner[1] } else { &inner[0] };
                if re(r"\(\s*(?:s32|int)\s*\)").search(offset, 0).is_none() || re(&format!(r"\+\+|--|=|\b{IDENT}\s*\(")).search(offset, 0).is_some() {
                    continue;
                }
                let prefix = format!("static inline char *{helper}(char *base, int offset) {{ return (base + {}) + offset; }}\n", st(&outer[1]));
                let mut text = cs(&prefix);
                text.extend(edit(source, &[(begin, stop, cs(&format!("{helper}({}, {})", st(&base), st(offset))))]));
                result.push(text);
                break;
            }
        }
        let (fb, fnn, fi) = (flat.names["base"], flat.names["n"], flat.names["index"]);
        for hit in finditer(&flat, &clean, opening, end) {
            let (hs, he) = span(&hit, 0);
            if pointers.contains(group(&clean, &hit, fb)) && !follows_operand(&clean, he, end) && stands_alone(&clean, hs)
                && re(r"\s*(?:\+\+|--|\[|->|\.)").match_at(&clean, he).is_none()
            {
                let text = format!("{} + ({} + {})", st(group(&clean, &hit, fb)), st(group(&clean, &hit, fi)), st(group(&clean, &hit, fnn)));
                result.push(edit(source, &[(hs, he, cs(&text))]));
            }
        }
    }
    let mut unique: Vec<Text> = vec![];
    for t in result {
        if !unique.contains(&t) {
            unique.push(t);
        }
    }
    unique.truncate(LIMIT);
    let _ = (escape, index_of);
    fam(unique)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "address_association_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "address_association_repairs.terms" => Some(list(&terms(&text(a[0])), |t| s(t))),
        _ => None,
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn a_term_outside_the_dereference_is_not_part_of_the_address() {
        let src = "void f(u8 *p, f32 t) {\n    *(f32 *)(p + 0x4FC) = *(f32 *)(p + 0x4FC) + t;\n}\n";
        for (_, t) in variants(&cs(src), &cs("f")) {
            let t: String = t.iter().collect();
            assert!(!t.contains("(t + 0x4FC)"), "{t}");
        }
    }
}
