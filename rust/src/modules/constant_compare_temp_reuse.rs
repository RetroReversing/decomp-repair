//! constant_compare_temp_reuse.py: a wide constant added in a statement, held in the local an earlier test's load went through.
//! `None` (keep the Python): a decimal literal with a leading zero in a wide constant (`int(x, 0)` raises).
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
const LIMIT: usize = 4;
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

fn pat(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    csource::sl(t, a, b)
}
fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn access() -> String {
    format!(r"\*\s*\(\s*([A-Za-z_][\w ]*?)\s*(\*+)\s*\)\s*\(\s*([A-Za-z_]\w*)\s*\+\s*({NUM})\s*\)")
}
// groups: 1 type, 2 stars, 3 base, 4 off

fn fresh(source: &[char]) -> Option<&'static str> {
    ["k", "kv", "k2", "k3", "wide"].into_iter().find(|n| pat(&format!(r"\b{n}\b")).search(source, 0).is_none())
}

fn statement_start(clean: &[char], at: usize) -> usize {
    let at = at.min(clean.len());
    let f = |ch: char| (0..at).rev().find(|&i| clean[i] == ch).map_or(-1, |i| i as isize);
    (f(';').max(f('{')).max(f('}')) + 1) as usize
}

fn volatile(t: &[char], m: &[Option<usize>]) -> Text {
    let stars = g(t, m, 2);
    let kind = st(csource::strip(g(t, m, 1)));
    let inner = if stars.len() > 1 {
        format!("{kind} {} volatile *", st(&stars[..stars.len() - 1]))
    } else {
        format!("volatile {kind} *")
    };
    cs(&format!("*({inner}) ({} + {})", st(g(t, m, 3)), st(g(t, m, 4))))
}

type Edit = (usize, usize, Text);

fn pins(clean: &[char], stmt_start: usize, stmt_end: usize, opening: usize) -> Option<Vec<Edit>> {
    let seg = sl(clean, stmt_start, stmt_end);
    let acc = access();
    let equal: isize = (stmt_start..stmt_end.min(clean.len())).find(|&i| clean[i] == '=').map_or(-1, |i| i as isize);
    let loads: Vec<Vec<Option<usize>>> = pat(&acc)
        .find_all(seg)
        .into_iter()
        .filter(|m| !st(g(seg, m, 1)).contains("volatile"))
        .filter(|m| equal >= 0 && ((stmt_start + m[0].unwrap()) as isize) > equal)
        .collect();
    if loads.len() != 1 {
        return None;
    }
    let load = &loads[0];
    let mut edits: Vec<Edit> = vec![(stmt_start + load[0].unwrap(), stmt_start + load[1].unwrap(), volatile(seg, load))];
    let mut at = stmt_start;
    let store_re = pat(&format!(r"\s*{acc}\s*=(?!=)[^;]*;\s*$"));
    loop {
        let previous = if at > opening + 1 { statement_start(clean, at - 1) } else { at };
        if previous >= at || clean[previous - 1] != ';' {
            break;
        }
        let text = &clean[previous..at];
        let Some(store) = store_re.match_at(text, 0) else { break };
        if g(text, &store, 3) != g(seg, load, 3) || st(g(text, &store, 1)).contains("volatile") {
            break;
        }
        let star = text.iter().position(|&c| c == '*').unwrap();
        let close = text[store[9].unwrap()..].iter().position(|&c| c == ')').unwrap() + store[9].unwrap();
        edits.push((previous + star, previous + close + 1, volatile(text, &store)));
        at = previous;
    }
    if edits.len() > 1 { Some(edits) } else { None }
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut e: Vec<&Edit> = edits.iter().collect();
    e.sort_by(|a, b| b.cmp(a));
    let mut out = source.to_vec();
    for (start, end, text) in e {
        out = join(&[sl(&out, 0, *start), text, sl(&out, *end, usize::MAX)]);
    }
    out
}

/// `int(text, 0) >= 0x8000`; `None` when Python raises ValueError.
fn at_least_wide(t: &[char]) -> Option<bool> {
    let s = st(t);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        let v = h.chars().fold(0u128, |a, c| a.saturating_mul(16).saturating_add(c.to_digit(16).unwrap() as u128));
        return Some(v >= 0x8000);
    }
    if !s.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return None;
    }
    let v = s.chars().fold(0u128, |a, c| a.saturating_mul(10).saturating_add(c.to_digit(10).unwrap() as u128));
    Some(v >= 0x8000)
}

