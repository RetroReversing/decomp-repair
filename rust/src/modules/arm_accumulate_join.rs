//! arm_accumulate_join.py: `if (c) { a += e1; } else { a += e2; }` joined into one `a += value;` after the branch.
//! `variants` is complete for every argument the Python accepts.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::{cs, escape, rx};
use crate::pyre::IGNORECASE;
use std::collections::BTreeSet;

const FAMILY: &str = "arm_accumulate_join";
type Text = Vec<char>;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_declaration(body, local)`: `(type span, type)` relative to `body` of `T local;`.
fn declaration(body: &[char], local: &[char]) -> Option<((usize, usize), Text)> {
    let l: String = escape(local).iter().collect();
    let m = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<type>[A-Za-z_]\w*)[ \t]+{l}[ \t]*;")).search(body, 0)?;
    let t = (m[2 * 2].unwrap(), m[2 * 2 + 1].unwrap());
    Some((t, body[t.0..t.1].to_vec()))
}

/// `_reads_masked(body, local, ('mask',))`.
fn reads_masked(body: &[char], local: &[char]) -> bool {
    let l: String = escape(local).iter().collect();
    let use_rx = re(&format!(r"(?<![\w.>])({l})\b"));
    let update = re(r"\s*(?:\+=|-=|\+\+|--|=(?!=))");
    let semi = re(r"\s*;");
    let incr_before = re(r"(?:\+\+|--)\s*$");
    let masked = rx(&[&cs(r"\s*&\s*0xFF\b")], IGNORECASE);
    let word_before = re(r"\b[A-Za-z_]\w*\s+$");
    for hit in finditer(&use_rx, body, 0, body.len()) {
        let (s, e) = span(&hit, 0);
        let after = slice(body, e, e + 12);
        let before = slice(body, s.saturating_sub(40), s);
        if update.match_at(after, 0).is_some() || (semi.match_at(after, 0).is_some() && incr_before.search(before, 0).is_some()) {
            continue;
        }
        if masked.match_at(after, 0).is_some() {
            continue;
        }
        if word_before.search(before, 0).is_some() && semi.match_at(after, 0).is_some() {
            continue;
        }
        return false;
    }
    true
}

/// `_widths(text, opening, end, accumulator, index_names)`; `end` `None` is Python's `None` (to the end of the text).
fn widths(text: &[char], opening: usize, end: Option<usize>, accumulator: &[char], index_names: &[Text]) -> Option<Text> {
    let body = slice(text, opening, end.unwrap_or(text.len()));
    let (t, ty) = declaration(body, accumulator)?;
    if !["s32", "u32", "s16", "u16"].iter().any(|x| cs(x) == ty) || !reads_masked(body, accumulator) {
        return None;
    }
    let mut edits = vec![(opening + t.0, opening + t.1, cs("u8"))];
    for counter in index_names {
        if let Some((ct, cty)) = declaration(body, counter) {
            if cty == cs("u8") && counter != accumulator && reads_masked(body, counter) {
                edits.push((opening + ct.0, opening + ct.1, cs("s32")));
            }
        }
    }
    if edits.len() < 2 {
        return None;
    }
    edits.sort();
    let mut text = text.to_vec();
    for (a, b, new) in edits.into_iter().rev() {
        let mut out = slice(&text, 0, a).to_vec();
        out.extend(new);
        out.extend_from_slice(slice_from(&text, b));
        text = out;
    }
    Some(text)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = slice(&clean, sp.0, sp.1).iter().position(|&c| c == '{').map(|p| sp.0 + p);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let arms = re_m(
        r"^(?P<indent>[ \t]*)if \((?P<cond>[^{};]*)\)\s*\{\s*(?P<a>[A-Za-z_]\w*)\s*\+=\s*(?P<e1>[^;{}]+);\s*\}\s*else\s*\{\s*(?P<b>[A-Za-z_]\w*)\s*\+=\s*(?P<e2>[^;{}]+);\s*\}[ \t]*$",
    );
    let n = |k: &str| arms.names[k];
    let (g_indent, g_cond, g_a, g_e1, g_b, g_e2) = (n("indent"), n("cond"), n("a"), n("e1"), n("b"), n("e2"));
    let decl_line = re_m(r"^([ \t]+)[A-Za-z_][\w \t]*\*?[ \t]*\w+(?:\[[^]]*\])?;[ \t]*\n");
    let brace = re(r"[{}]");
    let mask_idx = rx(&[&cs(r"\b([A-Za-z_]\w*)\s*&\s*0xFF\b")], IGNORECASE);
    let mut result: Vec<(Text, Text)> = vec![];
    for hit in finditer(&arms, &clean, opening, end) {
        let accumulator = group(&clean, &hit, g_a).to_vec();
        let (cond, e1r, e2r) = (group(&clean, &hit, g_cond), group(&clean, &hit, g_e1), group(&clean, &hit, g_e2));
        let acc_s: String = escape(&accumulator).iter().collect();
        let mut joined = e1r.to_vec();
        joined.extend_from_slice(e2r);
        joined.extend_from_slice(cond);
        if group(&clean, &hit, g_b) != accumulator || re(&format!(r"\b{acc_s}\b")).search(&joined, 0).is_some() {
            continue;
        }
        if declaration(slice(&clean, opening, end), &accumulator).is_none() {
            continue;
        }
        let mut value = cs("value");
        loop {
            let v: String = value.iter().collect();
            if re(&format!(r"\b{v}\b")).search(&clean, 0).is_none() {
                break;
            }
            value = if v.starts_with("arm") { cs(&format!("_{v}")) } else { cs("arm_value") };
        }
        let indent = group(&clean, &hit, g_indent).to_vec();
        let mut inner = indent.clone();
        inner.extend(cs("    "));
        let e1 = strip(slice(source, span(&hit, g_e1).0, span(&hit, g_e1).1)).to_vec();
        let e2 = strip(slice(source, span(&hit, g_e2).0, span(&hit, g_e2).1)).to_vec();
        let cond_s = slice(source, span(&hit, g_cond).0, span(&hit, g_cond).1).to_vec();
        let mut block: Text = vec![];
        for part in [
            &indent[..], &cs("if (")[..], &cond_s, &cs(") {\n")[..], &inner, &value, &cs(" = ")[..], &e1, &cs(";\n")[..], &indent, &cs("} else {\n")[..],
            &inner, &value, &cs(" = ")[..], &e2, &cs(";\n")[..], &indent, &cs("}\n")[..], &indent, &accumulator, &cs(" += ")[..], &value, &cs(";")[..],
        ] {
            block.extend_from_slice(part);
        }
        let (h0, h1) = span(&hit, 0);
        let mut text = slice(source, 0, h0).to_vec();
        text.extend(block);
        text.extend_from_slice(slice_from(source, h1));
        let bt = blank(&text);
        let region = slice(&bt, opening + 1, h0);
        let decls = finditer(&decl_line, region, 0, region.len());
        let top: Vec<&Vec<Option<usize>>> = decls
            .iter()
            .filter(|d| brace.search(slice(&bt, opening + 1, opening + 1 + d[0].unwrap()), 0).is_none())
            .collect();
        let at = opening + 1 + top.last().map_or(1, |d| d[1].unwrap());
        let pad: Text = top.last().map_or(cs("    "), |d| group(region, d, 1).to_vec());
        let mut t2 = slice(&text, 0, at).to_vec();
        t2.extend(&pad);
        t2.extend(cs("s32 "));
        t2.extend(&value);
        t2.extend(cs(";\n"));
        t2.extend_from_slice(slice_from(&text, at));
        let text = t2;
        result.push((cs(FAMILY), text.clone()));
        let bt = blank(&text);
        let new_end = close(&bt, opening, '{', '}');
        let scan = slice(&bt, opening, new_end.unwrap_or(bt.len()));
        let mut indexes: BTreeSet<Text> = BTreeSet::new();
        for m in finditer(&mask_idx, scan, 0, scan.len()) {
            indexes.insert(group(scan, &m, 1).to_vec());
        }
        let idx: Vec<Text> = indexes.into_iter().collect();
        if let Some(widened) = widths(&text, opening, new_end, &accumulator, &idx) {
            let swap = re_m(&format!(r"^([ \t]*)(\w+) = 0;[ \t]*\n\1({acc_s}) = 0;"));
            let swapped = match swap.search(&widened, 0) {
                Some(m) => {
                    let (s0, s1) = span(&m, 0);
                    let mut o = slice(&widened, 0, s0).to_vec();
                    o.extend_from_slice(group(&widened, &m, 1));
                    o.extend_from_slice(group(&widened, &m, 3));
                    o.extend(cs(" = 0;\n"));
                    o.extend_from_slice(group(&widened, &m, 1));
                    o.extend_from_slice(group(&widened, &m, 2));
                    o.extend(cs(" = 0;"));
                    o.extend_from_slice(slice_from(&widened, s1));
                    o
                }
                None => widened.clone(),
            };
            if swapped != widened {
                result.push((cs(FAMILY), swapped));
            }
            result.push((cs(FAMILY), widened));
        }
        if result.len() >= 4 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_accumulate_join.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
