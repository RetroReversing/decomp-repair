//! preincrement_before_test.py: move a preincrement/predecrement or compound step opening an `if` condition
//! (or its mirrored right side) onto its own line before the `if`.
//!
//! `variants(source, name)` is total on valid `(str, str)` inputs and never returns `None`/`"ni"`.
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, re, re_m, rstrip, slice, Edit};
use super::wave10_p_util::{gn, gno, gspan};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "preincrement_before_test";
const LIMIT: usize = 8;

const LVALUE: &str = r"[A-Za-z_]\w*(?:\s*(?:->|\.)\s*[A-Za-z_]\w*)*";
const VALUE: &str = r"(?:[A-Za-z_]\w*(?:\s*(?:->|\.)\s*[A-Za-z_]\w*)*|0[xX][0-9a-fA-F]+[uUlL]*|-?[0-9]+[uUlL]*)";
const COMPARE: &str = r"(?:==|!=|<=|>=|(?<![<>-])<(?![<=])|(?<![<>-])>(?![>=]))";

fn step_pat() -> String {
    format!(
        concat!(
            r"(?:(?P<prefix>\+\+|--)\s*(?P<target>{LVALUE})(?![\w\[(]|\s*(?:->|\.|\[|\())",
            r"|\(\s*(?P<compound>{LVALUE})\s*(?P<op>[+-])=\s*(?P<amount>{VALUE})\s*\))"
        ),
        LVALUE = LVALUE,
        VALUE = VALUE
    )
}

fn re_first() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?P<open>[\s(]*?){}", step_pat())))
}

fn re_mirrored() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?:\s*(?P<value>{VALUE})\s*{COMPARE}\s*{}\s*)\Z", step_pat())))
}

fn re_if() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bif\s*\("))
}

fn re_split_op() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"&&|\|\||\?|,"))
}

fn re_bad_body() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#"))
}

fn name_re(lvalue: &[char]) -> Regex {
    rx(&[&cs(r"(?<![\w.>])"), &escape(lvalue), &cs(r"(?!\w)")], 0)
}

fn sites(part: &View) -> Vec<Vec<Edit>> {
    let clean = &part.clean;
    let limit = part.end.saturating_sub(1);
    let body = slice(clean, part.opening + 1, limit);
    let mut out = vec![];
    for statement in re_if().find_all(body) {
        let start = part.opening + 1 + statement[0].unwrap();
        let previous = rstrip(&clean[..start]);
        match previous.last() {
            Some(&c) if matches!(c, ';' | '{' | '}') => {}
            _ => continue,
        }
        let opening = part.opening + 1 + statement[1].unwrap() - 1;
        let Some(closing) = close(clean, opening, '(', ')') else { continue };
        let condition = slice(clean, opening + 1, closing - 1);

        let (found, is_mirrored, re_used): (Vec<Option<usize>>, bool, &Regex) =
            if let Some(m) = re_mirrored().match_at(condition, 0) {
                (m, true, re_mirrored())
            } else if let Some(m) = re_first().match_at(condition, 0) {
                (m, false, re_first())
            } else {
                continue;
            };

        let lvalue = gno(condition, &found, re_used, "target")
            .unwrap_or_else(|| gn(condition, &found, re_used, "compound"));
        let rest = &condition[found[1].unwrap()..];
        let base = lvalue.split(|&c| c == '-').next().unwrap();
        let base = base.split(|&c| c == '.').next().unwrap();
        let base = strip(base);
        let vol_re = rx(&[&cs(r"\bvolatile\b[^;{}]*\b"), &escape(base), &cs(r"\b")], 0);
        if vol_re.search(clean, 0).is_some() {
            continue;
        }

        let lv_re = name_re(&lvalue);
        if is_mirrored {
            let val = gn(condition, &found, re_used, "value");
            if lv_re.search(&val, 0).is_some() {
                continue;
            }
        } else {
            let operand = match re_split_op().search(rest, 0) {
                Some(m) => &rest[..m[0].unwrap()],
                None => rest,
            };
            if lv_re.search(operand, 0).is_some() {
                continue;
            }
        }

        let prefix_opt = gno(condition, &found, re_used, "prefix");
        let (begin, finish, step) = if let Some(prefix) = prefix_opt {
            let (ps, _) = gspan(&found, re_used, "prefix").unwrap();
            let (_, te) = gspan(&found, re_used, "target").unwrap();
            let mut s = lvalue.clone();
            s.extend_from_slice(&prefix);
            s.push(';');
            (ps, te, s)
        } else {
            let search_from = if is_mirrored {
                gspan(&found, re_used, "value").unwrap().1
            } else {
                found[0].unwrap()
            };
            let begin = search_from + condition[search_from..].iter().position(|&c| c == '(').unwrap();
            let amt_end = gspan(&found, re_used, "amount").unwrap().1;
            let finish = amt_end + condition[amt_end..].iter().position(|&c| c == ')').unwrap() + 1;
            let op = gn(condition, &found, re_used, "op");
            let amount = gn(condition, &found, re_used, "amount");
            let mut s = lvalue.clone();
            s.push(' ');
            s.extend_from_slice(&op);
            s.extend_from_slice(&cs("= "));
            s.extend_from_slice(&amount);
            s.push(';');
            (begin, finish, s)
        };

        let line = (rfind_char(clean, '\n', start) + 1) as usize;
        let lead = &clean[line..start];
        let mut text = step;
        if strip(lead).is_empty() {
            text.push('\n');
            text.extend_from_slice(lead);
        } else {
            text.push(' ');
        }
        out.push(vec![
            (start, start, text),
            (opening + 1 + begin, opening + 1 + finish, lvalue),
        ]);
    }
    let _ = IDENT;
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_bad_body().search(part.body(), 0).is_some() {
        return vec![];
    }
    let sites = sites(&part);
    let mut children = vec![];
    if sites.len() > 1 {
        let all: Vec<Edit> = sites.iter().flat_map(|s| s.iter().cloned()).collect();
        children.push((FAMILY.to_string(), edit(source, &all)));
    }
    for site in sites {
        children.push((FAMILY.to_string(), edit(source, &site)));
    }
    children.truncate(LIMIT);
    children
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
    s.split('.').all(|h| !h.is_empty() && u32::from_str_radix(h, 16).ok().and_then(char::from_u32).is_some())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "preincrement_before_test.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let res = variants(&text(a[0]), &text(a[1]));
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
