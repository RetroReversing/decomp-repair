//! slot_helper_repairs.py: a table slot address written through an inline helper that takes the table as a parameter.
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, re, re_m, slice, span};
use super::wave5_l_util::*;
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "slot_helper";

fn collapse_space(t: &[char]) -> Text {
    let mut out = vec![];
    let mut prev = false;
    for &c in t {
        let sp = crate::scan::py_isspace(c);
        if sp {
            if !prev {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
        prev = sp;
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let region = slice(&clean, sp.0, sp.1);
    let Some(rel) = region.iter().position(|c| *c == '{') else { return vec![] };
    let opening = sp.0 + rel;
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    if re(r"__repair_slot").search(source, 0).is_some() {
        return vec![];
    }
    let scope = &clean[opening..end];
    let mut kinds: BTreeMap<Text, Text> = BTreeMap::new();
    for m in re_m(r"^[ \t]*([A-Za-z_]\w*(?:\s*\*)+)\s*(\w+);").find_all(scope) {
        let raw = group(scope, &m, 1);
        let stripped = super::pattern_repairs::rstrip(super::pattern_repairs::lstrip(raw));
        let mut norm = collapse_space(stripped);
        if let Some(t) = re(r"\s*(\*+)$").search(&norm, 0) {
            let stars = group(&norm, &t, 1).to_vec();
            norm.truncate(t[0].unwrap());
            norm.push(' ');
            norm.extend(stars);
        }
        kinds.insert(group(scope, &m, 2).to_vec(), norm);
    }
    let locals: BTreeSet<Text> = re_m(r"^[ \t]*[A-Za-z_][\w \t\*]*?\b(\w+)\s*(?:\[[^\]]*\])?\s*;")
        .find_all(scope).iter().map(|m| group(scope, m, 1).to_vec()).collect();
    let form0 = re(r"\(\s*(\w+)\s*\*\s*(\d+)\s*\)\s*\+\s*(\w+)\Z");
    let form1 = re(r"(\w+)\s*\+\s*\(?\s*(\w+)\s*\*\s*(\d+)\s*\)?\Z");
    let simple = re(r"[A-Za-z_]\w*\Z");
    let call_re = re_m(r"^[ \t]*\w+\([^;\n]*;");
    let lit_re = re(r"(?<![\w.])\d+\.\d*f\b");
    let mut results = vec![];
    for assign in re_m(r"^([ \t]*)(\w+) = ([^;\n]+);").find_all(scope) {
        let target = group(scope, &assign, 2);
        let Some(kind) = kinds.get(target) else { continue };
        if kind.iter().filter(|c| **c == '*').count() < 2 {
            continue;
        }
        let expr = super::pattern_repairs::rstrip(super::pattern_repairs::lstrip(group(scope, &assign, 3)));
        let (index, factor, table): (Text, Text, Text);
        if let Some(m) = form0.match_at(expr, 0) {
            (index, factor, table) = (group(expr, &m, 1).to_vec(), group(expr, &m, 2).to_vec(), group(expr, &m, 3).to_vec());
        } else if let Some(m) = form1.match_at(expr, 0) {
            (table, index, factor) = (group(expr, &m, 1).to_vec(), group(expr, &m, 2).to_vec(), group(expr, &m, 3).to_vec());
        } else {
            continue;
        }
        if locals.contains(&table) || index == table || simple.match_at(&table, 0).is_none() {
            continue;
        }
        let (lo, hi) = (opening + assign[0].unwrap(), opening + assign[1].unwrap());
        let indent = group(scope, &assign, 1);
        let helper = cs(&format!(
            "inline static {}__repair_slot(char *b, s32 i) {{ return ({}) (b + i * {}); }}\n",
            kind.iter().collect::<String>(), kind.iter().collect::<String>(), factor.iter().collect::<String>()));
        let mut line: Text = indent.to_vec();
        line.extend_from_slice(target);
        line.extend(cs(" = __repair_slot("));
        line.extend_from_slice(&table);
        line.extend(cs(", "));
        line.extend_from_slice(&index);
        line.extend(cs(");"));
        let mut base: Text = source[..lo].to_vec();
        base.extend_from_slice(&line);
        base.extend_from_slice(&source[hi..]);
        let head = sp.0;
        let mut with_helper: Text = base[..head].to_vec();
        with_helper.extend_from_slice(&helper);
        with_helper.extend_from_slice(&base[head..]);
        results.push((FAMILY.to_string(), with_helper));
        let after = &clean[hi..end];
        if let Some(call) = call_re.search(after, 0) {
            let (cs0, ce0) = (call[0].unwrap(), call[1].unwrap());
            let at = hi + cs0;
            let call_text = &after[cs0..ce0];
            let mut lits: Vec<Text> = vec![];
            for l in lit_re.find_all(call_text) {
                let t = group(call_text, &l, 0).to_vec();
                if !lits.contains(&t) {
                    lits.push(t);
                }
            }
            lits.truncate(2);
            for lit in lits {
                let local = cs("__repair_lit");
                let mut text: Text = source[..lo].to_vec();
                text.extend_from_slice(indent);
                text.extend_from_slice(&local);
                text.extend(cs(" = "));
                text.extend_from_slice(&lit);
                text.extend(cs(";\n"));
                text.extend_from_slice(&line);
                text.extend_from_slice(&source[hi..at]);
                let piece = &source[at..(at + ce0 - cs0).min(source.len())];
                match piece.windows(lit.len()).position(|w| w == lit.as_slice()) {
                    Some(p) => {
                        text.extend_from_slice(&piece[..p]);
                        text.extend_from_slice(&local);
                        text.extend_from_slice(&piece[p + lit.len()..]);
                    }
                    None => text.extend_from_slice(piece),
                }
                text.extend_from_slice(&source[(hi + ce0).min(source.len())..]);
                let mut t2: Text = text[..head].to_vec();
                t2.extend_from_slice(&helper);
                t2.extend_from_slice(&text[head..]);
                let from = head + helper.len();
                let body = t2.iter().skip(from).position(|c| *c == '{').map_or(0, |p| from + p + 1);
                let mut r: Text = t2[..body].to_vec();
                r.extend(cs("\n  f32 "));
                r.extend_from_slice(&local);
                r.push(';');
                r.extend_from_slice(&t2[body..]);
                results.push((FAMILY.to_string(), r));
            }
        }
    }
    let _ = span;
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "slot_helper_repairs.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
