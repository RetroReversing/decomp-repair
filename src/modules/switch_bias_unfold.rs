//! switch_bias_unfold.py: a `switch` on a biased copy of a value, written on the value itself with its labels raised.
//!
//! `variants` returns `None` (`"ni"`) when `int(..., 0)` would raise `ValueError` on a decimal literal with a leading
//! zero (e.g. `010`) or when a literal or `case + bias` overflows `i128` (reached after structural guards pass).
use super::csource::{blank, find};
use super::pattern_repairs::{close, digit_value, group, py_int, re, splice, Edit};
use super::wave3_m_util::{find_ch, find_sub};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "switch_bias_unfold";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn re_switch() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\bswitch\s*\(\s*({IDENT})\s*\)\s*\{{")))
}

fn re_nested_switch() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bswitch\s*\("))
}

fn re_case() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bcase\s+([^:]+?)\s*:"))
}

fn re_case_val() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?:-?{NUMBER})\Z")))
}

fn int0_signed(t: &[char]) -> Result<i128, ()> {
    let body = if t.first() == Some(&'-') { &t[1..] } else { t };
    if body.len() >= 2 && body[0] == '0' && (body[1] == 'x' || body[1] == 'X') {
        return py_int(t, 16).ok_or(());
    }
    if body.len() > 1
        && digit_value(body[0]) == Some(0)
        && body.iter().any(|&c| digit_value(c) != Some(0))
    {
        return Err(());
    }
    py_int(t, 10).ok_or(())
}

fn labels(clean: &[char], start: usize, end: usize) -> Result<Option<Vec<(usize, usize, i128)>>, ()> {
    let mut inner: Vec<(usize, usize)> = vec![];
    for nested in re_nested_switch().find_all(&clean[start..end]) {
        let Some(opened) = find_ch(clean, '{', start + nested[1].unwrap(), end) else {
            continue;
        };
        if let Some(shut) = close(clean, opened, '{', '}') {
            if shut != 0 {
                inner.push((opened, shut));
            }
        }
    }
    let mut found = vec![];
    for case in re_case().find_all(&clean[start..end]) {
        let at = start + case[0].unwrap();
        if inner.iter().any(|&(a, b)| a <= at && at < b) {
            continue;
        }
        let val_s = start + case[2].unwrap();
        let val_e = start + case[3].unwrap();
        let case_val = &clean[val_s..val_e];
        if re_case_val().match_at(case_val, 0).is_none() {
            return Ok(None);
        }
        found.push((val_s, val_e, int0_signed(case_val)?));
    }
    Ok(Some(found))
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else {
        return Some(vec![]);
    };
    let clean = blank(source);
    let Some(body) = find_ch(&clean, '{', span.0, span.1) else {
        return Some(vec![]);
    };
    let fn_body = &clean[body..span.1];
    let mut result = vec![];
    for switch in re_switch().find_all(fn_body) {
        let local = group(fn_body, &switch, 1);
        let esc_local = escape(local);
        let opened = body + switch[1].unwrap() - 1;
        let shut = close(&clean, opened, '{', '}');
        let sets = rx(
            &[
                &cs(r"(?<![\w.>])"),
                &esc_local,
                &cs(r"\s*=\s*("),
                &cs(IDENT),
                &cs(r")\s*-\s*("),
                &cs(NUMBER),
                &cs(r")\s*;[ \t]*\n?"),
            ],
            MULTILINE,
        )
        .find_all(fn_body);
        let declared = rx(
            &[
                &cs(r"^[ \t]*(?:s32|u32|int|unsigned(?:\s+int)?)\s+"),
                &esc_local,
                &cs(r"\s*;[ \t]*\n"),
            ],
            MULTILINE,
        )
        .search(fn_body, 0);
        let mentions = rx(&[&cs(r"(?<![\w.>])"), &esc_local, &cs(r"\b")], 0)
            .find_all(fn_body)
            .len();

        let (Some(shut), Some(decl)) = (shut, declared) else {
            continue;
        };
        if shut == 0 || sets.is_empty() || mentions != sets.len() + 2 {
            continue;
        }
        let mut values: BTreeSet<(Text, i128)> = BTreeSet::new();
        for m in &sets {
            let v = group(fn_body, m, 1).to_vec();
            let k = match int0_signed(group(fn_body, m, 2)) {
                Ok(n) => n,
                Err(()) => return None,
            };
            values.insert((v, k));
        }
        if values.len() != 1 {
            continue;
        }
        let (value, bias) = values.into_iter().next().unwrap();
        if bias == 0
            || value == local
            || sets.iter().any(|m| body + m[0].unwrap() > opened)
        {
            continue;
        }
        let written = rx(
            &[
                &cs(r"(?<![\w.>])"),
                &escape(&value),
                &cs(r"\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)"),
            ],
            0,
        );
        let between = &clean[body + sets[0][1].unwrap()..opened];
        let follow = rx(&[&cs(r"[^;{}]*;\s*"), &esc_local, &cs(r"\s*=")], 0);
        if written
            .find_all(between)
            .iter()
            .any(|w| follow.match_at(&between[w[0].unwrap()..], 0).is_none())
        {
            continue;
        }
        let Ok(cases_opt) = labels(&clean, opened, shut) else {
            return None;
        };
        let Some(cases) = cases_opt else {
            continue;
        };
        if cases.is_empty() {
            continue;
        }
        let mut edits: Vec<Edit> = sets
            .iter()
            .map(|m| (body + m[0].unwrap(), body + m[1].unwrap(), vec![]))
            .collect();
        edits.push((body + decl[0].unwrap(), body + decl[1].unwrap(), vec![]));
        let at = body + switch[0].unwrap();
        let idx = at + find_sub(&clean[at..opened], local, 0).unwrap();
        edits.push((idx, idx + local.len(), value));
        for (start, end, number) in cases {
            let Some(sum) = number.checked_add(bias) else {
                return None;
            };
            edits.push((start, end, cs(&sum.to_string())));
        }
        edits.sort();
        edits.reverse();
        let child = splice(source.to_vec(), &edits);
        result.push((FAMILY.to_string(), child));
    }
    Some(result)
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
        "switch_bias_unfold.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let Some(res) = variants(&text(a[0]), &text(a[1])) else {
                return Some("ni".to_string());
            };
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
