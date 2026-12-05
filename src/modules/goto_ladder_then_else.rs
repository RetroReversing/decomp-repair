//! goto_ladder_then_else.py: guards that jump into a later `if`'s then-arm, written as one `if`/`else if` chain.
//!
//! `variants(source, name)` is total on valid `(str, str)` inputs and never returns `None`/`"ni"`.
use super::csource::{blank, find, find_char, strip, sub};
use super::pattern_repairs::{close, finditer, negate, re, rstrip, slice};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "goto_ladder_then_else";
const LIMIT: usize = 8;

fn re_if() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bif\s*\("))
}

fn re_brace() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\{"))
}

fn re_label() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?<=[;{}])\s*(?P<label>[A-Za-z_]\w*)\s*:(?!:)"))
}

fn re_head() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\{\s*(?:[A-Za-z_]\w*\s*=(?!=)\s*[^;{}]+?;\s*)?(?P<label>[A-Za-z_]\w*)\s*:(?!:)"))
}

fn re_guard_full() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(r"(?:\{\s*(?:(?P<v>[A-Za-z_]\w*)\s*=(?!=)\s*(?P<k>[^;{}]+?)\s*;\s*)?goto\s+(?P<label>\w+)\s*;\s*\})\Z")
    })
}

fn re_number_full() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*)\Z"))
}

fn re_first_full() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:(?:([A-Za-z_]\w*)\s*=(?!=)\s*([^;{}]+?)\s*;)?)\Z"))
}

fn re_else_brace() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*else\s*\{"))
}

fn re_else_end() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\belse\s*$"))
}

fn re_bad_run() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bgoto\b|\bcase\b|\bdefault\b"))
}

fn re_run_decl() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(r"(?<=[;{}])\s*(?:const\s+|volatile\s+|register\s+|struct\s+)*(?!return\b|else\b)[A-Za-z_]\w*[\s*]+[A-Za-z_]\w*\s*(?:\[[^\]]*\]\s*)?(?:=[^;]*)?;")
    })
}

fn if_at(clean: &[char], at: usize) -> Option<((usize, usize), usize, usize)> {
    let m = re_if().match_at(clean, at)?;
    let paren = close(clean, m[1].unwrap() - 1, '(', ')')?;
    if paren == 0 {
        return None;
    }
    let brace = re_brace().match_at(clean, paren)?;
    let end = close(clean, brace[1].unwrap() - 1, '{', '}')?;
    if end == 0 {
        return None;
    }
    Some(((m[1].unwrap(), paren - 1), brace[1].unwrap() - 1, end))
}

struct Guard {
    at: usize,
    cond: (usize, usize),
    body_span: (usize, usize),
    v: Option<Text>,
    k_span: Option<(usize, usize)>,
}

fn guards(clean: &[char], start: usize, stop: usize, label: &[char]) -> Vec<Guard> {
    let ifs: Vec<usize> = finditer(re_if(), clean, start, stop)
        .into_iter()
        .map(|m| m[0].unwrap())
        .collect();
    let mut found = vec![];
    let mut edge = stop;
    for at in ifs.into_iter().rev() {
        let Some((cond, brace, end)) = if_at(clean, at) else {
            continue;
        };
        if end > edge || !strip(slice(clean, end, edge)).is_empty() {
            continue;
        }
        let Some(body) = re_guard_full().match_at(&clean[..end], brace) else {
            break;
        };
        if gn(clean, &body, re_guard_full(), "label") != label
            || re_else_end().search(&clean[start..at], 0).is_some()
        {
            break;
        }
        let v = gspan(&body, re_guard_full(), "v").map(|(s, e)| clean[s..e].to_vec());
        let k_span = gspan(&body, re_guard_full(), "k");
        found.push(Guard {
            at,
            cond,
            body_span: (body[0].unwrap(), body[1].unwrap()),
            v,
            k_span,
        });
        edge = at;
    }
    found.reverse();
    found
}

fn trim_newlines(mut t: &[char]) -> &[char] {
    while t.first() == Some(&'\n') {
        t = &t[1..];
    }
    while t.last() == Some(&'\n') {
        t = &t[..t.len() - 1];
    }
    t
}

fn trim_leading_newlines(mut t: &[char]) -> &[char] {
    while t.first() == Some(&'\n') {
        t = &t[1..];
    }
    t
}

fn arm(text: &[char]) -> Text {
    let mut out = cs("{\n");
    out.extend_from_slice(rstrip(trim_newlines(text)));
    out.extend_from_slice(&cs("\n}"));
    out
}

