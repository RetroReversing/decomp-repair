//! constant_element_pointer.py: a call that reads several members of one constant-index record, given a pointer to
//! that record.
//!
//! `variants(source, name, header='')` mirrors the Python module over `&[char]` code-point slices. Returns `None`
//! (`"ni"`) when wire args are missing/`"none"` or when an index literal exceeds `u128::MAX`.
use super::c_scan::close;
use super::csource::{blank, find, find_char, rfind_char, sub_with};
use super::pattern_repairs::{contains, digit_value, finditer, re, re_m, slice, slice_from};
use super::wave10_p_util::{gn, gno, gspan};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
type Key = (Text, u128);
type Site = (usize, usize, Vec<(Key, Text)>);

const FAMILY: &str = "constant_element_pointer";
const LIMIT: usize = 6;
const KEYWORDS: &[&str] = &["if", "for", "while", "switch", "return", "sizeof"];
const NOT_A_TYPE: &[&str] = &["return", "else", "void", "goto", "case", "sizeof"];

fn call_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?<=[;{}])\s*(?P<callee>[A-Za-z_]\w*)\s*\("))
}

fn element_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(r"(?<![\w.>])(?P<array>[A-Za-z_]\w*)\s*\[\s*(?P<index>0[xX][0-9a-fA-F]+|[1-9]\d*)\s*\]\s*\.\s*")
    })
}

fn unsafe_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(r"\+\+|--|(?<![=!<>])=(?!=)|<<=|>>=|\b(?!sizeof\b)[A-Za-z_]\w*\s*\(|\)\s*\(")
    })
}

fn semi_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*;"))
}

fn ident_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"[A-Za-z_]\w*"))
}

fn indent_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"[ \t]*"))
}

fn guard_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^[ \t]*#|\b(?:asm|__asm__|volatile)\b"))
}

fn is_in_list(word: &[char], list: &[&str]) -> bool {
    let s: String = word.iter().collect();
    list.contains(&s.as_str())
}

fn parse_index(idx: &[char]) -> Option<u128> {
    if idx.len() >= 2 && idx[0] == '0' && (idx[1] == 'x' || idx[1] == 'X') {
        let mut val: u128 = 0;
        for &c in &idx[2..] {
            let d = c.to_digit(16)? as u128;
            val = val.checked_mul(16)?.checked_add(d)?;
        }
        Some(val)
    } else {
        let mut val: u128 = 0;
        for &c in idx {
            let d = digit_value(c)? as u128;
            val = val.checked_mul(10)?.checked_add(d)?;
        }
        Some(val)
    }
}

fn declared(text: &[char], array: &[char], before: &str, after: &str) -> Vec<(Text, usize)> {
    let esc_arr: String = escape(array).into_iter().collect();
    let pat = re(&format!(
        r"{before}\s*(?:(?:static|extern|const)\s+)*(?P<type>(?:struct\s+)?[A-Za-z_]\w*)(?:\s*(?P<star>\*)\s*|\s+){esc_arr}\b(?P<brackets>(?:\s*\[[^\][]*\])?)\s*{after}"
    ));
    let mut out = vec![];
    for hit in pat.find_all(text) {
        let has_star = gno(text, &hit, &pat, "star").is_some();
        let has_brackets = gno(text, &hit, &pat, "brackets").map_or(false, |b| !b.is_empty());
        let kind = gn(text, &hit, &pat, "type");
        if has_star != has_brackets && !is_in_list(&kind, NOT_A_TYPE) {
            out.push((kind, hit[0].unwrap()));
        }
    }
    out
}

fn file_scope(text: &[char]) -> Text {
    let mut out = vec![];
    let mut at = 0usize;
    loop {
        let opening = find_char(text, '{', at);
        let closing = if opening >= 0 {
            close(text, opening, &['{'], &['}']).unwrap_or(-1)
        } else {
            -1
        };
        if closing < 0 {
            out.extend_from_slice(&text[at..]);
            return out;
        }
        out.extend_from_slice(&text[at..opening as usize]);
        out.push(';');
        at = closing as usize + 1;
    }
}

