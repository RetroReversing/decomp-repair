//! load_store_order_repairs.py: a load through a pointer written before the global store m2c put ahead of it
//! (`variants(source, name)`), and `component_before_resets(source, name, asm, header='')`.
use super::csource::{blank, find, splitlines, sub};
use super::integer_repair_support::view;
use super::pattern_repairs::{close, contains, finditer, group, lstrip, re, re_m, rstrip, slice, span};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "load_before_store";
const COMPONENT_BEFORE_RESETS: &str = "component_before_global_resets";
const IDENT: &str = r"[A-Za-z_]\w*";
const REG: &str = r"\$\w+";
const NUMBER: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body = slice(&clean, opening, end);
    let local_re = re_m(&format!(r"^[ \t]*(?:[\w ]+?)[\s*]+({IDENT})\s*(?:\[[^]]*\])?\s*;"));
    let locals: BTreeSet<Text> = finditer(&local_re, body, 0, body.len()).iter().map(|m| group(body, m, 1).to_vec()).collect();
    let statement = re_m(&format!(r"^([ \t]*)({IDENT})\s*=(?!=)\s*([^;{{}}]*);[ \t]*\n"));
    let load = re(r"\bM2C_FIELD\s*\(|->|\*\s*\(|\[");
    let call = re(&format!(r"{IDENT}\s*\("));
    let mut result = vec![];
    for first in finditer(&statement, &clean, opening + 1, end) {
        let Some(second) = statement.match_at(&clean, first[1].unwrap()) else { continue };
        if group(&clean, &second, 1) != group(&clean, &first, 1) {
            continue;
        }
        let (stored, value) = (group(&clean, &first, 2), group(&clean, &first, 3));
        if locals.contains(stored) || load.search(value, 0).is_some() || call.search(value, 0).is_some() {
            continue;
        }
        let srhs = group(&clean, &second, 3);
        let mut stripped = vec![];
        let needle = cs("M2C_FIELD(");
        let mut i = 0;
        while i < srhs.len() {
            if srhs[i..].starts_with(&needle) {
                i += needle.len();
            } else {
                stripped.push(srhs[i]);
                i += 1;
            }
        }
        if load.search(srhs, 0).is_none() || call.search(&stripped, 0).is_some() {
            continue;
        }
        let (fs, fe) = span(&first, 0);
        let (ss, se) = span(&second, 0);
        let word = |w: &[char]| re(&format!(r"\b{}\b", st(&escape(w))));
        if word(stored).search(&clean[ss..se], 0).is_some() || word(group(&clean, &second, 2)).search(&clean[fs..fe], 0).is_some() {
            continue;
        }
        let mut text = source[..fs].to_vec();
        text.extend_from_slice(&source[ss..se]);
        text.extend_from_slice(&source[fs..fe]);
        text.extend_from_slice(&source[se..]);
        result.push((cs(FAMILY), text));
        if result.len() >= 4 {
            break;
        }
    }
    result
}

fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    super::rx(&[&cs(&format!("(?:{p})\\Z"))], 0).match_at(t, 0)
}

/// `component_before_resets(source, name, asm, header='')`: schedule the third input component before two
/// independent pointer resets.
pub fn component_before_resets(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(asm, "swc1") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let assembly = sub(&re(r"/\*[^\n]*?\*/"), asm, &[]);
    let rows: Vec<Text> = splitlines(&assembly)
        .iter()
        .map(|line| {
            let mut out: Text = vec![];
            for w in line.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.extend_from_slice(w);
            }
            out
        })
        .collect();
    let lines: Text = rows.join(&'\n');
    let mut declarations = blank(header);
    declarations.push('\n');
    declarations.extend_from_slice(slice(&part.clean, 0, part.opening));
    let target = re_m(&format!(
        r"^lwc1 ({REG}), (?:0x)?8\({REG}\)\nlui ({REG}), %hi\(({IDENT})\)\nsw \$zero, %lo\(\3\)\(\2\)\nlui ({REG}), %hi\(({IDENT})\)\nsw \$zero, %lo\(\5\)\(\4\)\nbeqz {REG}, \.L\w+\nswc1 \1, {NUMBER}\(\$sp\)$"
    ));
    for t in finditer(&target, &lines, 0, lines.len()) {
        let (first, second) = (group(&lines, &t, 3).to_vec(), group(&lines, &t, 5).to_vec());
        let declared = |n: &[char]| re(&format!(r"\bextern\s+void\s*\*+\s*{}\s*;", st(n))).search(&declarations, 0).is_some();
        if first == second || !declared(&first) || !declared(&second) {
            continue;
        }
        let (f, s) = (st(&first), st(&second));
        let sequence = re_m(&format!(
            r"^([ \t]*{f}\s*=\s*(?:NULL|0)\s*;[ \t]*\n[ \t]*{s}\s*=\s*(?:NULL|0)\s*;[ \t]*\n)([ \t]*({IDENT})\.({IDENT})\[2\]\s*=\s*M2C_FIELD\(\s*({IDENT})\s*,\s*f32\s*\*\s*,\s*(?:8|0x8)\s*\)\s*;[ \t]*\n)"
        ));
        for hit in finditer(&sequence, &part.clean, part.opening + 1, part.end) {
            let (vector, field, origin) = (group(&part.clean, &hit, 3), group(&part.clean, &hit, 4), group(&part.clean, &hit, 5));
            let prefix = slice(&part.clean, part.opening + 1, hit[0].unwrap());
            let storage = re_m(&format!(r"^\s*({IDENT})\s+{}\s*;", st(vector))).search(prefix, 0);
            let Some(storage) = storage else { continue };
            let ty = group(prefix, &storage, 1);
            let td = format!(r"typedef\s+struct\s*{{\s*f32\s+{}\s*\[\s*3\s*\]\s*;\s*}}\s*{}\s*;", st(field), st(ty));
            if re(&td).search(&declarations, 0).is_none() {
                continue;
            }
            let sym_decl = |sy: &[char]| re(&format!(r"\b(?:void|s32|u32|int)\s*\*+\s*{}\b", st(sy))).search(prefix, 0).is_some();
            if origin == first.as_slice() || origin == second.as_slice() || origin == vector || sym_decl(&first) || sym_decl(&second) {
                continue;
            }
            let trimmed = rstrip(prefix);
            if !matches!(trimmed.last(), Some(';' | '{' | '}')) {
                continue;
            }
            let (rs, re_) = span(&hit, 2);
            let (gs, ge) = span(&hit, 1);
            let mut text = source[..hit[0].unwrap()].to_vec();
            text.extend_from_slice(&source[rs..re_]);
            text.extend_from_slice(&source[gs..ge]);
            text.extend_from_slice(&source[hit[1].unwrap()..]);
            return vec![(cs(COMPONENT_BEFORE_RESETS), text)];
        }
    }
    let _ = (lstrip, fullmatch);
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let enc = |v: Vec<(Text, Text)>| list(&v, |(f, t)| tuple(&[s(f), s(t)]));
    match name {
        "load_store_order_repairs.variants" => Some(enc(variants(&text(a[0]), &text(a[1])))),
        "load_store_order_repairs.component_before_resets" => {
            let header = a.get(3).map(|h| text(h)).unwrap_or_default();
            Some(enc(component_before_resets(&text(a[0]), &text(a[1]), &text(a[2]), &header)))
        }
        _ => None,
    }
}
