//! compare_call_operand_local.py: extract a call-based flag/picked comparison operand into a local before the `if`.
use super::cs;
use super::csource::rfind_char;
use super::integer_repair_support::{view, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, lstrip, re, rstrip, slice};
use super::wave10_p_util::{fm, gn, gno};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "compare_call_operand_local";
const ALL: &str = "compare_call_operand_local_all";
const LIMIT: usize = 24;
const NOT_CALLS: [&str; 6] = ["if", "while", "for", "switch", "return", "sizeof"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn if_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bif\s*\("))
}
fn relation_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?<![<>\-=!])(<=|>=|<(?![<=])|>(?![>=]))"))
}
fn flag_full_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    let call = format!(r"(?P<call>{IDENT}\s*\(\s*(?:{IDENT}(?:\s*,\s*{IDENT})*)?\s*\))");
    let cast = r"(?:\(\s*(?P<cast>u32|s32|unsigned\s+int|unsigned|int)\s*\)\s*)?";
    R.get_or_init(|| fm(&format!(r"{cast}\(\s*{call}\s*(?P<op>!=|==)\s*0\s*\)"), 0))
}
fn pick_full_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    let call = format!(r"(?P<call>{IDENT}\s*\(\s*(?:{IDENT}(?:\s*,\s*{IDENT})*)?\s*\))");
    let cast = r"(?:\(\s*(?P<cast>u32|s32|unsigned\s+int|unsigned|int)\s*\)\s*)?";
    R.get_or_init(|| {
        fm(
            &format!(
                r"{cast}\(\s*\(?\s*{call}\s*(?:(?P<op>!=|==)\s*0\s*)?\)?\s*\?\s*(?P<a>-?{NUMBER})\s*:\s*(?P<b>-?{NUMBER})\s*\)"
            ),
            0,
        )
    })
}
fn ident_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(IDENT))
}
fn brace_ws_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\{"))
}
fn else_ws_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*else\b"))
}
fn if_ws_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*if\s*\("))
}

#[derive(Clone)]
struct HitInfo {
    is_flag: bool,
    call: String,
    op: Option<String>,
    cast: Option<String>,
    a: Option<String>,
    b: Option<String>,
}

struct Operand {
    lo: usize,
    hi: usize,
    hit: HitInfo,
}

struct Site {
    start: usize,
    end: usize,
    operand: Operand,
    local: String,
}

fn first_operand(clean: &[char], start: usize, stop: usize) -> usize {
    let mut depth = 0isize;
    let mut at = start;
    while at < stop {
        let ch = clean[at];
        if ch == '(' || ch == '[' {
            depth += 1;
        } else if ch == ')' || ch == ']' {
            depth -= 1;
        } else if depth == 0
            && at + 1 < clean.len()
            && ((clean[at] == '&' && clean[at + 1] == '&') || (clean[at] == '|' && clean[at + 1] == '|'))
        {
            return at;
        } else if depth == 0 && ch == '?' {
            return start;
        }
        at += 1;
    }
    stop
}

fn statement_end(clean: &[char], mut at: usize) -> Option<usize> {
    let b_re = brace_ws_re();
    let e_re = else_ws_re();
    let i_re = if_ws_re();
    loop {
        let brace = b_re.match_at(clean, at)?;
        let end = close(clean, brace[1].unwrap() - 1, '{', '}')?;
        let Some(other) = e_re.match_at(clean, end) else {
            return Some(end);
        };
        if let Some(chain) = i_re.match_at(clean, other[1].unwrap()) {
            let shut = close_paren(clean, chain[1].unwrap() - 1)?;
            at = shut;
        } else {
            at = other[1].unwrap();
        }
    }
}

fn operand(clean: &[char], start: usize, stop: usize) -> Option<Operand> {
    let r_re = relation_re();
    let mut relations = vec![];
    for hit in finditer(r_re, clean, start, stop) {
        let before = &clean[start..hit[0].unwrap()];
        if before.iter().filter(|&&c| c == '(').count() == before.iter().filter(|&&c| c == ')').count() {
            relations.push(hit);
        }
    }
    if relations.len() != 1 {
        return None;
    }
    let rel = &relations[0];
    let fl_re = flag_full_re();
    let pk_re = pick_full_re();
    for (raw_lo, raw_hi) in [(rel[1].unwrap(), stop), (start, rel[0].unwrap())] {
        let text = slice(clean, raw_lo, raw_hi);
        let lo = raw_lo + text.len() - lstrip(text).len();
        let hi = raw_lo + rstrip(text).len();
        if lo >= hi {
            continue;
        }
        let region = &clean[..hi];
        for (is_flag, pattern) in [(true, fl_re), (false, pk_re)] {
            if let Some(hit) = pattern.match_at(region, lo) {
                let call = st(&gn(region, &hit, pattern, "call"));
                let callee = call.split('(').next().unwrap().trim();
                if NOT_CALLS.contains(&callee) {
                    continue;
                }
                return Some(Operand {
                    lo,
                    hi,
                    hit: HitInfo {
                        is_flag,
                        call,
                        op: gno(region, &hit, pattern, "op").map(|v| st(&v)),
                        cast: gno(region, &hit, pattern, "cast").map(|v| st(&v)),
                        a: if is_flag {
                            None
                        } else {
                            gno(region, &hit, pattern, "a").map(|v| st(&v))
                        },
                        b: if is_flag {
                            None
                        } else {
                            gno(region, &hit, pattern, "b").map(|v| st(&v))
                        },
                    },
                });
            }
        }
    }
    None
}

