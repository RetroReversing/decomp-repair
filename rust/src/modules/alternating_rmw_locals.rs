//! alternating_rmw_locals.py: a run of field updates staged through two scratch locals that take turns.
//!
//! `variants(source, name)` mirrors the Python module over `&[char]` code-point slices. Total on valid string inputs;
//! returns `None` (`"ni"`) only when wire arguments are missing or `"none"`.
use super::cs;
use super::csource::{blank, find, strip};
use super::pattern_repairs::{contains, finditer, re, re_m, slice, slice_from};
use super::wave10_p_util::{gn, gno, gspan};
use super::wave3_m_util::find_ch;
use crate::pyre::{Regex, DOTALL};
use std::sync::OnceLock;

type Text = Vec<char>;
type Update = (Text, char, Text);

const FAMILY: &str = "alternating_rmw_locals";
const MIN_RUN: usize = 3;
const NUM_PAT: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";
const CAST_PAT: &str = r"(?:\(\s*(?:signed\s+|unsigned\s+)?[A-Za-z_]\w*\s*\)\s*)";

fn typed_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(r"(?:M2C_FIELD\s*\([^,;=]+,\s*|\*\s*\(\s*(?:\(\s*)?)(?P<type>[su](?:8|16|32))\s*\*(?!\s*\*)")
    })
}

fn line_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^(?P<indent>[ \t]+)(?P<body>[^\n;{}]+);[ \t]*$"))
}

fn assign_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?P<lhs>[^=]+?)\s*(?P<op>[-+|&^])?=(?!=)\s*(?P<rhs>.+)\Z"))
}

fn step_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:(?P<pre>\+\+|--)\s*(?P<a>.+)|(?P<b>.+?)\s*(?P<post>\+\+|--))\Z"))
}

fn cast_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(CAST_PAT))
}

fn num_full_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?:{NUM_PAT})\Z")))
}

fn tail_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?P<read>.+?)\s*(?P<op>[-+|&^])\s*(?P<k>{NUM_PAT})\Z")))
}

fn if_open_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*if\s*\("))
}

fn cond_lt_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        super::rx(
            &[&cs(&format!(r"(?P<read>.+?)\s*<\s*(?P<k>{NUM_PAT})\Z"))],
            DOTALL,
        )
    })
}

fn rmw_present_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\brmw_(?:first|second)\b"))
}