fn record_type(clean: &[char], header: &[char], span: (usize, usize), array: &[char]) -> Option<Text> {
    let function = slice(clean, span.0, span.1);
    let opening = find_char(function, '(', 0);
    let closing = close(function, opening, &['('], &[')']).unwrap_or(-1);
    let (param_end, after_close) = if opening >= 0 && closing >= 0 {
        (closing as usize, closing as usize + 1)
    } else {
        (function.len().saturating_sub(1), 0)
    };
    let param_start = if opening >= 0 { opening as usize + 1 } else { 0 };
    let mut parameters = vec![','];
    parameters.extend_from_slice(slice(function, param_start, param_end));
    parameters.push(',');

    let mut found = declared(&parameters, array, ",", "(?=,)");
    found.extend(declared(
        slice_from(function, after_close),
        array,
        "(?<=[;{}])",
        "(?=[;=,])",
    ));
    if found.is_empty() {
        let esc_arr: String = escape(array).into_iter().collect();
        let local_re = re(&format!(
            r"(?<=[;{{}}])\s*(?!return\b)[A-Za-z_]\w*[\s*]+(?:[^;{{}}()=]*[,*\s])?{esc_arr}\b\s*[,;=\[]"
        ));
        let word_re = re(&format!(r"\b{esc_arr}\b"));
        if word_re.search(&parameters, 0).is_some()
            || local_re.search(slice_from(function, after_close), 0).is_some()
        {
            return None;
        }
        let mut outside_in = vec![';'];
        outside_in.extend(blank(header));
        outside_in.extend(cs("\n;"));
        outside_in.extend_from_slice(slice(clean, 0, span.0));
        let outside = file_scope(&outside_in);
        found = declared(&outside, array, "(?<=;)", "(?=[;=])");
    }
    let mut kinds: BTreeSet<Text> = BTreeSet::new();
    for (k, _) in found {
        kinds.insert(k);
    }
    if kinds.len() == 1 {
        kinds.into_iter().next()
    } else {
        None
    }
}

fn sites(clean: &[char], header: &[char], span: (usize, usize), context: &[char]) -> Option<Vec<Site>> {
    let c_re = call_rx();
    let e_re = element_rx();
    let u_re = unsafe_rx();
    let s_re = semi_rx();
    let mut out = vec![];
    for call in finditer(c_re, clean, span.0, span.1) {
        let callee = gn(clean, &call, c_re, "callee");
        if is_in_list(&callee, KEYWORDS) {
            continue;
        }
        let esc_callee: String = escape(&callee).into_iter().collect();
        if re(&format!(r"#[ \t]*define[ \t]+{esc_callee}\("))
            .search(context, 0)
            .is_some()
        {
            continue;
        }
        let opening = call[1].unwrap() - 1;
        let closing = close(clean, opening as isize, &['('], &[')']).unwrap_or(-1);
        if closing < 0 {
            continue;
        }
        let closing = closing as usize;
        let Some(end) = s_re.match_at(slice_from(clean, closing + 1), 0) else {
            continue;
        };
        let end_pos = closing + 1 + end[1].unwrap();
        let arguments = slice(clean, opening + 1, closing);
        if u_re.search(arguments, 0).is_some() {
            continue;
        }
        let mut counts: Vec<(Key, usize)> = vec![];
        for hit in e_re.find_all(arguments) {
            let array = gn(arguments, &hit, e_re, "array");
            let idx = parse_index(&gn(arguments, &hit, e_re, "index"))?;
            let key = (array, idx);
            match counts.iter_mut().find(|(k, _)| *k == key) {
                Some((_, c)) => *c += 1,
                None => counts.push((key, 1)),
            }
        }
        let mut found: Vec<(Key, Text)> = vec![];
        for (key, count) in counts {
            if count > 1 && key.1 != 0 {
                if let Some(kind) = record_type(clean, header, span, &key.0) {
                    found.push((key, kind));
                }
            }
        }
        if !found.is_empty() {
            let callee_start = gspan(&call, c_re, "callee").unwrap().0;
            out.push((callee_start, end_pos, found));
        }
    }
    Some(out)
}

