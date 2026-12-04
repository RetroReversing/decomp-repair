//! guard_retest_join.py: a pointer the target tests twice (`if (p != NULL || late) { if (p != NULL) {..} .. }`).
//! `negate` is `pattern_repairs.negate`; where it answers None the f-string writes `None`, as here.
use super::csource::{blank, find, strip};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, negate, re, re_m, slice, slice_from};
use super::cs;
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Hit = Vec<Option<usize>>;

pub const COPY: &str = "guard_retest_copy";
pub const JOIN: &str = "skip_body_join_retest";
pub const EMPTY: &str = "empty_counter_for";
const LIMIT: usize = 4;

fn pat(p: &str) -> String {
    p.replace("@I", IDENT).replace("@N", "(?:NULL|0)")
}
fn rp(p: &str) -> Regex {
    re(&pat(p))
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn g<'a>(t: &'a [char], m: &Hit, k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn gs(m: &Hit, k: usize) -> (usize, usize) {
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}
/// `pattern.search(text, pos, endpos)`.
fn search_in(r: &Regex, t: &[char], pos: usize, endpos: usize) -> Option<Hit> {
    let t = &t[..endpos.min(t.len())];
    if pos > t.len() {
        return None;
    }
    r.search(t, pos)
}
fn count_goto(label: &str, t: &[char]) -> usize {
    re(&format!(r"\bgoto\s+{label}\b")).find_all(t).len()
}

fn call_rx() -> Regex {
    rp(r"(?<![\w.>])(@I)\s*=\s*@I\s*\([^;{}]*\)\s*;")
}
fn loop_rx() -> Regex {
    rp(r"(?<![\w.>])(@I)\s*=\s*0\s*;\s*(?P=v)\s*(?:\+\+|\+=\s*1)\s*;\s*(?:while\s*\(\s*(?P=v)\s*<\s*(\w+)\s*\)\s*\{\s*(?P=v)\s*(?:\+\+|\+=\s*1)\s*;\s*\}|(@I)\s*:\s*;?\s*if\s*\(\s*(?P=v)\s*<\s*(\w+)\s*\)\s*\{\s*(?P=v)\s*(?:\+\+|\+=\s*1)\s*;\s*goto\s+(?P=label)\s*;\s*\})")
}

fn loop_rx_named() -> Regex {
    rp(r"(?<![\w.>])(?P<v>@I)\s*=\s*0\s*;\s*(?P=v)\s*(?:\+\+|\+=\s*1)\s*;\s*(?:while\s*\(\s*(?P=v)\s*<\s*(?P<a>\w+)\s*\)\s*\{\s*(?P=v)\s*(?:\+\+|\+=\s*1)\s*;\s*\}|(?P<label>@I)\s*:\s*;?\s*if\s*\(\s*(?P=v)\s*<\s*(?P<b>\w+)\s*\)\s*\{\s*(?P=v)\s*(?:\+\+|\+=\s*1)\s*;\s*goto\s+(?P=label)\s*;\s*\})")
}

fn entry_rx() -> Regex {
    rp(r"\bif\s*\(\s*(?P<ptr>@I)(?:\s*!=\s*@N)?\s*\)\s*\{\s*goto\s+(?P<found>@I)\s*;\s*\}\s*if\s*\((?P<cond>[^{};]*)\)\s*\{\s*goto\s+(?P<tail>@I)\s*;\s*\}\s*(?P<v>@I)\s*=\s*0\s*;\s*goto\s+(?P<join>@I)\s*;\s*(?P=found)\s*:[ \t]*;?")
}

fn body_of(source: &[char], name: &[char]) -> Option<(Text, usize, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    Some((clean, opening, span.1))
}

fn indent(source: &[char], at: usize) -> Text {
    let at = at.min(source.len());
    let from = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    source[from..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()
}

fn collapse_ws(t: &[char]) -> Text {
    let mut out = vec![];
    let mut in_ws = false;
    for &c in strip(t) {
        if py_isspace(c) {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

/// `_with_copy(source, name, var, retest)`: `retest` finds the retest's pointer as group 1.
fn with_copy(source: &[char], name: &[char], var: &[char], retest: &Regex) -> Option<Text> {
    let (clean, opening, stop) = body_of(source, name)?;
    let var_s = st(var);
    let declared = search_in(&re_m(&format!(r"^[ \t]*([A-Za-z_][\w \t]*?\*)[ \t]*{var_s}[ \t]*;[ \t]*\n")), &clean, opening, stop);
    let call = finditer(&call_rx(), &clean, opening, stop).into_iter().find(|c| g(&clean, c, 1) == var);
    let copy = format!("{var_s}_copy");
    let (Some(declared), Some(call)) = (declared, call) else { return None };
    if re(&format!(r"\b{copy}\b")).search(&clean, 0).is_some() {
        return None;
    }
    let again = search_in(retest, &clean, call[1].unwrap(), stop)?;
    let kind = collapse_ws(g(&clean, &declared, 1));
    let p = gs(&again, 1);
    let mut text = source[..p.0].to_vec();
    text.extend(cs(&copy));
    text.extend_from_slice(&source[p.1..]);
    let ce = call[1].unwrap();
    let mut t2 = slice(&text, 0, ce).to_vec();
    t2.push('\n');
    t2.extend(indent(source, call[0].unwrap()));
    t2.extend(cs(&format!("{copy} = {var_s};")));
    t2.extend_from_slice(slice_from(&text, ce));
    let de = declared[1].unwrap();
    let mut t3 = slice(&t2, 0, de).to_vec();
    t3.extend(indent(source, declared[0].unwrap()));
    t3.extend(kind);
    t3.extend(cs(&format!("{copy};\n")));
    t3.extend_from_slice(slice_from(&t2, de));
    Some(t3)
}

fn copy_children(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((clean, opening, stop)) = body_of(source, name) else { return vec![] };
    let mut out = vec![];
    for call in finditer(&call_rx(), &clean, opening, stop) {
        let var = g(&clean, &call, 1).to_vec();
        let v = st(&var);
        let outer = search_in(&rp(&format!(r"\bif\s*\(\s*{v}(?:\s*!=\s*@N)?\s*\|\|")), &clean, call[1].unwrap(), stop);
        let Some(outer) = outer else { continue };
        let oe = outer[1].unwrap();
        let Some(brace) = (oe..stop.min(clean.len())).find(|&i| clean[i] == '{') else { continue };
        let Some(end) = close(&clean, brace, '{', '}') else { continue };
        if end == 0 {
            continue;
        }
        let retest_src = format!(r"\bif\s*\(\s*({v})(?:\s*!=\s*@N)?\s*\)\s*\{{");
        if search_in(&rp(&retest_src), &clean, brace, end).is_none() {
            continue;
        }
        let combined = rp(&format!(r"\|\|(?s:.)*?\{{(?s:.)*?{retest_src}"));
        if let Some(child) = with_copy(source, name, &var, &combined) {
            out.push(child);
        }
    }
    out
}

fn loop_children(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((clean, opening, stop)) = body_of(source, name) else { return vec![] };
    let rx = loop_rx_named();
    let mut out = vec![];
    for m in finditer(&rx, &clean, opening, stop) {
        // groups by appearance: v=1, a=2, label=3, b=4
        if m[6].is_some() && count_goto(&st(g(&clean, &m, 3)), &clean) != 1 {
            continue;
        }
        let v = st(g(&clean, &m, 1));
        let bound = if m[4].is_some() { st(g(&clean, &m, 2)) } else { st(g(&clean, &m, 4)) };
        let pad = st(&indent(source, m[0].unwrap()));
        let mut text = source[..m[0].unwrap()].to_vec();
        text.extend(cs(&format!("for ({v} = 0; {v} < {bound}; {v}++) {{\n{pad}}}")));
        text.extend_from_slice(&source[m[1].unwrap()..]);
        out.push(text);
    }
    let _ = loop_rx;
    out
}

fn strip_nl(t: &[char]) -> &[char] {
    let mut a = 0;
    let mut b = t.len();
    while a < b && t[a] == '\n' {
        a += 1;
    }
    while b > a && t[b - 1] == '\n' {
        b -= 1;
    }
    &t[a..b]
}

fn deeper(text: &[char], steps: usize) -> Text {
    let lines: Vec<&[char]> = text.split(|&c| c == '\n').collect();
    let mut out = vec![];
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if !strip(line).is_empty() {
            out.extend(std::iter::repeat_n(' ', 4 * steps));
            out.extend_from_slice(line);
        }
    }
    out
}

fn count_ch(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}

fn join_children(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((clean, opening, stop)) = body_of(source, name) else { return vec![] };
    let Some(entry) = search_in(&entry_rx(), &clean, opening, stop) else { return vec![] };
    // groups: ptr=1 found=2 cond=3 tail=4 v=5 join=6
    let (ptr, found, cond_span, tail, v, join) = (g(&clean, &entry, 1), st(g(&clean, &entry, 2)), gs(&entry, 3), st(g(&clean, &entry, 4)), st(g(&clean, &entry, 5)), st(g(&clean, &entry, 6)));
    let Some(second) = search_in(&rp(&format!(r"(?<![\w.>]){v}\s*=\s*0\s*;\s*{join}\s*:[ \t]*;?")), &clean, entry[1].unwrap(), stop) else { return vec![] };
    let Some(leave) = search_in(&rp(&format!(r"(?:goto\s+(@I)|return)\s*;\s*{tail}\s*:[ \t]*;?")), &clean, second[1].unwrap(), stop) else { return vec![] };
    let end_label = if leave[2].is_some() { Some(st(g(&clean, &leave, 1))) } else { None };
    let finish = match &end_label {
        Some(e) => format!(r"{e}\s*:\s*;?\s*(?:return\s*;\s*)?\}}"),
        None => r"(?:return\s*;\s*)?\}".to_string(),
    };
    let Some(last) = search_in(&re(&finish), &clean, leave[1].unwrap(), stop) else { return vec![] };
    if !strip(slice(&clean, last[1].unwrap(), stop)).is_empty() {
        return vec![];
    }
    let mut labels = vec![found, join.clone(), tail];
    labels.extend(end_label);
    let region = slice(&clean, opening, stop);
    if labels.iter().any(|l| count_goto(l, region) != 1) {
        return vec![];
    }
    let parts = [
        slice(source, entry[1].unwrap(), second[0].unwrap()),
        slice(source, second[1].unwrap(), leave[0].unwrap()),
        slice(source, leave[1].unwrap(), last[0].unwrap()),
    ];
    let tidy: Vec<Text> = parts.iter().map(|p| super::pattern_repairs::rstrip(strip_nl(p)).to_vec()).collect();
    let (body, rest, other) = (&tidy[0], &tidy[1], &tidy[2]);
    if parts.iter().any(|p| {
        let b = blank(p);
        count_ch(&b, '{') != count_ch(&b, '}')
    }) || re_m(r"^\s*\w+\s*:").search(&blank(body), 0).is_some()
    {
        return vec![];
    }
    let cond = strip(&source[cond_span.0..cond_span.1]).to_vec();
    let mut pad = indent(source, entry[0].unwrap());
    if pad.is_empty() {
        pad = cs("    ");
    }
    let pad = st(&pad);
    let neg = negate(&cond).map_or("None".to_string(), |t| st(&t));
    let ptr = st(ptr);
    let mut block = cs(&format!("if ({ptr} != NULL || {neg}) {{\n{pad}    if ({ptr} != NULL) {{\n"));
    block.extend(deeper(body, 2));
    block.extend(cs(&format!("\n{pad}    }}\n{pad}    {v} = 0;\n")));
    block.extend(deeper(rest, 1));
    block.extend(cs(&format!("\n{pad}}} else {{\n")));
    block.extend(deeper(other, 1));
    block.extend(cs(&format!("\n{pad}}}\n")));
    let mut plain = source[..entry[0].unwrap()].to_vec();
    plain.extend(block);
    plain.extend_from_slice(slice_from(source, last[1].unwrap() - 1));
    let mut out = vec![];
    for copied in copy_children(&plain, name) {
        if let Some(l) = loop_children(&copied, name).into_iter().next() {
            out.push(l);
        }
        out.push(copied);
    }
    out.push(plain);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out = vec![];
    out.extend(join_children(source, name).into_iter().take(LIMIT).map(|c| (cs(JOIN), c)));
    out.extend(copy_children(source, name).into_iter().take(LIMIT).map(|c| (cs(COPY), c)));
    out.extend(loop_children(source, name).into_iter().take(LIMIT).map(|c| (cs(EMPTY), c)));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_retest_join.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
