//! break_as_return.py: a loop's `break` written as the `return` that follows the loop, and the other way round.
//!
//! `variants(source, name)` is total on valid `(str, str)` inputs and never returns `None`/`"ni"`.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, re, rstrip, slice, slice_from, Edit};
use super::wave10_p_util::gspan;
use super::wave3_m_util::find_sub;
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const BREAK: &str = "break_as_return";
const RETURN: &str = "return_as_break";
const LIMIT: usize = 12;

fn re_keyword() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(for|while|do|switch)\b"))
}

fn re_after() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    let value = format!(
        r"(?:\(\s*(?:(?:unsigned|signed|struct)\s+)*{IDENT}\s*\**\s*\)\s*)?(?&)?\s*(?:{IDENT}(?:\s*(?:\.|->)\s*{IDENT}|\s*\[\s*(?:{NUMBER})\s*\])*|-?\s*(?:{NUMBER}))"
    );
    R.get_or_init(|| re(&format!(r"\s*return\b\s*(?P<e>{value})?\s*;")))
}

fn re_tail() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*while\s*\("))
}

fn re_space() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*"))
}

fn re_semi() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*;"))
}

fn re_break_stmt() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bbreak\s*;"))
}

fn re_return_stmt() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\breturn\b(?P<e>[^;{}]*);"))
}

