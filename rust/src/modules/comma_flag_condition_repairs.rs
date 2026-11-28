//! comma_flag_condition_repairs.py: m2c's result flag set inside a comma in its condition, written as the two returns it came
//! from. Complete for every argument of `variants(source, name)`. (`_terms` is the pure-Python loop; the typed kernel answers the same.)
use super::csource::{blank, find};
use super::m2cfix::split_top_level;
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{find_ch, fullmatch, grp, strip};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "comma_flag_condition";
const I: &str = r"[A-Za-z_]\w*";
const N: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)";

fn terms(text: &[char]) -> Vec<Text> {
    let (mut parts, mut depth, mut begin, mut i) = (vec![], 0i64, 0usize, 0usize);
    while i < text.len() {
        let ch = text[i];
        depth += (ch == '(' || ch == '[') as i64 - (ch == ')' || ch == ']') as i64;
        if depth == 0 && text[i..].starts_with(&['|', '|']) {
            parts.push(text[begin..i].to_vec());
            begin = i + 2;
            i += 2;
            continue;
        }
        i += 1;
    }
    parts.push(text[begin..].to_vec());
    parts
}

/// Strip, then peel parentheses that wrap the whole text.
fn unwrap_group(t: &[char]) -> Text {
    let mut inner = strip(t).to_vec();
    while inner.first() == Some(&'(') && close_paren(&inner, 0) == Some(inner.len()) {
        inner = strip(&inner[1..inner.len() - 1]).to_vec();
    }
    inner
}

fn positive(term: &[char]) -> Option<Text> {
    let term = unwrap_group(term);
    if term.starts_with(&['!', '(']) && close_paren(&term, 1) == Some(term.len()) {
        return Some(strip(&term[2..term.len() - 1]).to_vec());
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let if_rx = re_m(r"^([ \t]*)if \(");
    let region = slice(&clean, opening, end);
    let mut result = vec![];
    for hit in finditer(&if_rx, region, 0, region.len()) {
        let at = opening + hit[1].unwrap() - 1;
        let Some(cond_end) = close_paren(&clean, at) else { continue };
        let rest_rx = re(&format!(r"\s*\{{\s*({I})\s*=\s*({N})\s*;\s*\}}\s*return\s+\1\s*;"));
        let Some(rest) = (if cond_end > clean.len() { None } else { rest_rx.match_at(&clean, cond_end) }) else { continue };
        let (var, c0) = (grp(&clean, &rest, 1).unwrap().to_vec(), grp(&clean, &rest, 2).unwrap().to_vec());
        let vs: String = var.iter().collect();
        let (mut positives, mut c1): (Vec<Text>, Option<Text>) = (vec![], None);
        let mut broke = false;
        for term in terms(slice(source, at + 1, cond_end - 1)) {
            let inner = unwrap_group(&term);
            let parts = split_top_level(&inner);
            let mut term = term;
            if parts.len() == 2 {
                let assign = format!(r"\s*{vs}\s*=\s*{N}\s*");
                if fullmatch(&[&cs(&assign)], 0, &parts[0]).is_some() {
                    let eq = parts[0].iter().position(|&c| c == '=').unwrap();
                    let after: Text = parts[0][eq + 1..].iter().copied().take_while(|&c| c != '=').collect();
                    c1 = Some(strip(&after).to_vec());
                    term = parts[1].clone();
                }
            }
            match positive(&term) {
                Some(p) => positives.push(p),
                None => {
                    broke = true;
                    break;
                }
            }
        }
        if broke {
            continue;
        }
        let joined_pos: Text = positives.join(&' ');
        let Some(c1) = c1 else { continue };
        if re(&format!(r"\b{vs}\b")).search(&joined_pos, 0).is_some() {
            continue;
        }
        let ind = grp(region, &hit, 1).unwrap();
        let mut rep = cs("if (");
        for (n, p) in positives.iter().enumerate() {
            if n > 0 {
                rep.extend(cs(" && "));
            }
            rep.push('(');
            rep.extend_from_slice(p);
            rep.push(')');
        }
        rep.extend(cs(") {\n"));
        rep.extend_from_slice(ind);
        rep.extend(cs("    return "));
        rep.extend_from_slice(&c1);
        rep.extend(cs(";\n"));
        rep.extend_from_slice(ind);
        rep.extend(cs("}\n"));
        rep.extend_from_slice(ind);
        rep.extend(cs("return "));
        rep.extend_from_slice(&c0);
        rep.push(';');
        let cut = (opening + hit[2].unwrap() + ind.len()).min(source.len());
        let mut text = source[..cut].to_vec();
        text.extend(rep);
        text.extend_from_slice(slice_from(source, rest[1].unwrap()));
        let tail = slice_from(&text, opening).to_vec();
        let decl_rx = re_m(&format!(r"^[ \t]*[\w ]+?\s+{vs}\s*;[ \t]*\n"));
        if let Some(decl) = decl_rx.search(&tail, 0) {
            let cleaned = blank(&text);
            if re(&format!(r"\b{vs}\b")).find_all(slice_from(&cleaned, opening)).len() == 1 {
                let mut t = text[..opening + decl[0].unwrap()].to_vec();
                t.extend_from_slice(slice_from(&text, opening + decl[1].unwrap()));
                text = t;
            }
        }
        result.push((cs(FAMILY), text));
    }
    result.truncate(2);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "comma_flag_condition_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
