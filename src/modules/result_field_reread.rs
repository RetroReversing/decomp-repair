//! result_field_reread.py: a call's result kept in a local only to store it in a field and pass it on, written through
//! the field. Complete for every argument except one `scan` kernel hand-back (`brace_pairs` outside the text), which
//! answers `ni`.
use super::arm_block_support::{brace_pairs, local_declaration, mentions, statements};
use super::cs;
use super::escape;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, slice, slice_from, Edit};
use super::wave3_m_util::{fullmatch, grp};

type Text = Vec<char>;
const IDENT: &str = r"[A-Za-z_]\w*";
const FAMILY: &str = "result_field_reread";

fn strip(t: &[char]) -> &[char] { super::csource::strip(t) }
fn has(p: &str, t: &[char]) -> bool { re(p).search(t, 0).is_some() }
fn isupper(t: &[char]) -> bool { t.iter().any(|c| c.is_uppercase()) && !t.iter().any(|c| c.is_lowercase()) }

/// `_plain_lvalue(text)`.
fn plain_lvalue(text: &[char]) -> bool {
    if has(r"\+\+|--|[^=!<>]=[^=]", text) { return false }
    let calls = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let all_macros = calls.find_all(text).iter().all(|m| {
        let n = grp(text, m, 1).unwrap();
        n == cs("sizeof").as_slice() || isupper(n) || n == cs("F").as_slice()
    });
    all_macros && super::wave3_m_util::fullmatch(&[&cs(IDENT)], 0, strip(text)).is_none()
}

struct Span {
    a: (usize, usize),
    b: (usize, usize),
    c: (usize, usize),
    first_var: Text,
    first_call: Text,
    lvalue: Text,
    third_var: Text,
}

/// `variants(source, name)`: `[(FAMILY, text)]`; `None` when `scan` hands `brace_pairs` back (the Python answers).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize)? { Some(p) => p, None => return Some(vec![]) };
    if pairs.is_empty() { return Some(vec![]) }
    let mut pairs = pairs;
    pairs.sort();
    let first_re = format!(r"({IDENT})\s*=(?!=)\s*({IDENT}\s*\([^;{{}}]*\))\s*;");
    let second_re = format!(r"([^;{{}}=]+?)\s*=(?!=)\s*({IDENT})\s*;");
    let third_re = format!(r"({IDENT})\s*\(\s*({IDENT})\s*([,)][^;{{}}]*)\)\s*;");
    let mut spans: Vec<Span> = vec![];
    for (block_open, block_close) in pairs {
        let units = statements(clean, block_open as isize + 1, block_close as isize)?;
        if units.len() < 3 { continue }
        for index in 0..units.len() - 2 {
            let (a, b, c) = (units[index], units[index + 1], units[index + 2]);
            let ta = strip(slice(clean, a.0, a.1));
            let tb = strip(slice(clean, b.0, b.1));
            let tc = strip(slice(clean, c.0, c.1));
            let (Some(first), Some(second), Some(third)) =
                (fullmatch(&[&cs(&first_re)], 0, ta), fullmatch(&[&cs(&second_re)], 0, tb), fullmatch(&[&cs(&third_re)], 0, tc)) else { continue };
            let var = grp(ta, &first, 1).unwrap();
            let second_var = grp(tb, &second, 2).unwrap();
            let third_var = grp(tc, &third, 2).unwrap();
            if second_var != var || third_var != var || local_declaration(clean, part.opening, var).is_none() { continue }
            let lvalue = grp(tb, &second, 1).unwrap();
            let call = grp(ta, &first, 2).unwrap();
            let esc: String = escape(var).iter().collect();
            if !mentions(lvalue, var).is_empty() || !mentions(call, var).is_empty() || !plain_lvalue(lvalue)
                || has(&format!(r"(?&)\s*{esc}\b"), slice(clean, part.opening, part.end))
            { continue }
            let later = slice(clean, c.1, part.end);
            let nxt = mentions(later, var);
            if let Some(&at) = nxt.first() {
                if re(&format!(r"{esc}\s*=(?!=)")).match_at(slice_from(later, at), 0).is_none() { continue }
            }
            spans.push(Span { a, b, c, first_var: var.to_vec(), first_call: call.to_vec(), lvalue: lvalue.to_vec(), third_var: third_var.to_vec() });
        }
    }
    let edits_for = |sp: &Span| -> Vec<Edit> {
        let lvalue = strip(&sp.lvalue).to_vec();
        let text_a = slice(clean, sp.a.0, sp.a.1);
        let off = |t: &[char], needle: &[char]| (0..=t.len().saturating_sub(needle.len())).find(|&i| t[i..].starts_with(needle)).unwrap();
        let start_a = sp.a.0 + off(text_a, &sp.first_var);
        let semi = text_a.iter().rposition(|&ch| ch == ';').unwrap();
        let mut rep = lvalue.clone();
        rep.extend(cs(" = "));
        rep.extend_from_slice(&sp.first_call);
        rep.push(';');
        let mut edits: Vec<Edit> = vec![(start_a, sp.a.0 + semi + 1, rep)];
        let line_b = clean[..sp.b.0].iter().rposition(|&ch| ch == '\n').map_or(0, |i| i + 1);
        let end_b = clean[sp.b.1..].iter().position(|&ch| ch == '\n').map_or(0, |i| sp.b.1 + i + 1);
        let lo = if strip(slice(clean, line_b, sp.b.0)).is_empty() { line_b } else { sp.b.0 };
        let hi = if strip(slice(clean, sp.b.1, end_b)).is_empty() { end_b } else { sp.b.1 };
        edits.push((lo, hi, vec![]));
        let text_c = slice(clean, sp.c.0, sp.c.1);
        let paren = text_c.iter().position(|&ch| ch == '(').unwrap();
        let rest = &text_c[paren + 1..];
        let lead = rest.len() - super::pattern_repairs::lstrip(rest).len();
        let at = sp.c.0 + paren + 1 + lead;
        edits.push((at, at + sp.third_var.len(), lvalue));
        edits
    };
    let mut out: Vec<(Text, Text)> = vec![];
    for sp in &spans {
        let text = edit(source, &edits_for(sp));
        let item = (cs(FAMILY), text.clone());
        if text != source && !out.contains(&item) { out.push(item) }
    }
    if spans.len() > 1 {
        let all: Vec<Edit> = spans.iter().flat_map(|sp| edits_for(sp)).collect();
        let text = edit(source, &all);
        let item = (cs(FAMILY), text.clone());
        if text != source && !out.contains(&item) { out.push(item) }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "result_field_reread.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, x)| tuple(&[s(f), s(x)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
