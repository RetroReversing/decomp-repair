//! global_test_value_local.py: a global tested and then set, its old value held in a local of the test's own block.
//!
//! `variants(source, name, header='')` mirrors the Python module over `&[char]` code-point slices.
//! `"ni"` is returned when required wire arguments are missing/none or when `header` is `"none"` (where Python raises `TypeError`).
use super::integer_repair_support::{view, IDENT};
use super::m2cfix::replace_all;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from};
use super::wave10_p_util::gn;
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;

const FAMILY: &str = "global_test_value_local";
const LIMIT: usize = 12;
const PREFIX: usize = 5;
const TYPE_WORD: &str = r"(?:unsigned|signed|char|short|int|long|[su](?:8|16|32)|[A-Z]\w*)";

fn if_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re_m(&format!(
            r"^(?P<indent>[ \t]*)if\s*\(\s*(?P<name>{IDENT})\s*(?P<test>(?:==|!=|<=|>=|<|>)\s*-?(?:0[xX][0-9a-fA-F]+|\d+)[uU]?)\s*\)\s*\{{"
        ))
    })
}

fn extern_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\bextern\s+((?:{TYPE_WORD}\s+)*{TYPE_WORD})\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;"
        ))
    })
}

fn ident_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(IDENT))
}

fn prev_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bprevious_value\d+\b"))
}

fn global_type(text: &[char], name: &[char]) -> Option<Text> {
    let id = ident_rx();
    for found in extern_rx().find_all(text) {
        let names = group(text, &found, 2);
        if id.find_all(names).into_iter().any(|m| &names[m[0].unwrap()..m[1].unwrap()] == name) {
            return Some(group(text, &found, 1).to_vec());
        }
    }
    None
}

struct Site {
    m_start: usize,
    m_end: usize,
    stop: usize,
    indent: Text,
    tested: Text,
    test: Text,
    kind: Text,
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut declarations = Vec::with_capacity(header.len() + 1 + source.len());
    declarations.extend_from_slice(header);
    declarations.push('\n');
    declarations.extend_from_slice(source);

    let taken: BTreeSet<Text> = prev_rx()
        .find_all(source)
        .into_iter()
        .map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec())
        .collect();

    let if_re = if_rx();
    let mut sites: Vec<Site> = vec![];
    for m in finditer(if_re, &part.clean, part.opening, part.end) {
        let tested = gn(&part.clean, &m, if_re, "name");
        let m_start = m[0].unwrap();
        let m_end = m[1].unwrap();
        let Some(stop) = close(&part.clean, m_end - 1, '{', '}') else { continue };
        if stop == 0 {
            continue;
        }
        let Some(kind) = global_type(&declarations, &tested) else { continue };
        let esc_tested: String = escape(&tested).into_iter().collect();
        let latch = re(&format!(r"\s*{esc_tested}\s*=(?!=)"));
        if latch.match_at(slice(&part.clean, stop, part.end), 0).is_none() {
            continue;
        }
        sites.push(Site {
            m_start,
            m_end,
            stop,
            indent: gn(&part.clean, &m, if_re, "indent"),
            tested,
            test: gn(&part.clean, &m, if_re, "test"),
            kind,
        });
    }

    let mut names: Vec<Text> = vec![];
    for n in 0..sites.len() + taken.len() + 1 {
        let candidate = cs(&format!("previous_value{n}"));
        if !taken.contains(&candidate) {
            names.push(candidate);
        }
    }

    let apply = |chosen: &[usize]| -> (String, Text) {
        let mut text = source.to_vec();
        let mut ordered = chosen.to_vec();
        ordered.sort_unstable();
        for &index in ordered.iter().rev() {
            let site = &sites[index];
            let local = &names[index];
            let mut inner = site.indent.clone();
            inner.extend_from_slice(&cs("    "));
            let body = replace_all(slice(source, site.m_end - 1, site.stop), &['\n'], &cs("\n    "));

            let mut block = Vec::new();
            block.extend_from_slice(&site.indent);
            block.extend_from_slice(&cs("{\n"));
            block.extend_from_slice(&inner);
            block.extend_from_slice(&site.kind);
            block.push(' ');
            block.extend_from_slice(local);
            block.extend_from_slice(&cs(" = "));
            block.extend_from_slice(&site.tested);
            block.extend_from_slice(&cs(";\n"));
            block.extend_from_slice(&inner);
            block.extend_from_slice(&cs("if ("));
            block.extend_from_slice(local);
            block.push(' ');
            block.extend_from_slice(&site.test);
            block.extend_from_slice(&cs(") "));
            block.extend_from_slice(&body);
            block.push('\n');
            block.extend_from_slice(&site.indent);
            block.push('}');

            let mut next = Vec::with_capacity(text.len() + block.len());
            next.extend_from_slice(slice(&text, 0, site.m_start));
            next.extend_from_slice(&block);
            next.extend_from_slice(slice_from(&text, site.stop));
            text = next;
        }
        (FAMILY.to_string(), text)
    };

    let count = sites.len();
    let mut picks: Vec<Vec<usize>> = vec![];
    for n in 2..count.min(PREFIX + 1) {
        picks.push((0..n).collect());
    }
    if count > 1 {
        picks.push((0..count).collect());
    }
    for index in 0..count {
        picks.push(vec![index]);
    }
    picks.into_iter().take(LIMIT).map(|pick| apply(&pick)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_test_value_local.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".to_string());
            }
            if a.len() > 2 && a[2] == "none" {
                return Some("ni".to_string());
            }
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