fn group_unwrap(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && t.last() == Some(&')') {
        let mut depth = 0i64;
        let mut broke = false;
        for (at, &ch) in t.iter().enumerate() {
            depth += (ch == '(') as i64 - (ch == ')') as i64;
            if depth == 0 && at < t.len() - 1 {
                broke = true;
                break;
            }
        }
        if broke {
            return t;
        }
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

fn uncast(text: &[char]) -> Text {
    let mut t = group_unwrap(text);
    let c_re = cast_rx();
    loop {
        let Some(found) = c_re.match_at(&t, 0) else {
            return t;
        };
        let after = found[1].unwrap();
        if after >= t.len() || "+-*&".contains(t[after]) {
            return t;
        }
        t = group_unwrap(&t[after..]);
    }
}

fn memory(lvalue: &[char]) -> bool {
    typed_rx().match_at(lvalue, 0).is_some()
}

fn update(body: &[char]) -> Option<Update> {
    let body = strip(body);
    let s_re = step_rx();
    if let Some(step) = s_re.match_at(body, 0) {
        let inner = gno(body, &step, s_re, "a")
            .or_else(|| gno(body, &step, s_re, "b"))
            .unwrap();
        let lvalue = strip(&inner).to_vec();
        if !memory(&lvalue) {
            return None;
        }
        let op_ch = gno(body, &step, s_re, "pre")
            .or_else(|| gno(body, &step, s_re, "post"))
            .unwrap()[0];
        return Some((lvalue, op_ch, vec!['1']));
    }
    let a_re = assign_rx();
    let found = a_re.match_at(body, 0)?;
    let lvalue = strip(&gn(body, &found, a_re, "lhs")).to_vec();
    if !memory(&lvalue) {
        return None;
    }
    let rhs = strip(&gn(body, &found, a_re, "rhs")).to_vec();
    if let Some(op) = gno(body, &found, a_re, "op") {
        return if num_full_rx().match_at(&rhs, 0).is_some() {
            Some((lvalue, op[0], rhs))
        } else {
            None
        };
    }
    let u = uncast(&rhs);
    let t_re = tail_rx();
    let tail = t_re.match_at(&u, 0)?;
    let read = gn(&u, &tail, t_re, "read");
    if uncast(&read) != lvalue {
        return None;
    }
    Some((
        lvalue,
        gn(&u, &tail, t_re, "op")[0],
        gn(&u, &tail, t_re, "k"),
    ))
}

struct RunItem {
    start: usize,
    end: usize,
    indent: Text,
    upd: Update,
}

fn runs(source: &[char], clean: &[char], start: usize, end: usize) -> Vec<Vec<RunItem>> {
    let l_re = line_rx();
    let mut out = vec![];
    let mut run: Vec<RunItem> = vec![];
    let mut last: Option<usize> = None;
    for line in finditer(l_re, clean, start, end) {
        let (b_start, b_end) = gspan(&line, l_re, "body").unwrap();
        let real = slice(source, b_start, b_end);
        let upd_opt = update(real);
        let l_start = line[0].unwrap();
        let l_end = line[1].unwrap();
        let indent = gn(clean, &line, l_re, "indent");
        let joined = last.map_or(false, |la| strip(slice(clean, la, l_start)).is_empty());
        if let Some(upd) = upd_opt {
            if !run.is_empty() && joined && upd.0 != run.last().unwrap().upd.0 {
                run.push(RunItem {
                    start: l_start,
                    end: l_end,
                    indent,
                    upd,
                });
            } else {
                if run.len() >= MIN_RUN {
                    out.push(std::mem::take(&mut run));
                }
                run = vec![RunItem {
                    start: l_start,
                    end: l_end,
                    indent,
                    upd,
                }];
            }
        } else {
            if run.len() >= MIN_RUN {
                out.push(std::mem::take(&mut run));
            }
            run.clear();
        }
        last = Some(l_end);
    }
    if run.len() >= MIN_RUN {
        out.push(run);
    }
    out
}

fn staged(local: &str, upd: &Update) -> Text {
    let mut out = cs(local);
    out.extend(cs(" = "));
    out.extend_from_slice(&upd.0);
    out.extend(cs("; "));
    out.extend(cs(local));
    out.push(' ');
    out.push(upd.1);
    out.extend(cs("= "));
    out.extend_from_slice(&upd.2);
    out.extend(cs("; "));
    out.extend_from_slice(&upd.0);
    out.extend(cs(" = "));
    out.extend(cs(local));
    out.push(';');
    out
}

fn unsigned_read(read: &[char], lvalue: &[char]) -> bool {
    if uncast(read) != lvalue {
        return false;
    }
    let t_re = typed_rx();
    let m = t_re.match_at(lvalue, 0).unwrap();
    let tp = gn(lvalue, &m, t_re, "type");
    tp == cs("u8") || tp == cs("u16")
}

fn compare(
    source: &[char],
    clean: &[char],
    at: usize,
    updates: &[&Update],
) -> Option<(usize, usize, Text, Text)> {
    let found = if_open_rx().match_at(slice_from(clean, at), 0)?;
    let found_end = at + found[1].unwrap();
    let mut depth = 1i64;
    let mut close = found_end;
    while close < clean.len() && depth != 0 {
        depth += (clean[close] == '(') as i64 - (clean[close] == ')') as i64;
        close += 1;
    }
    let cond_end = close.saturating_sub(1);
    let condition = slice(source, found_end, cond_end);
    let stripped = strip(condition);
    let c_re = cond_lt_rx();
    let parts = c_re.match_at(stripped, 0)?;
    if contains(condition, "&&") || contains(condition, "||") {
        return None;
    }
    let read = gn(stripped, &parts, c_re, "read");
    let limit = gn(stripped, &parts, c_re, "k");
    let last_lval = &updates.last().unwrap().0;
    for upd in &updates[..updates.len() - 1] {
        if &upd.0 != last_lval && unsigned_read(&read, &upd.0) {
            return Some((found_end, cond_end, upd.0.clone(), limit));
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    if rmw_present_rx().search(source, 0).is_some() {
        return vec![];
    }
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span.0, span.1) else { return vec![] };
    let locals = ["rmw_first", "rmw_second"];
    let declared = cs("\n    s32 rmw_first;\n    u32 rmw_second;");
    let mut out: Vec<(String, Text)> = vec![];

    for run in runs(source, &clean, opening + 1, span.1) {
        let updates: Vec<&Update> = run.iter().map(|r| &r.upd).collect();
        let start = run[0].start;
        let end = run.last().unwrap().end;
        let indent = &run[0].indent;
        let taking_turns: Vec<&str> = (0..updates.len()).map(|i| locals[i % 2]).collect();

        let build = |lines: &[Text], rest: &[char]| -> Text {
            let mut res = source[..opening + 1].to_vec();
            res.extend_from_slice(&declared);
            res.extend_from_slice(&source[opening + 1..start]);
            for (k, line) in lines.iter().enumerate() {
                if k > 0 {
                    res.push('\n');
                }
                res.extend_from_slice(line);
            }
            res.extend_from_slice(rest);
            res
        };

        let mut alt_turns = taking_turns[..taking_turns.len() - 1].to_vec();
        alt_turns.push(locals[0]);
        for names in [&taking_turns, &alt_turns] {
            let lines: Vec<Text> = names
                .iter()
                .zip(updates.iter())
                .map(|(&local, &upd)| {
                    let mut l = indent.clone();
                    l.extend(staged(local, upd));
                    l
                })
                .collect();
            let child = build(&lines, &source[end..]);
            if !out.iter().any(|(_, c)| c == &child) {
                out.push((FAMILY.to_string(), child));
            }
        }

        if let Some((begin, stop, field, limit)) = compare(source, &clean, end, &updates) {
            let (lvalue, op, k) = updates.last().unwrap();
            let mut lines: Vec<Text> = taking_turns[..taking_turns.len() - 1]
                .iter()
                .zip(updates[..updates.len() - 1].iter())
                .map(|(&local, &upd)| {
                    let mut l = indent.clone();
                    l.extend(staged(local, upd));
                    l
                })
                .collect();
            let mut tail = indent.clone();
            tail.extend(cs("rmw_first = "));
            tail.extend_from_slice(lvalue);
            tail.extend(cs("; rmw_second = "));
            tail.extend_from_slice(&field);
            tail.extend(cs("; "));
            tail.extend_from_slice(lvalue);
            tail.extend(cs(" = rmw_first "));
            tail.push(*op);
            tail.push(' ');
            tail.extend_from_slice(k);
            tail.extend(cs(";\n"));
            tail.extend_from_slice(indent);
            tail.extend(cs("do { rmw_second = rmw_second < "));
            tail.extend_from_slice(&limit);
            tail.extend(cs("; } while (0);"));
            lines.push(tail);

            let mut rest = source[end..begin].to_vec();
            rest.extend(cs("rmw_second"));
            rest.extend_from_slice(&source[stop..]);
            out.push((FAMILY.to_string(), build(&lines, &rest)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "alternating_rmw_locals.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".to_string());
            }
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
