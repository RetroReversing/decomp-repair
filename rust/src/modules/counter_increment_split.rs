//! counter_increment_split.py: a counter advanced after the stores into its own array element: the sum taken before the last
//! store, written after it. Complete.
use super::counter_array_push::{fresh, indent_of, statement, type_of};
use super::csource::{rfind_char, strip, sub, sub_with};
use super::increment_old_value_copy::increment;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Seg = (usize, usize, char);
const FAMILY: &str = "counter_increment_split";
const EARLY: &str = "counter_increment_split_early";
const UNWRAPPED: &str = "counter_increment_split_unwrapped";
const WIDE: &str = r"(?:s32|u32|int|unsigned\s+int|unsigned|signed\s+int)";
const STORES: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

/// `_store(text)`: `(pointer, value)` of a store through one pointer name at literal offsets.
fn store(text: &[char]) -> Option<(Text, Text)> {
    let found = re(r"(?<![=!<>+\-*/%&|^])=(?!=)").search(text, 0)?;
    let (left, value) = (strip(slice(text, 0, found[0].unwrap())), strip(slice_from(text, found[1].unwrap())));
    if value.is_empty() {
        return None;
    }
    let field = re(&format!(r"M2C_FIELD\(\s*(?P<p>{IDENT})\s*,\s*[\w\s]+\*+\s*,\s*(?P<off>[^(),]*)\)"));
    let (pi, oi) = (field.names["p"], field.names["off"]);
    let simple = sub_with(&field, left, |t, m| {
        let mut out = slice(t, m[2 * pi].unwrap(), m[2 * pi + 1].unwrap()).to_vec();
        out.extend(cs(" + "));
        out.extend(slice(t, m[2 * oi].unwrap(), m[2 * oi + 1].unwrap()));
        out
    });
    let simple = sub(&re(&format!(r"\(\s*(?:const\s+)?(?:(?:unsigned|signed)\s+)?{IDENT}\s*\**\s*\)")), &simple, &[]);
    let simple = sub(&re(&format!(r"(?:->|\.)\s*{IDENT}")), &simple, &[]);
    let simple = sub(&re(r"\b(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*\b"), &simple, &cs("0"));
    let mut names: Vec<Text> = vec![];
    for m in re(IDENT).find_all(&simple) {
        let g = group(&simple, &m, 0).to_vec();
        if !names.contains(&g) {
            names.push(g);
        }
    }
    if names.len() != 1 || full(r"[\w\s*()+\-\[\]]*", &simple).is_none() || re(r"\[[^\]0]*\]").search(&simple, 0).is_some() {
        return None;
    }
    if full(NUMBER, value).is_none() && full(IDENT, value).is_none() {
        return None;
    }
    Some((names.pop().unwrap(), value.to_vec()))
}

/// `_bump(text, count)`: `(sign, constant)` of the counter's increment.
fn bump(text: &[char], count: &[char]) -> Option<(String, Text)> {
    let text = strip(text);
    let c = esc(count);
    if let Some(h) = full(&format!(r"{c}\s*([+-])=\s*({NUMBER})"), text) {
        return Some((st(group(text, &h, 1)), group(text, &h, 2).to_vec()));
    }
    if full(&format!(r"{c}\s*\+\+|\+\+\s*{c}"), text).is_some() {
        return Some(("+".into(), cs("1")));
    }
    let r = super::wave3_m_util::fullmatch(&[&cs(&format!(r"{c}\s*=\s*(.+)"))], crate::pyre::DOTALL, text)?;
    increment(group(text, &r, 1), count)
}