fn carries_only(
    clean: &[char],
    start: usize,
    stop: usize,
    local: &[char],
    guards_list: &[Guard],
    head: (usize, usize),
    run: (usize, usize),
    values: &[Text],
) -> bool {
    if !values
        .iter()
        .all(|v| re_number_full().match_at(strip(v), 0).is_some())
    {
        return false;
    }
    let body = find_char(clean, '{', start);
    if body < 0 {
        return false;
    }
    let body = body as usize;
    let esc_local = escape(local);
    let decl_re = rx(
        &[&cs(r"(?<=[;{}])\s*[A-Za-z_]\w*[\s*]+"), &esc_local, &cs(r"\s*;")],
        0,
    );
    let Some(declared) = decl_re.search(&clean[body..stop], 0) else {
        return false;
    };
    let declaration = (body + declared[0].unwrap(), body + declared[1].unwrap());
    let mut sets: Vec<(usize, usize)> = guards_list.iter().map(|g| g.body_span).collect();
    sets.push(head);
    sets.push(declaration);
    sets.push(run);

    let write_re = rx(
        &[
            &cs(r"(?<![\w.>])"),
            &esc_local,
            &cs(r"\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--)|(?:\+\+|--|(?<!&)&)\s*"),
            &esc_local,
            &cs(r"\b"),
        ],
        0,
    );
    if write_re.search(&clean[run.0..run.1], 0).is_some() {
        return false;
    }
    let use_re = rx(&[&cs(r"(?<![\w.>])"), &esc_local, &cs(r"\b")], 0);
    finditer(&use_re, clean, body, stop).into_iter().all(|u| {
        let us = u[0].unwrap();
        sets.iter().any(|&(a, b)| a <= us && us < b)
    })
}

