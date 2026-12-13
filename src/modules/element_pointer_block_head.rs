//! element_pointer_block_head.py: take an element pointer at the head of a block for repeated member stores.
//! Texts are `&[char]` (Python code points), every index a code-point offset.
//! Returns `None` (`"ni"`) when wire args are missing/null (`source` or `name` is `None`), or on defensive slice/index errors.
use super::c_scan::normal;
use super::csource::{blank, find, find_char};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, slice_from};
use super::wave10_p_util::gn;
use super::{cs, escape};
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "element_pointer_block_head";
const LIMIT: usize = 4;
const STORES: usize = 3;
const IDENT: &str = r"[A-Za-z_]\w*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn store_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"(?<![\w.>])(?P<base>{IDENT})\s*\[\s*(?P<index>{IDENT})\s*\](?=\s*\.\s*{IDENT}\s*=(?!=))"
        ))
    })
}

fn decl_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\s*(?!(?:return|goto|else|case)\b)(?:(?:const|struct|union|unsigned|signed|register)\s+)*{IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*(?:\[[^\]]*\]\s*)?(?:=[^;{{}}]*)?(?:,[^;{{}}]*)?;"
        ))
    })
}

fn lstrip_st(t: &[char]) -> &[char] {
    let mut a = 0;
    while a < t.len() && (t[a] == ' ' || t[a] == '\t') {
        a += 1;
    }
    &t[a..]
}

fn blocks(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for at in opening..end {
        if clean[at] == '{' {
            if let Some(stop) = close(clean, at, '{', '}') {
                out.push((at, stop - 1));
            }
        }
    }
    out
}

fn direct(clean: &[char], low: usize, at: usize) -> bool {
    let mut depth: isize = 0;
    for &ch in &clean[low + 1..at] {
        depth += (ch == '{') as isize;
        depth -= (ch == '}') as isize;
    }
    let before = rstrip(&clean[low + 1..at]);
    depth == 0
        && before
            .last()
            .map_or(true, |&c| matches!(c, ';' | '{' | '}'))
}

fn changed(text: &[char], name: &[char]) -> bool {
    let esc = st(&escape(name));
    re(&format!(
        r"(?<![\w.>]){esc}\s*(?:\+\+|--|(?:[-+*/%|&^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{esc}\b"
    ))
    .search(text, 0)
    .is_some()
}

