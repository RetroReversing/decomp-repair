//! member_update_reread.py: rewrite compound updates (`long` then `short`) through a single-assigned pointer
//! member copy `local = M2C_FIELD(base, ...)` / `base->field` (with `base` unassigned) to reread the member directly.
//! `variants(source, name)` is infallible.
use super::cs;
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, re, slice};
use super::wave3_m_util::find_ch;
use super::wave10_p_util::{gn, gno, gspan};
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "member_update_reread";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPE: &str = r"[A-Za-z_][\w ]*?\**\s*\*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn load_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"(?<![\w.>])(?P<local>{IDENT}) = (?P<load>M2C_FIELD\((?P<base>{IDENT}), {TYPE}, \w+\)|(?P<arrow>{IDENT})->{IDENT});"
        ))
    })
}

fn updates(clean: &[char], local: &[char]) -> Vec<(usize, usize, Text, Text, Text)> {
    let loc = st(local);
    let place = format!(r"(?P<place>M2C_FIELD\({loc}, {TYPE}, \w+\)|{loc}->{IDENT})");
    let op = r"(?P<op>[-+&|^])";
    let value = r"(?P<value>-?(?:0[xX][0-9a-fA-F]+|\d+))";
    let long = re(&format!(
        r"(?<=[;{{}}\n])[ \t]*{place} = (?:\(\w+\) )?\((?P=place) {op} {value}\);"
    ));
    let short = re(&format!(r"(?<=[;{{}}\n])[ \t]*{place} {op}= {value};"));
    let mut out = vec![];
    for pat in [&long, &short] {
        for hit in pat.find_all(clean) {
            out.push((
                gspan(&hit, pat, "place").unwrap().0,
                hit[1].unwrap(),
                gn(clean, &hit, pat, "place"),
                gn(clean, &hit, pat, "op"),
                gn(clean, &hit, pat, "value"),
            ));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(body) = find_ch(&clean, '{', span.0, span.1) else { return vec![] };
    let l_re = load_re();
    let fn_body = slice(&clean, body, span.1);
    let mut result = vec![];
    for load in finditer(l_re, &clean, body, span.1) {
        let local = gn(&clean, &load, l_re, "local");
        let base = gno(&clean, &load, l_re, "base")
            .or_else(|| gno(&clean, &load, l_re, "arrow"))
            .unwrap();
        if local == base {
            continue;
        }
        let assigned_re = |n: &[char]| {
            re(&format!(
                r"(?<![\w.>]){}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)",
                st(n)
            ))
        };
        if assigned_re(&local).find_all(fn_body).len() != 1 || assigned_re(&base).search(fn_body, 0).is_some() {
            continue;
        }
        let (ls, le) = gspan(&load, l_re, "load").unwrap();
        let member = slice(source, ls, le);
        let load_end = load[1].unwrap();
        for (start, end, place, op, value) in updates(&clean[..span.1], &local) {
            if start < load_end {
                continue;
            }
            let through = if place.starts_with(&cs("M2C_FIELD")) {
                let needle = cs(&format!("M2C_FIELD({}, ", st(&local)));
                let repl = cs(&format!("M2C_FIELD({}, ", st(member)));
                if let Some(pos) = place.windows(needle.len()).position(|w| w == needle.as_slice()) {
                    let mut v = Vec::with_capacity(place.len() + repl.len());
                    v.extend_from_slice(&place[..pos]);
                    v.extend_from_slice(&repl);
                    v.extend_from_slice(&place[pos + needle.len()..]);
                    v
                } else {
                    place
                }
            } else {
                let mut v = Vec::with_capacity(member.len() + place.len());
                v.extend_from_slice(member);
                v.extend_from_slice(&place[local.len()..]);
                v
            };
            let mut text = Vec::with_capacity(source.len() + through.len() + 8);
            text.extend_from_slice(&source[..start]);
            text.extend_from_slice(&through);
            text.push(' ');
            text.extend_from_slice(&op);
            text.extend_from_slice(&cs("= "));
            text.extend_from_slice(&value);
            text.push(';');
            text.extend_from_slice(&source[end..]);
            result.push((FAMILY.to_string(), text));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_update_reread.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}