fn leading_ws(t: &[char]) -> usize {
    t.iter().take_while(|&&c| py_isspace(c)).count()
}
fn last_line(ws: &[char]) -> Text {
    match ws.iter().rposition(|&c| c == '\n') {
        Some(p) => ws[p + 1..].to_vec(),
        None => ws.to_vec(),
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let family = cs("constant_compare_temp_reuse");
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let head = rx(&[&cs(r"\b"), &super::escape(name), &cs(r"\s*\([^{};]*\)\s*\{")], 0).search(&clean[span.0..span.1], 0);
    let Some(head) = head else { return Some(vec![]) };
    let opening = span.0 + head[1].unwrap() - 1;
    let Some(local) = fresh(&source[span.0..span.1]) else { return Some(vec![]) };
    let mut out: Vec<(Text, Text)> = vec![];
    let wide_re = pat(&format!(r"\+\s*({NUM})[uU]?\s*;"));
    let test_re = pat(&format!(r"\bif\s*\(\s*([^()]*(?:\([^()]*\)[^()]*)*?)\s*(==|!=|<=|>=|<|>)\s*(-?{NUM})\s*\)"));
    let call = pat(r"\w\s*\(");
    let bad = pat(r"(?<![=!<>])=(?!=)|\+\+|--");
    let limit_w = &clean[..span.1.min(clean.len())];
    let mut pos = opening;
    while let Some(wide) = wide_re.search(limit_w, pos) {
        pos = wide[1].unwrap();
        let w1 = g(&clean, &wide, 1);
        if at_least_wide(w1)? == false {
            continue;
        }
        let stmt = statement_start(&clean, wide[0].unwrap());
        let limit_t = &clean[..stmt];
        let mut tests = vec![];
        let mut p = opening;
        while let Some(t) = test_re.search(limit_t, p) {
            p = t[1].unwrap();
            let e = g(&clean, &t, 1);
            let nosizeof: Text = st(e).replace("sizeof", "").chars().collect();
            let has_deref = e.contains(&'*') || e.windows(2).any(|w| w == ['-', '>']);
            if has_deref && call.search(&nosizeof, 0).is_none() && bad.search(e, 0).is_none() {
                tests.push(t);
            }
        }
        let Some(test) = tests.last() else { continue };
        let test_stmt = statement_start(&clean, test[0].unwrap());
        let ws_t = leading_ws(sl(source, test_stmt, usize::MAX));
        let ws_s = leading_ws(sl(source, stmt, usize::MAX));
        let indent_test = last_line(&source[test_stmt..test_stmt + ws_t]);
        let indent_stmt = last_line(&source[stmt..stmt + ws_s]);
        let line_test = test_stmt + ws_t;
        let line_stmt = stmt + ws_s;
        let (g1s, g1e) = (test[2].unwrap(), test[3].unwrap());
        let rstripped = {
            let e = &clean[g1s..g1e];
            let mut n = e.len();
            while n > 0 && py_isspace(e[n - 1]) {
                n -= 1;
            }
            n
        };
        let w_end = wide[3].unwrap();
        let bump = if w_end < source.len() && (source[w_end] == 'u' || source[w_end] == 'U') { 1 } else { 0 };
        let edits: Vec<Edit> = vec![
            (g1s, g1s + rstripped, cs(local)),
            (
                line_test,
                line_test,
                join(&[&cs(&format!("{local} = ")), csource::strip(sl(source, g1s, g1e)), &cs(";\n"), &indent_test]),
            ),
            (wide[2].unwrap(), w_end + bump, cs(local)),
            (line_stmt, line_stmt, join(&[&cs(&format!("{local} = ")), w1, &cs(";\n"), &indent_stmt])),
            (opening + 1, opening + 1, cs(&format!("\n    s32 {local};"))),
        ];
        out.push((family.clone(), apply(source, &edits)));
        if let Some(pn) = pins(&clean, stmt, wide[1].unwrap(), opening) {
            let mut all = edits.clone();
            all.extend(pn);
            out.push((family.clone(), apply(source, &all)));
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_compare_temp_reuse.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