fn exit_test(clean: &[char], at: usize, high: usize) -> Option<usize> {
    if at > high {
        return None;
    }
    let region = &clean[..high];
    let head = re(r"\s*if\s*\(").match_at(region, at)?;
    let test = close(clean, head[1].unwrap() - 1, '(', ')')?;
    if test > high {
        return None;
    }
    let leave = re(r"\s*(\{)?\s*(?:break|continue|return\b[^;{}]*|goto\s+\w+)\s*;(?(1)\s*\})")
        .match_at(region, test)?;
    let leave_end = leave[1].unwrap();
    if leave_end <= high && re(r"\s*else\b").match_at(region, leave_end).is_some() {
        return None;
    }
    Some(leave_end)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else {
        return Some(vec![]);
    };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else {
        return Some(vec![]);
    };
    let Some(end) = close(&clean, opening, '{', '}') else {
        return Some(vec![]);
    };
    if clean[opening..end].contains(&'#')
        || re(r"\b(?:asm|__asm__|volatile)\b")
            .search(&clean[opening..end], 0)
            .is_some()
    {
        return Some(vec![]);
    }
    let function = &clean[span.0..end];
    let taken = re(r"\belement\w*\b").search(function, 0).is_some();
    let mut pointer = "element".to_string();
    let mut number = 1usize;
    while taken && re(&format!(r"\b{pointer}\b")).search(function, 0).is_some() {
        number += 1;
        pointer = format!("element{number}");
    }
    let label_re = re_m(&format!(r"^\s*(?!default\b){IDENT}\s*:(?!:)"));
    let case_re = re(r"\bcase\b|\bdefault\s*:");
    let mut out: Vec<(Text, Text)> = vec![];
    for (low, high) in blocks(&clean, opening, end) {
        let mut groups: Vec<((Text, Text), Vec<Vec<Option<usize>>>)> = vec![];
        for hit in finditer(store_rx(), &clean, low + 1, high) {
            if direct(&clean, low, hit[0].unwrap()) {
                let key = (
                    gn(&clean, &hit, store_rx(), "base"),
                    gn(&clean, &hit, store_rx(), "index"),
                );
                if let Some((_, hits)) = groups.iter_mut().find(|(k, _)| *k == key) {
                    hits.push(hit);
                } else {
                    groups.push((key, vec![hit]));
                }
            }
        }
        for ((base, index), hits) in groups {
            if hits.len() < STORES || base == index {
                continue;
            }
            let esc_base = st(&escape(&base));
            let esc_idx = st(&escape(&index));
            let kind_re = re(&format!(
                r"\b((?:(?:const|struct|union|unsigned|signed)\s+)*{IDENT})\s*\*\s*{esc_base}\s*(?=[,;)=])"
            ));
            let Some(kind) = kind_re.search(function, 0) else {
                continue;
            };
            if changed(&clean[opening..end], &base)
                || re(&format!(
                    r"(?&)\s*(?:{esc_base}|{esc_idx})\b(?!\s*(?:\[|->|\.))",
                ))
                .search(function, 0)
                .is_some()
            {
                continue;
            }
            if re(&format!(
                r"\b{IDENT}[ \t*]+{esc_idx}\s*(?=[;,)=\[])|,\s*{esc_idx}\s*(?=[,;])"
            ))
            .search(function, 0)
            .is_none()
            {
                continue;
            }
            let mut start = low + 1;
            while start <= high {
                if let Some(declared) = decl_rx().match_at(&clean[..high], start) {
                    start = declared[1].unwrap();
                } else {
                    break;
                }
            }
            while let Some(left) = exit_test(&clean, start, high) {
                start = left;
            }
            let last = hits.last().unwrap()[0].unwrap();
            let mid = slice(&clean, start, last);
            if changed(mid, &index)
                || label_re.search(mid, 0).is_some()
                || case_re.search(mid, 0).is_some()
            {
                continue;
            }
            let mut text = source.to_vec();
            for hit in hits.iter().rev() {
                let member = find_char(&clean, '.', hit[1].unwrap());
                if member < 0 {
                    return None;
                }
                let member = member as usize;
                let mut next = text[..hit[0].unwrap()].to_vec();
                next.extend_from_slice(&cs(&format!("{pointer}->")));
                next.extend_from_slice(lstrip_st(&text[member + 1..]));
                text = next;
            }
            let following = slice(source, start, high);
            let line: Text = following
                .iter()
                .skip_while(|&&c| c == '\n')
                .copied()
                .take_while(|&c| c != '\n')
                .collect();
            let indent_vec: Text = line
                .iter()
                .take_while(|&&c| c == ' ' || c == '\t')
                .copied()
                .collect();
            let indent = if indent_vec.is_empty() {
                "    ".to_string()
            } else {
                st(&indent_vec)
            };
            let ins1 = cs(&format!(
                "\n{indent}{pointer} = &{}[{}];",
                st(&base),
                st(&index)
            ));
            let mut with_assign = slice(&text, 0, start).to_vec();
            with_assign.extend(ins1);
            with_assign.extend_from_slice(slice_from(&text, start));
            text = with_assign;
            let nl = find_char(&text, '\n', opening);
            if nl < 0 {
                return None;
            }
            let body_pos = nl as usize + 1;
            let norm_kind = normal(group(function, &kind, 1));
            let ins2 = cs(&format!("    {} *{pointer};\n", st(&norm_kind)));
            let mut with_decl = text[..body_pos].to_vec();
            with_decl.extend(ins2);
            with_decl.extend_from_slice(&text[body_pos..]);
            text = with_decl;
            out.push((cs(FAMILY), text));
            if out.len() >= LIMIT {
                return Some(out);
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "element_pointer_block_head.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            Some(match variants(&text(a[0]), &text(a[1])) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            })
        }
        _ => None,
    }
}
