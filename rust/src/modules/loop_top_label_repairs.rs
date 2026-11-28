//! loop_top_label_repairs.py: a `while` loop whose first load is one its own test already made, given a label so cse reloads it.
//! Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, re, slice};
use super::wave3_m_util::{find_sub, find_ch, grp, span};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "loop_top_label";
const IDENT: &str = r"[A-Za-z_]\w*";

/// `re.sub(r'\s+', '', text)`.
fn norm(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let first_re = re(&format!(r"\s*(?P<lhs>{IDENT})\s*=(?!=)\s*(?P<rhs>[^;{{}}]+);"));
    let labelled = re(&format!(r"\s*{IDENT}\s*:(?!:)"));
    let brace_re = re(r"\s*\{");
    let sub: Text = slice(&clean, opening, end).to_vec();
    let mut result: Vec<(Text, Text)> = vec![];
    for loop_ in re(r"\bwhile\s*\(").find_all(&sub) {
        let (_, le) = span(&loop_, 0);
        let paren = opening + le - 1;
        let Some(after) = close_paren(&clean, paren) else { continue };
        let rest: Text = slice(&clean, after, end).to_vec();
        let Some(brace) = brace_re.match_at(&rest, 0) else { continue };
        let body = after + brace[1].unwrap();
        let Some(first) = first_re.match_at(&clean, body) else { continue };
        if labelled.match_at(&clean, body).is_some() {
            continue;
        }
        let rhs = norm(grp(&clean, &first, 2).unwrap());
        if re(r"\*|\[|->").search(&rhs, 0).is_none() || find_sub(&norm(slice(&clean, paren + 1, after - 1)), &rhs, 0).is_none() {
            continue;
        }
        let label = format!("__repair_loop_top_{}", result.len());
        let (fs, fe) = span(&first, 0);
        let lead = clean[fs..fe].iter().take_while(|&&c| py_isspace(c)).count();
        let start = body + lead;
        let mut text: Text = source[..start].to_vec();
        text.extend(cs(&format!("{label}: ")));
        text.extend_from_slice(&source[start..]);
        result.push((cs(FAMILY), text));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_top_label_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
