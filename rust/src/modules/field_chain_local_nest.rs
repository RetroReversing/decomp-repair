//! field_chain_local_nest.py: a flag word read into a local, then re-read in an `&&` chain of bit tests: the chain on the local, as nested `if`s.
//! Complete for every argument (no keep-Python domain).
use super::integer_repair_support::view;
use super::pattern_repairs::{close, close_paren, finditer, slice, slice_from};
use super::wave10_p_util::*;
use super::wave3_m_util::{strip, sub};
use super::escape;
use crate::pyre::{DOTALL, MULTILINE};

const FAMILY: &str = "field_chain_local_nest";
const LIMIT: usize = 4;

fn field_pattern(base: &str, off: &str) -> String {
    format!(r"\*\s*\(\s*\(\s*(?:s32|u32|int)\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*{base}\s*\)\s*\+\s*{off}\s*\)\s*\)")
}

/// `_terms(cond)`: the top-level `&&` pieces, `None` when there is no cut.
fn terms_of(cond: &[char]) -> Option<Vec<Text>> {
    let cuts = crate::scan::and_cuts(cond);
    if cuts.is_empty() {
        return None;
    }
    let (mut pieces, mut start) = (vec![], 0);
    for cut in cuts {
        pieces.push(strip(slice(cond, start, cut)).to_vec());
        start = cut + 2;
    }
    pieces.push(strip(slice_from(cond, start)).to_vec());
    Some(pieces)
}

/// `_strip(text)`: stripped, with whole parentheses taken off.
fn strip_parens(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && close_paren(&text, 0) == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

fn flat(cond: &[char]) -> Option<Vec<Text>> {
    let terms = terms_of(&strip_parens(cond))?;
    let mut out = vec![];
    for term in terms {
        match flat(&term) {
            Some(f) if !f.is_empty() => out.extend(f),
            _ => out.push(term),
        }
    }
    Some(out)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let mut out = vec![];
    let reads = rxf(
        r"^[ \t]*(?P<t>@ID@)\s*=\s*(?P<f>\*\s*\(\s*\(\s*(?:s32|u32|int)\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*(?P<base>@ID@)\s*\)\s*\+\s*(?P<off>0[xX][0-9a-fA-F]+|\d+)\s*\)\s*\))\s*;",
        MULTILINE,
    );
    let guard_rx = rxf(r"\bif\s*\(", 0);
    let arm_rx = rxf(r"\s*\{", 0);
    let else_rx = rxf(r"\s*else\b", 0);
    let call_between = rxf(r"\b[A-Za-z_]\w*\s*\(\s*[^)]*\)\s*;", 0);
    for found in finditer(&reads, clean, lo, hi) {
        let local = gn(clean, &found, &reads, "t");
        let base = gn(clean, &found, &reads, "base");
        let off = gn(clean, &found, &reads, "off");
        let fend = found[1].unwrap();
        let field_p = field_pattern(&st(&escape(&base)), &st(&escape(&off)));
        let field = rxf(&field_p, 0);
        let Some(guard) = guard_rx.search(&clean[..hi.min(clean.len())], fend) else { continue };
        let (gs, ge) = (guard[0].unwrap(), guard[1].unwrap());
        let between = slice(clean, fend, gs);
        let lname = st(&local);
        if rxf(&format!(r"\b{lname}\s*=(?!=)"), 0).search(between, 0).is_some()
            || call_between.search(between, 0).is_some()
            || rxf(&format!(r"{field_p}\s*=(?!=)"), 0).search(between, 0).is_some()
        {
            continue;
        }
        let cond_end = close_paren(clean, ge - 1);
        let terms = cond_end.and_then(|ce| flat(slice(source, ge, ce - 1)));
        let Some(terms) = terms else { continue };
        if terms.is_empty() || terms.len() > 3 {
            continue;
        }
        let cond_end = cond_end.unwrap();
        let Some(arm) = arm_rx.match_at(clean, cond_end) else { continue };
        let a = arm[1].unwrap() - 1;
        let Some(b) = close(clean, a, '{', '}') else { continue };
        if else_rx.match_at(clean, b).is_some() {
            continue;
        }
        let word = rxf(&format!(r"\b{lname}\b"), 0);
        let new_terms: Vec<Text> = terms.iter().map(|t| sub(&field, &local, &strip_parens(t), 0)).collect();
        if !new_terms.iter().all(|t| word.search(t, 0).is_some()) {
            continue;
        }
        let body = slice(source, a + 1, b - 1);
        let target_rx = rxf(&format!(r"\s*({field_p})\s*=(?!=)(.*)$"), DOTALL);
        let set_rx = rxf(&format!(r"{field_p}\s*=(?!=)"), 0);
        let fix_rx = rxf(&format!(r"=\s*\(s32\)\s*\(\s*\({}\)", st(&escape(&local))), 0);
        let mut written = false;
        let mut fixed: Vec<Text> = vec![];
        for statement in body.split(|&c| c == ';') {
            let mut statement = statement.to_vec();
            let target = target_rx.match_at(&statement, 0);
            match target {
                Some(t) if !written => {
                    let (e1, g2s, g2e) = (t[3].unwrap(), t[4].unwrap(), t[5].unwrap());
                    let tail = sub(&field, &local, &statement[g2s..g2e], 0);
                    statement = [&statement[..e1], &tx(" =")[..], &tail[..]].concat();
                    statement = sub(&fix_rx, &[&tx("= (")[..], &local[..]].concat(), &statement, 0);
                    written = true;
                }
                _ => {
                    if set_rx.search(&statement, 0).is_some() {
                        written = true;
                    }
                }
            }
            fixed.push(statement);
        }
        let body: Text = fixed.join(&';');
        let indent = indent_at(source, line_start(source, gs));
        let ind = st(&indent);
        let mut text = String::new();
        for (depth, term) in new_terms.iter().enumerate() {
            let pad = format!("{ind}{}", "  ".repeat(depth));
            text += &format!("{}if ({})\n{pad}{{\n", if depth == 0 { String::new() } else { pad.clone() }, st(term));
        }
        let inner = format!("{ind}{}", "  ".repeat(new_terms.len()));
        let nl = format!("\n{}", "  ".repeat(new_terms.len() - 1));
        text += &format!("{inner}{}\n", st(strip(&body)).replace('\n', &nl));
        for depth in (0..new_terms.len()).rev() {
            text += &format!("{ind}{}}}{}", "  ".repeat(depth), if depth > 0 { "\n" } else { "" });
        }
        out.push((FAMILY.to_string(), [slice(source, 0, gs), &tx(&text)[..], slice_from(source, b)].concat()));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_chain_local_nest.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, x)| tuple(&[s(&super::cs(f)), s(x)])))
        }
        _ => None,
    }
}