fn params_of(clean: &[char], part: &View, name: &[char]) -> Vec<(Text, bool)> {
    let head = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*{{", esc(name))).search(slice(clean, 0, part.opening + 1), 0);
    let mut params: Vec<(Text, bool)> = vec![];
    if let Some(h) = head {
        let list = group(clean, &h, 1).to_vec();
        for argument in list.split(|&c| c == ',') {
            if let Some(w) = re(&format!(r"({IDENT})\s*(?:\[[^\]]*\])?\s*$")).search(strip(argument), 0) {
                let key = group(strip(argument), &w, 1).to_vec();
                let star = argument.contains(&'*');
                match params.iter_mut().find(|(k, _)| *k == key) {
                    Some(p) => p.1 = star,
                    None => params.push((key, star)),
                }
            }
        }
    }
    params
}

fn whole_lines(clean: &[char], begin: usize, end: usize) -> Edit {
    let line = (rfind_char(clean, '\n', begin) + 1) as usize;
    let start = if strip(slice(clean, line, begin)).is_empty() { line } else { begin };
    let tail = re(r"[ \t]*\n").match_at(slice_from(clean, end), 0);
    let extra = match tail {
        Some(t) if start == line => t[1].unwrap(),
        _ => 0,
    };
    (start, end + extra, vec![])
}

fn unwrap(clean: &[char], segments: &[Seg], index: usize, closers: usize) -> Option<Vec<Edit>> {
    let closing = segments[index - 1 - closers];
    let shut = closing.1;
    let (mut depth, mut at) = (0i64, shut as isize);
    while at >= 0 {
        let c = clean[at as usize];
        depth += (c == '}') as i64 - (c == '{') as i64;
        if depth == 0 {
            break;
        }
        at -= 1;
    }
    if at <= 0 {
        return None;
    }
    let at = at as usize;
    let do_re = re(r"do\s*$");
    if clean[at] != '{' || re(r"(?<![\w.>])do\s*$").search(slice(clean, 0, at), 0).is_none() {
        return None;
    }
    let block = slice(clean, at, shut);
    if re(r"\b(?:break|continue|goto|switch|case|default|do|while|for)\b").search(block, 0).is_some()
        || re_m(&format!(r"^[ \t]*{IDENT}[ \t]*:(?!:)")).search(block, 0).is_some()
    {
        return None;
    }
    let opening = do_re.search(slice(clean, 0, at), 0)?[0].unwrap();
    let ends = segments[index - 1].1 + 1;
    Some(vec![whole_lines(clean, opening, at + 1), whole_lines(clean, shut, ends)])
}

#[allow(clippy::too_many_arguments)]
fn site(
    source: &[char],
    part: &View,
    segments: &[Seg],
    index: usize,
    count: &[char],
    step: &(String, Text),
    ctype: &[char],
    local: &[(Text, bool)],
    params: &[(Text, bool)],
) -> Vec<(String, Text)> {
    let clean = &part.clean;
    let (mut stores, mut closers, mut at): (Vec<(usize, Text, Text)>, usize, isize) = (vec![], 0, index as isize - 1);
    while at >= 0 {
        let (begin, stop, mark) = segments[at as usize];
        let text = strip(slice(clean, begin, stop));
        if mark == ';'
            && fullmatch(&[&cs(r"while\s*\(\s*0\s*\)")], 0, text).is_some()
            && stores.is_empty()
            && at >= 1
            && segments[at as usize - 1].2 == '}'
            && strip(slice(clean, segments[at as usize - 1].0, segments[at as usize - 1].1)).is_empty()
        {
            closers += 1;
            at -= 2;
            continue;
        }
        let found = if mark == ';' { store(text) } else { None };
        let Some((p, v)) = found else { break };
        stores.push((at as usize, p, v));
        at -= 1;
    }
    stores.reverse();
    if stores.is_empty() || stores.len() > STORES {
        return vec![];
    }
    let pointer = stores[0].1.clone();
    let get = |l: &[(Text, bool)], k: &Text| l.iter().find(|(n, _)| n == k).map(|x| x.1);
    if stores.iter().any(|s| s.1 != pointer) || !get(local, &pointer).unwrap_or(false) || pointer == count {
        return vec![];
    }
    for (_, _, value) in &stores {
        if value == count || *value == pointer || (full(IDENT, value).is_some() && get(params, value).is_none() && get(local, value).is_none()) {
            return vec![];
        }
    }
    let first = stores[0].0;
    let above = slice(clean, part.opening + 1, segments[first].0);
    let pr = format!(r"(?<![\w.>]){}\s*=(?!=)\s*([^;]*);", esc(&pointer));
    let assigned = re(&pr).find_all(above);
    let Some(last) = assigned.last() else { return vec![] };
    if re(&format!(r"(?<![\w.>]){}\b", esc(count))).search(group(above, last, 1), 0).is_none() {
        return vec![];
    }
    let region = slice(clean, segments[first].0, segments[index].1);
    if re_m(&format!(r"^[ \t]*(?!(?:case|default)\b){IDENT}[ \t]*:(?!:)")).search(region, 0).is_some() {
        return vec![];
    }
    let bump_text = slice(clean, segments[index].0, segments[index].1);
    let reads = re(&format!(r"(?<![\w.>]){}\b", esc(count)));
    if reads.find_all(region).len() != reads.find_all(bump_text).len() {
        return vec![];
    }
    let (sign, constant) = step;
    let name = fresh(source, "count_next");
    let lead = indent_of(clean, segments[stores[0].0].0);
    let ct = st(ctype);
    let declare: Edit = (part.opening + 1, part.opening + 1, cs(&format!("\n{lead}{ct} {name};")));
    let b = statement(clean, segments[index]);
    let close: Edit = (b.0, b.1, cs(&format!("{}{} = {name};\n", indent_of(clean, segments[index].0), st(count))));
    let mut out = vec![];
    let sum = |stored: usize| -> Edit {
        let w = statement(clean, segments[stored]).0;
        (w, w, cs(&format!("{}{name} = {} {sign} {};\n", indent_of(clean, segments[stored].0), st(count), st(constant))))
    };
    for (position, s) in stores.iter().enumerate() {
        let fam = if position == stores.len() - 1 { FAMILY } else { EARLY };
        out.push((fam.to_string(), edit(source, &[declare.clone(), sum(s.0), close.clone()])));
    }
    let unwrapped = if closers == 1 { unwrap(clean, segments, index, closers) } else { None };
    if let Some(spans) = unwrapped {
        let mut edits = vec![declare.clone(), sum(stores.last().unwrap().0), close.clone()];
        edits.extend(spans);
        out.push((UNWRAPPED.to_string(), edit(source, &edits)));
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|volatile)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let segments = crate::scan::segments(clean, part.opening as isize + 1, part.end as isize - 1).unwrap_or_default();
    let params = params_of(clean, &part, name);
    let local_re = re_m(&format!(
        r"^[ \t]*(?:(?:static|const|unsigned|signed)\s+)*(?:[su](?:8|16|32|64)|f(?:32|64)|int|char|short|float|double|void|{IDENT})\s*(?P<stars>\**)\s*(?P<name>{IDENT})\s*(?:=[^;]*)?;"
    ));
    let (si, ni) = (local_re.names["stars"], local_re.names["name"]);
    let mut local: Vec<(Text, bool)> = vec![];
    for hit in finditer(&local_re, clean, part.opening + 1, part.end) {
        let key = clean[hit[2 * ni].unwrap()..hit[2 * ni + 1].unwrap()].to_vec();
        let stars = hit[2 * si + 1].unwrap() > hit[2 * si].unwrap();
        match local.iter_mut().find(|(k, _)| *k == key) {
            Some(p) => p.1 = stars,
            None => local.push((key, stars)),
        }
    }
    let mut context = source.to_vec();
    context.push('\n');
    context.extend(header);
    let (mut out, mut seen): (Vec<(String, Text)>, BTreeSet<Text>) = (vec![], BTreeSet::new());
    for (index, &(begin, stop, mark)) in segments.iter().enumerate() {
        let text = strip(slice(clean, begin, stop));
        let found = if mark == ';' { re(&format!(r"(?:\+\+\s*)?({IDENT})")).match_at(text, 0) } else { None };
        let Some(found) = found else { continue };
        let count = group(text, &found, 1).to_vec();
        if local.iter().any(|(k, _)| *k == count) || params.iter().any(|(k, _)| *k == count) {
            continue;
        }
        let step = bump(text, &count);
        let (ctype, array) = type_of(&context, &count);
        let (Some(step), Some(ctype)) = (step, ctype) else { continue };
        if array || full(WIDE, &ctype).is_none() {
            continue;
        }
        for (family, child) in site(source, &part, &segments, index, &count, &step, &ctype, &local, &params) {
            if child != source && !seen.contains(&child) {
                seen.insert(child.clone());
                out.push((family, child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counter_increment_split.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
