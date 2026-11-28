//! tv_type_switch.py: `if (osTvType) A else B` rewritten as the game's `switch` over the three TV types.
//! `variants(source, name, header='')` is complete for every argument (`header` is unused by the Python too).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, close_paren, finditer, group, lstrip, re, rstrip, slice, slice_from, span};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "tv_type_switch";
const MAX_CHILDREN: usize = 4;
type Text = Vec<char>;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

fn find_from(t: &[char], c: char, from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i] == c)
}

/// `_block(clean, at)`: (start of the statement list, end of it, end of the whole arm), `None` when it is no clean arm.
fn block(clean: &[char], at: usize) -> Option<(usize, usize, usize)> {
    let tail = slice_from(clean, at);
    if let Some(m) = re(r"\s*\{").match_at(tail, 0) {
        let open_at = at + m[1].unwrap() - 1;
        let shut = close(clean, open_at, '{', '}')?;
        return Some((open_at + 1, shut - 1, shut));
    }
    let semi = find_from(clean, ';', at)?;
    if slice(clean, at, semi).contains(&'{') || re(r"\s*(?:if|while|for|do|switch)\b").match_at(tail, 0).is_some() {
        return None;
    }
    Some((at, semi + 1, semi + 1))
}

/// `_statements(text)`: the `;`-ended statements of a straight run of code, `None` if it holds anything else.
fn statements(text: &[char]) -> Option<Vec<Text>> {
    if text.contains(&'{') || text.contains(&'}') {
        return None;
    }
    let parts: Vec<&[char]> = text.split(|&c| c == ';').collect();
    if !strip(parts[parts.len() - 1]).is_empty() {
        return None;
    }
    let mut out = vec![];
    for p in &parts[..parts.len() - 1] {
        let mut s = strip(p).to_vec();
        s.push(';');
        if s != [';'] {
            out.push(s);
        }
    }
    Some(out)
}

fn squeeze(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn switch(pad: &[char], common: &[Text], pal: &[Text], others: &[Text]) -> Text {
    let mut inner = pad.to_vec();
    inner.extend(cs("  "));
    let mut out: Text = vec![];
    if !common.is_empty() {
        for (i, s) in common.iter().enumerate() {
            if i > 0 {
                out.push('\n');
                out.extend_from_slice(pad);
            }
            out.extend(s);
        }
        out.push('\n');
        out.extend_from_slice(pad);
    }
    out.extend(cs("switch (osTvType) {\n"));
    out.extend_from_slice(pad);
    out.extend(cs("case 0:\n"));
    for s in pal {
        out.extend(&inner);
        out.extend(s);
        out.push('\n');
    }
    out.extend(&inner);
    out.extend(cs("break;\n"));
    out.extend_from_slice(pad);
    out.extend(cs("case 1:\n"));
    out.extend_from_slice(pad);
    out.extend(cs("case 2:\n"));
    for s in others {
        out.extend(&inner);
        out.extend(s);
        out.push('\n');
    }
    out.extend(&inner);
    out.extend(cs("break;\n"));
    out.extend_from_slice(pad);
    out.push('}');
    out
}

pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let if_rx = re(r"\bif\s*\(");
    let test_rx = re(r"\s*(?P<neg>!\s*)?osTvType\s*(?:(?P<op>[!=]=)\s*0\s*)?\Z");
    let (g_neg, g_op) = (test_rx.names["neg"], test_rx.names["op"]);
    let forbidden = re(r"\b(?:break|continue|case|default|switch)\b");
    let else_rx = re(r"\s*else\b");
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&if_rx, clean, part.opening + 1, part.end) {
        let cond_open = hit[1].unwrap() - 1;
        let Some(cond_end) = close_paren(clean, cond_open) else { continue };
        let Some(test) = test_rx.match_at(slice(clean, cond_open + 1, cond_end.saturating_sub(1)), 0) else { continue };
        let Some(then) = block(clean, cond_end) else { continue };
        let rest = else_rx.match_at(slice_from(clean, then.2), 0);
        let other = match &rest {
            Some(r) => block(clean, then.2 + r[1].unwrap()),
            None => None,
        };
        if rest.is_some() && other.is_none() {
            continue;
        }
        let end = other.map_or(then.2, |o| o.2);
        if forbidden.search(slice(clean, cond_end, end), 0).is_some() {
            continue;
        }
        let Some(a) = statements(slice(source, then.0, then.1)) else { continue };
        let b = match other {
            Some(o) => match statements(slice(source, o.0, o.1)) {
                Some(b) => b,
                None => continue,
            },
            None => vec![],
        };
        let neg = test[2 * g_neg].is_some();
        let eq = test[2 * g_op].is_some() && group(slice(clean, cond_open + 1, cond_end - 1), &test, g_op) == ['=', '='];
        let zero_means_then = neg != eq;
        let (whole_pal, whole_others) = if zero_means_then { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) };
        let (mut pal, mut others) = (whole_pal.clone(), whole_others.clone());
        let mut common: Vec<Text> = vec![];
        while !pal.is_empty() && !others.is_empty() && squeeze(&pal[0]) == squeeze(&others[0]) {
            common.push(pal.remove(0));
            others.remove(0);
        }
        let line = source[..span(&hit, 0).0.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let pad: Text = slice_from(source, line).iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        for text in [switch(&pad, &common, &pal, &others), switch(&pad, &[], &whole_pal, &whole_others)] {
            let child = edit(source, &[(span(&hit, 0).0, end, text)]);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out.truncate(MAX_CHILDREN);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tv_type_switch.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