fn statements(clean: &[char], opening: usize, end: usize) -> (Vec<(Text, usize, usize, usize)>, Vec<usize>) {
    let mut braced = vec![];
    let mut bare = vec![];
    let mut tails: BTreeSet<usize> = BTreeSet::new();
    for hit in finditer(re_keyword(), clean, opening, end) {
        let hit_s = hit[0].unwrap();
        let hit_e = hit[1].unwrap();
        if tails.contains(&hit_s) {
            continue;
        }
        let kw = clean[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        let mut at = re_space().match_at(clean, hit_e).unwrap()[1].unwrap();
        if kw != ['d', 'o'] {
            if !slice_from(clean, at).starts_with(&['(']) {
                bare.push(hit_s);
                continue;
            }
            let Some(past) = close(clean, at, '(', ')') else {
                bare.push(hit_s);
                continue;
            };
            at = re_space().match_at(clean, past).unwrap()[1].unwrap();
        }
        if !slice_from(clean, at).starts_with(&['{']) {
            bare.push(hit_s);
            continue;
        }
        let Some(past) = close(clean, at, '{', '}') else {
            bare.push(hit_s);
            continue;
        };
        let mut statement = past;
        if kw == ['d', 'o'] {
            let tail = re_tail().match_at(clean, past);
            let test = tail
                .as_ref()
                .and_then(|t| close(clean, t[1].unwrap() - 1, '(', ')'));
            let semicolon = test.and_then(|t| re_semi().match_at(clean, t));
            let Some(semi) = semicolon else {
                bare.push(hit_s);
                continue;
            };
            let tail_m = tail.unwrap();
            let while_off = find_sub(&clean[tail_m[0].unwrap()..tail_m[1].unwrap()], &cs("while"), 0).unwrap();
            tails.insert(past + while_off);
            statement = semi[1].unwrap();
        }
        braced.push((kw, at, past, statement));
    }
    (braced, bare)
}

fn returned(source: &[char], part: &View, name: &[char], statement: usize) -> Option<Text> {
    let clean = &part.clean;
    if let Some(after) = re_after().match_at(clean, statement) {
        if let Some((es, ee)) = gspan(&after, re_after(), "e") {
            return Some(source[es..ee].to_vec());
        }
        return Some(vec![]);
    }
    let rest = strip(slice(clean, statement, part.end));
    if (rest.is_empty() || rest == ['}']) && rstrip(&clean[..part.end]).ends_with(&['}']) {
        if let Some(closes_fn) = close(clean, part.opening, '{', '}') {
            if strip(slice(clean, statement, closes_fn - 1)).is_empty()
                && rx(&[&cs(r"\bvoid\s+"), &escape(name), &cs(r"\s*\(")], 0)
                    .search(clean, 0)
                    .is_some()
            {
                return Some(vec![]);
            }
        }
    }
    None
}

fn declares(body: &[char], value: &[char]) -> bool {
    let word_re = re(&format!(r"(?<![\w.>])\b({IDENT})\b"));
    for m in word_re.find_all(value) {
        let word = &value[m[2].unwrap()..m[3].unwrap()];
        let decl_re = rx(
            &[
                &cs(r"(?:^|[{};])\s*(?!return\b|goto\b|case\b)[A-Za-z_]\w*(?:\s+|\s*\*+\s*)(?:[A-Za-z_]\w*[\s*]+)*"),
                &escape(word),
                &cs(r"\s*(?:\[|;|=(?!=)|,)"),
            ],
            0,
        );
        if decl_re.search(body, 0).is_some() {
            return true;
        }
    }
    false
}

fn squeeze(text: &[char]) -> Text {
    text.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let (braced, bare) = statements(clean, part.opening, part.end);
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: BTreeSet<Text> = BTreeSet::new();

    let mut offer = |family: &str, edits: &[Edit]| {
        let child = edit(source, edits);
        if child != source && !seen.contains(&child) && out.len() < LIMIT {
            seen.insert(child.clone());
            out.push((family.to_string(), child));
        }
    };

    let switch_kw = cs("switch");
    for (keyword, opening, past, statement) in &braced {
        let (opening, past, statement) = (*opening, *past, *statement);
        if keyword == &switch_kw || bare.iter().any(|&p| opening < p && p < past) {
            continue;
        }
        let Some(value) = returned(source, &part, name, statement) else {
            continue;
        };
        if declares(&clean[opening..past], &value) {
            continue;
        }
        let inner: Vec<(&[char], usize, usize)> = braced
            .iter()
            .filter_map(|(k, s, e, _)| {
                if opening < *s && *s < past {
                    Some((k.as_slice(), *s, *e))
                } else {
                    None
                }
            })
            .collect();
        let loops: Vec<(usize, usize)> = inner
            .iter()
            .filter_map(|&(k, s, e)| if k != switch_kw.as_slice() { Some((s, e)) } else { None })
            .collect();
        let breakable: Vec<(usize, usize)> = inner.iter().map(|&(_, s, e)| (s, e)).collect();

        let exit_text = if value.is_empty() {
            cs("return;")
        } else {
            let mut t = cs("return ");
            t.extend_from_slice(&value);
            t.push(';');
            t
        };

        let breaks: Vec<Edit> = finditer(re_break_stmt(), clean, opening, past)
            .into_iter()
            .filter_map(|hit| {
                let hs = hit[0].unwrap();
                let he = hit[1].unwrap();
                if breakable.iter().any(|&(s, e)| s < hs && hs < e) {
                    None
                } else {
                    Some((hs, he, exit_text.clone()))
                }
            })
            .collect();

        let squeezed_value = squeeze(&value);
        let break_kw = cs("break;");
        let returns: Vec<Edit> = finditer(re_return_stmt(), clean, opening, past)
            .into_iter()
            .filter_map(|hit| {
                let hs = hit[0].unwrap();
                let he = hit[1].unwrap();
                let (es, ee) = gspan(&hit, re_return_stmt(), "e").unwrap();
                if squeeze(&source[es..ee]) == squeezed_value
                    && !breakable.iter().any(|&(s, e)| s < hs && hs < e)
                    && !loops.iter().any(|&(s, e)| s < hs && hs < e)
                {
                    Some((hs, he, break_kw.clone()))
                } else {
                    None
                }
            })
            .collect();

        for (family, sites) in [(BREAK, breaks), (RETURN, returns)] {
            if sites.is_empty() {
                continue;
            }
            offer(family, &sites);
            if sites.len() > 1 {
                for site in sites {
                    offer(family, &[site]);
                }
            }
        }
    }
    out
}

fn is_valid_wire_str(s: &str) -> bool {
    if super::fmt::s(&[]) == "u:" {
        return s.starts_with("u:");
    }
    if s == "-" || s.starts_with("u:") {
        return true;
    }
    if s == "none" || s.starts_with('[') || s.starts_with('(') {
        return false;
    }
    s.split('.')
        .all(|h| !h.is_empty() && u32::from_str_radix(h, 16).ok().and_then(char::from_u32).is_some())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "break_as_return.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let res = variants(&text(a[0]), &text(a[1]));
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