fn drop_declaration(source: &[char], name: &[char], local: &[char]) -> Text {
    let Some(span) = find(source, name) else {
        return source.to_vec();
    };
    let esc_local = escape(local);
    let use_re = rx(&[&cs(r"(?<![\w.>])"), &esc_local, &cs(r"\b")], 0);
    if use_re
        .find_all(&blank(source)[span.0..span.1])
        .len()
        != 1
    {
        return source.to_vec();
    }
    let del_re = rx(
        &[&cs(r"\n[ \t]*[A-Za-z_]\w*[ \t*]+"), &esc_local, &cs(r"[ \t]*;")],
        0,
    );
    let hits = finditer(&del_re, source, span.0, span.1);
    if let Some(m) = hits.first() {
        let mut out = source[..m[0].unwrap()].to_vec();
        out.extend_from_slice(&source[m[1].unwrap()..]);
        out
    } else {
        source.to_vec()
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else {
        return vec![];
    };
    let clean = blank(source);
    let (start, stop) = span;
    let mut out: Vec<(String, Text)> = vec![];
    let default_tag = cs("default");

    for label in finditer(re_head(), &clean, start, stop) {
        let tag = gn(&clean, &label, re_head(), "label");
        if tag == default_tag {
            continue;
        }
        let esc_tag = escape(&tag);
        let goto_tag_re = rx(&[&cs(r"\bgoto\s+"), &esc_tag, &cs(r"\s*;")], 0);
        if goto_tag_re.search(&clean[start..stop], 0).is_none() {
            continue;
        }
        let label_start = label[0].unwrap();
        let label_name_start = gspan(&label, re_head(), "label").unwrap().0;
        let label_end = label[1].unwrap();

        let mut holder = None;
        for m in finditer(re_if(), &clean, start, label_start).into_iter().rev() {
            if let Some(parts) = if_at(&clean, m[0].unwrap()) {
                if parts.1 == label_start {
                    holder = Some((m[0].unwrap(), parts));
                    break;
                }
            }
        }
        let Some((at, (condition, brace, end))) = holder else {
            continue;
        };
        let head_str = strip(&clean[brace + 1..label_name_start]);
        let Some(first) = re_first_full().match_at(head_str, 0) else {
            continue;
        };
        let Some(other) = re_else_brace().match_at(&clean, end) else {
            continue;
        };
        let Some(other_end) = close(&clean, other[1].unwrap() - 1, '{', '}') else {
            continue;
        };
        if other_end == 0 {
            continue;
        }
        let run = (label_end, end - 1);
        if re_bad_run().search(&clean[run.0..run.1], 0).is_some()
            || re_label().search(&clean[..run.1], run.0 - 1).is_some()
            || re_run_decl().search(&clean[run.0 - 1..run.1], 0).is_some()
        {
            continue;
        }
        let guards_list = guards(&clean, start, at, &tag);
        let jumps = goto_tag_re.find_all(&clean[start..stop]).len();
        if guards_list.is_empty()
            || jumps != guards_list.len()
            || re_else_end()
                .search(&clean[start..guards_list[0].at], 0)
                .is_some()
        {
            continue;
        }
        let local: Option<Text> = first[2].map(|s| head_str[s..first[3].unwrap()].to_vec());
        if guards_list.iter().any(|g| g.v != local) {
            continue;
        }

        let mut values: Vec<Text> = guards_list
            .iter()
            .map(|g| match (&local, g.k_span) {
                (Some(_), Some((ks, ke))) => source[ks..ke].to_vec(),
                _ => vec![],
            })
            .collect();
        let last_val = if local.is_some() {
            let hdr_src = &source[brace + 1..label_name_start];
            let eq_pos = hdr_src.iter().position(|&c| c == '=').unwrap();
            let after_eq = &hdr_src[eq_pos + 1..];
            let semi_pos = after_eq.iter().rposition(|&c| c == ';').unwrap();
            strip(&after_eq[..semi_pos]).to_vec()
        } else {
            vec![]
        };
        values.push(last_val);

        let conditions: Vec<&[char]> = guards_list
            .iter()
            .map(|g| &source[g.cond.0..g.cond.1])
            .collect();
        let last = &source[condition.0..condition.1];
        let text = &source[run.0..run.1];
        let else_arm = &source[other[1].unwrap() - 1..other_end];

        let mut spellings: Vec<(Vec<Text>, bool)> = vec![];
        if let Some(ref loc) = local {
            if carries_only(
                &clean,
                start,
                stop,
                loc,
                &guards_list,
                (brace, label_name_start),
                run,
                &values,
            ) {
                let loc_re = rx(&[&cs(r"(?<![\w.>])"), &escape(loc), &cs(r"\b")], 0);
                let subst_arms: Vec<Text> = values
                    .iter()
                    .map(|v| sub(&loc_re, text, strip(v)))
                    .collect();
                spellings.push((subst_arms, true));
            }
        }
        let text_stripped = trim_leading_newlines(trim_newlines(text));
        let prefixed_arms: Vec<Text> = values
            .iter()
            .map(|v| {
                let mut a = Text::new();
                if let Some(ref loc) = local {
                    a.extend_from_slice(loc);
                    a.extend_from_slice(&cs(" = "));
                    a.extend_from_slice(strip(v));
                    a.extend_from_slice(&cs(";\n"));
                }
                a.extend_from_slice(text_stripped);
                a
            })
            .collect();
        spellings.push((prefixed_arms, false));

        for (arms, drop) in spellings {
            let mut chain = Text::new();
            for (test, a) in conditions.iter().zip(arms.iter()) {
                chain.extend_from_slice(&cs("if ("));
                chain.extend_from_slice(test);
                chain.extend_from_slice(&cs(") "));
                chain.extend_from_slice(&arm(a));
                chain.extend_from_slice(&cs(" else "));
            }
            let last_arm = arm(arms.last().unwrap());
            for flipped in [true, false] {
                let mut tail = Text::new();
                if !flipped {
                    tail.extend_from_slice(&cs("if ("));
                    tail.extend_from_slice(last);
                    tail.extend_from_slice(&cs(") "));
                    tail.extend_from_slice(&last_arm);
                    tail.extend_from_slice(&cs(" else "));
                    tail.extend_from_slice(else_arm);
                } else {
                    let neg = negate(last).unwrap_or_else(|| cs("None"));
                    tail.extend_from_slice(&cs("if ("));
                    tail.extend_from_slice(&neg);
                    tail.extend_from_slice(&cs(") "));
                    tail.extend_from_slice(else_arm);
                    tail.extend_from_slice(&cs(" else "));
                    tail.extend_from_slice(&last_arm);
                }
                let mut child = source[..guards_list[0].at].to_vec();
                child.extend_from_slice(&chain);
                child.extend_from_slice(&tail);
                child.extend_from_slice(&source[other_end..]);
                if drop {
                    if let Some(ref loc) = local {
                        child = drop_declaration(&child, name, loc);
                    }
                }
                out.push((FAMILY.to_string(), child));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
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
        "goto_ladder_then_else.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let res = variants(&text(a[0]), &text(a[1]));
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
