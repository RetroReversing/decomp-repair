//! stored_return_value_repairs.py: a function m2c made `void` that returns the value it last stores to a global
//! (`return G;` after the store), or a counter's old value (`return LV--;`). `variants(source, name, asm)`.
use super::csource::{blank, find, splitlines, strip};
use super::pattern_repairs::{close, find_text, finditer, group, re, re_m, slice, slice_from, span};
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;

const FAMILY: &str = "stored_return_value";
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `' '.join(x.split())`.
fn squeeze(t: &[char]) -> Text {
    let mut out = vec![];
    for w in t.split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let head_re = rx(&[&cs(r"\s*(?:static\s+)?void\s+"), &escape(name), &cs(r"\s*\(")], 0);
    let Some(head) = head_re.match_at(slice_from(&clean, sp.0), 0) else { return vec![] };
    let head_end = head[1].unwrap();
    let head_text: Text = slice_from(&clean, sp.0)[..head_end].to_vec();
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let Some(opening) = opening else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if re(r"\breturn\b").search(slice(&clean, opening, end), 0).is_some() {
        return vec![];
    }
    let void_at = sp.0 + find_text(&head_text, &cs("void"), 0).unwrap();
    let retype = |text: Text, kind: &[char]| -> Text {
        let mut out = text[..void_at].to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(&text[void_at + 4..]);
        out
    };
    if let Some(old) = old_value(source, &clean, opening, end, asm, &retype) {
        return vec![old];
    }
    let body = slice(&clean, opening, end);
    let last_re = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<g>{IDENT})\s*=(?!=)[^;]*;[ \t]*\n\s*\}}\s*$"));
    let Some(last) = last_re.search(body, 0) else { return vec![] };
    let symbol = group(body, &last, 2).to_vec();
    let store_re = rx(&[&cs(r"\bs[wbh]\s+\$(\w+)\s*,\s*%lo\(\s*"), &escape(&symbol), &cs(r"\s*\)")], 0);
    let stores = finditer(&store_re, asm, 0, asm.len());
    let Some(final_store) = stores.last() else { return vec![] };
    if group(asm, final_store, 1) != cs("v0").as_slice()
        || re(r"\b\w+\s+\$v0\s*,").search(slice_from(asm, final_store[1].unwrap()), 0).is_some()
    {
        return vec![];
    }
    let declared = rx(&[&cs(r"(?m)^\s*extern\s+([\w ]+?)\s+"), &escape(&symbol), &cs(r"\s*;")], 0).search(&clean, 0);
    let kind: Text = match &declared {
        Some(d) => strip(group(&clean, d, 1)).to_vec(),
        None => cs("s32"),
    };
    let (ls, le) = span(&last, 0);
    let group0 = &body[ls..le];
    let at = opening + ls + find_text(group0, &cs(";"), 0).unwrap() + 1;
    let indent = group(body, &last, 1);
    let ins = join(&[&cs("\n"), indent, &cs("return "), &symbol, &cs(";")]);
    let text = join(&[&source[..at], &ins, &source[at..]]);
    vec![(FAMILY.to_string(), retype(text, &kind))]
}

/// `_old_value`: `LV = (T) (LV - 1);` last, where the target returns the value before the step: `return LV--;`.
fn old_value(
    source: &[char], clean: &[char], opening: usize, end: usize, asm: &[char], retype: &dyn Fn(Text, &[char]) -> Text,
) -> Option<(String, Text)> {
    let body = slice(clean, opening, end);
    let step_re = re_m(
        r"^(?P<indent>[ \t]*)(?P<lv>[^;=\n]+?)\s*=(?!=)\s*(?:\(\s*(?P<t>[\w ]+?)\s*\)\s*)?\(\s*(?P<again>[^;\n]+?)\s*(?P<op>[-+])\s*1\s*\)\s*;[ \t]*\n\s*\}\s*$",
    );
    let step = step_re.search(body, 0)?;
    if squeeze(group(body, &step, 2)) != squeeze(group(body, &step, 4)) {
        return None;
    }
    let mem = re(r"\b(?:s[wbh]|l[wbh]u?)\s");
    let st = re(r"\bs[wbh]\s");
    let store_re = re(r"\bs[wbh]\s+\$(\w+)\s*,\s*(\S+)");
    let lines: Vec<&[char]> = splitlines(asm).into_iter().filter(|l| mem.search(l, 0).is_some()).collect();
    let line = lines.iter().rev().find(|l| st.search(l, 0).is_some())?;
    let store = store_re.search(line, 0)?;
    if group(line, &store, 1) == cs("v0").as_slice() {
        return None;
    }
    let load_re = rx(&[&cs(r"\bl[wbh]u?\s+\$v0\s*,\s*"), &escape(group(line, &store, 2)), &cs(r"\s*$")], MULTILINE);
    let load = load_re.search(asm, 0)?;
    if re(r"\b\w+\s+\$v0\s*,").search(slice_from(asm, load[1].unwrap()), 0).is_some() {
        return None;
    }
    let kind: Text = match (step[6], step[7]) {
        (Some(a), Some(b)) => body[a..b].to_vec(),
        _ => cs("s32"),
    };
    let lv_span = span(&step, 2);
    let lv = strip(&source[opening + lv_span.0..opening + lv_span.1]).to_vec();
    let at = opening + lv_span.0;
    let from = opening + span(&step, 4).1;
    let stop = (from..source.len()).find(|&i| source[i] == ';')? + 1;
    let op = group(body, &step, 5)[0];
    let ins = join(&[&cs("return "), &lv, &[op, op], &cs(";")]);
    let text = join(&[&source[..at], &ins, &source[stop..]]);
    Some((FAMILY.to_string(), retype(text, strip(&kind))))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_return_value_repairs.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
