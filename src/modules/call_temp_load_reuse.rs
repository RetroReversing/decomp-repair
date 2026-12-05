//! call_temp_load_reuse.py: a masked load staged through the call's result temp (`t = f(); ...; x = e & K;` -> `t = e; x = t & K;`).
use super::integer_repair_support::{address_taken, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "call_temp_load_reuse";
const LIMIT: usize = 12;
const WINDOW: usize = 12;
const WIDE: &str = r"(?:s32|u32|int|unsigned\s+int|unsigned|signed\s+int)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn rstrip_to(t: &[char], lo: usize, hi: usize) -> usize {
    (lo..hi).rev().find(|&i| t[i] == '\n').map_or(0, |p| p + 1)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let body = &clean[part.opening..part.end];
    let call_re = re(&format!(r"(?<![\w.>])(?P<t>{IDENT})\s*=\s*(?:\(\s*\w+\s*\)\s*)?{IDENT}\s*\([^;]*\)\s*;"));
    let masked_re = re(&format!(r"(?<![\w.>])(?P<x>{IDENT})\s*=\s*(?P<e>[^;=]+?)\s*&\s*(?P<k>0x[0-9A-Fa-f]+|[0-9]+)\s*;"));
    let mut out: Vec<(Text, Text)> = vec![];
    for call in finditer(&call_re, clean, part.opening, part.end) {
        let temp = group(clean, &call, 1);
        let t = esc(temp);
        if re_m(&format!(r"^\s*(?:register\s+)?{WIDE}\s+{t}\s*;")).search(body, 0).is_none() || address_taken(body, temp) {
            continue;
        }
        let after = call[1].unwrap();
        for (count, m) in finditer(&masked_re, clean, after, part.end).into_iter().enumerate() {
            let ms = m[0].unwrap();
            let gap = &clean[after..ms.max(after)];
            if count >= WINDOW || gap.contains(&'{') || gap.contains(&'}') {
                break;
            }
            let (x, e) = (group(clean, &m, 1), group(clean, &m, 2));
            let word_use = re(&format!(r"(?<![\w.>]){t}\b"));
            if x == temp
                || re(r"\w\s*\(").search(e, 0).is_some()
                || word_use.search(e, 0).is_some()
                || word_use.search(&clean[m[1].unwrap()..part.end], 0).is_some()
                || re_m(&format!(r"^\s*(?:register\s+)?[\w ]+\s+{}\s*;", esc(x))).search(body, 0).is_none()
            {
                continue;
            }
            let line = rstrip_to(clean, 0, ms);
            let indent: Text = source[line..].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
            let (es, ee) = span(&m, 2);
            let text = super::csource::strip(&source[es..ee]).to_vec();
            let mut new = temp.to_vec();
            new.extend(cs(" = "));
            new.extend_from_slice(&text);
            new.extend(cs(";\n"));
            new.extend_from_slice(&indent);
            new.extend_from_slice(x);
            new.extend(cs(" = "));
            new.extend_from_slice(temp);
            new.extend(cs(" & "));
            new.extend_from_slice(group(clean, &m, 3));
            new.extend(cs(";"));
            let mut child = source[..ms].to_vec();
            child.extend(new);
            child.extend_from_slice(&source[m[1].unwrap()..]);
            let entry = (cs(FAMILY), child);
            if entry.1 != source && !out.contains(&entry) {
                out.push(entry);
            }
            break;
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "call_temp_load_reuse.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