fn lines(hit: &HitInfo, kind: &str, local: &str) -> Vec<String> {
    if hit.is_flag {
        let op = hit.op.as_deref().unwrap_or("");
        return vec![format!("{kind} {local} = {} {op} 0;", hit.call)];
    }
    let other = if hit.op.as_deref() == Some("==") { "!=" } else { "==" };
    let a = hit.a.as_deref().unwrap_or("");
    let b = hit.b.as_deref().unwrap_or("");
    vec![
        format!("{kind} {local} = {a};"),
        format!("if ({} {other} 0) {{ {local} = {b}; }}", hit.call),
    ]
}

fn sites(source: &[char], name: &[char]) -> Vec<Site> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let words: BTreeSet<String> = ident_re()
        .find_all(clean)
        .into_iter()
        .map(|m| st(&clean[m[0].unwrap()..m[1].unwrap()]))
        .collect();
    let mut local = "call_operand".to_string();
    while words.contains(&local) {
        local.push('_');
    }
    let mut found = vec![];
    for hit in finditer(if_re(), clean, part.opening + 1, part.end) {
        let Some(shut) = close_paren(clean, hit[1].unwrap() - 1) else {
            continue;
        };
        let lo = hit[1].unwrap();
        let hi = first_operand(clean, lo, shut - 1);
        if hi == lo {
            continue;
        }
        let Some(op) = operand(clean, lo, hi) else {
            continue;
        };
        let Some(end) = statement_end(clean, shut) else {
            continue;
        };
        found.push(Site {
            start: hit[0].unwrap(),
            end,
            operand: op,
            local: local.clone(),
        });
    }
    found
}

fn apply(source: &[char], site: &Site, kind: &str) -> Text {
    let line_start = (rfind_char(source, '\n', site.start) + 1) as usize;
    let raw_indent = &source[line_start..site.start];
    let indent = st(&raw_indent[..raw_indent.len() - lstrip(raw_indent).len()]);
    let statement = format!(
        "{}{}{}",
        st(&source[site.start..site.operand.lo]),
        site.local,
        st(&source[site.operand.hi..site.end])
    );
    let body_lines: Vec<String> = lines(&site.operand.hit, kind, &site.local)
        .into_iter()
        .map(|l| format!("{indent}    {l}"))
        .collect();
    let body = body_lines.join("\n");
    let mut out = source[..site.start].to_vec();
    out.extend_from_slice(&cs(&format!(
        "{{\n{body}\n{indent}    {statement}\n{indent}}}"
    )));
    out.extend_from_slice(&source[site.end..]);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let found_sites = sites(source, name);
    if found_sites.is_empty() {
        return vec![];
    }
    let mut out: Vec<(String, Text)> = vec![];
    if found_sites.len() > 1 {
        let total = found_sites.len();
        for kind in ["u32", "s32"] {
            let mut text = source.to_vec();
            let mut left = sites(&text, name);
            let mut done = 0usize;
            while !left.is_empty() && done < total {
                let last = left.last().unwrap();
                let k = last.operand.hit.cast.as_deref().unwrap_or(kind);
                text = apply(&text, last, k);
                left = sites(&text, name);
                done += 1;
            }
            if done > 1 {
                out.push((ALL.to_string(), text));
            }
        }
    }
    for site in &found_sites {
        if let Some(cast) = site.operand.hit.cast.as_deref() {
            out.push((FAMILY.to_string(), apply(source, site, cast)));
        } else {
            out.push((FAMILY.to_string(), apply(source, site, "u32")));
            out.push((FAMILY.to_string(), apply(source, site, "s32")));
        }
    }
    let mut deduped: Vec<(String, Text)> = vec![];
    for item in out {
        if !deduped.contains(&item) {
            deduped.push(item);
            if deduped.len() >= LIMIT {
                break;
            }
        }
    }
    deduped
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_call_operand_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