fn rewrite(source: &[char], context: &[char], sites: &[Site], wanted: &[Key]) -> Option<Text> {
    let taken: BTreeSet<Text> = ident_rx()
        .find_all(context)
        .into_iter()
        .map(|m| context[m[0].unwrap()..m[1].unwrap()].to_vec())
        .collect();
    let e_re = element_rx();
    let ind_re = indent_rx();
    let mut out = source.to_vec();
    for (start, end, found) in sites.iter().rev() {
        let keys: Vec<&(Key, Text)> = found.iter().filter(|(k, _)| wanted.contains(k)).collect();
        if keys.is_empty() {
            continue;
        }
        let line_start = (rfind_char(source, '\n', *start) + 1) as usize;
        let line_slice = slice(source, line_start, *start);
        let indent_end = ind_re.match_at(line_slice, 0).unwrap()[1].unwrap();
        let indent = &line_slice[..indent_end];

        let mut statement = slice(source, *start, *end).to_vec();
        let mut declarations: Vec<Text> = vec![];
        let mut number = 1usize;
        for ((array, index), kind) in keys {
            let mut pointer = cs("element");
            loop {
                let ptr_str: String = pointer.iter().collect();
                let needle = format!(" *{ptr_str} =");
                if !taken.contains(&pointer) && !declarations.iter().any(|l| contains(l, &needle)) {
                    break;
                }
                number += 1;
                pointer = cs(&format!("element{number}"));
            }
            let mut overflow = false;
            statement = sub_with(e_re, &statement, |t, m| {
                let hit_arr = gn(t, m, e_re, "array");
                let hit_idx = match parse_index(&gn(t, m, e_re, "index")) {
                    Some(v) => v,
                    None => {
                        overflow = true;
                        return t[m[0].unwrap()..m[1].unwrap()].to_vec();
                    }
                };
                if hit_arr == *array && hit_idx == *index {
                    let mut r = pointer.clone();
                    r.extend(cs("->"));
                    r
                } else {
                    t[m[0].unwrap()..m[1].unwrap()].to_vec()
                }
            });
            if overflow {
                return None;
            }
            let mut decl = kind.clone();
            decl.extend(cs(" *"));
            decl.extend_from_slice(&pointer);
            decl.extend(cs(" = &"));
            decl.extend_from_slice(array);
            decl.push('[');
            decl.extend(cs(&index.to_string()));
            decl.extend(cs("];"));
            declarations.push(decl);
        }
        let mut block = cs("{\n");
        for decl in declarations {
            block.extend_from_slice(indent);
            block.extend(cs("    "));
            block.extend(decl);
            block.push('\n');
        }
        block.extend_from_slice(indent);
        block.extend(cs("    "));
        block.extend(statement);
        block.push('\n');
        block.extend_from_slice(indent);
        block.push('}');

        let mut next = out[..*start].to_vec();
        next.extend(block);
        next.extend_from_slice(&out[*end..]);
        out = next;
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    if guard_rx().search(slice(&clean, span.0, span.1), 0).is_some() {
        return Some(vec![]);
    }
    let mut context = Vec::with_capacity(header.len() + 1 + source.len());
    context.extend_from_slice(header);
    context.push('\n');
    context.extend_from_slice(source);

    let site_list = sites(&clean, header, span, &context)?;
    let mut keys: Vec<Key> = vec![];
    for (_, _, found) in &site_list {
        for (key, _) in found {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
    }
    if keys.is_empty() {
        return Some(vec![]);
    }
    let mut wanted_sets: Vec<Vec<Key>> = vec![keys.clone()];
    if keys.len() > 1 {
        for key in &keys {
            wanted_sets.push(vec![key.clone()]);
        }
    }

    let mut out: Vec<(String, Text)> = vec![];
    for each in wanted_sets {
        let text = rewrite(source, &context, &site_list, &each)?;
        if text != source && !out.iter().any(|(_, existing)| existing == &text) {
            out.push((FAMILY.to_string(), text));
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_element_pointer.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (a.len() > 2 && a[2] == "none") {
                return Some("ni".to_string());
            }
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
