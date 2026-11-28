//! switch_default_if_repairs.py: m2c's `default:` label inside a case arm's `if`, written as the returns it came from.
//! `variants(source, name)` agrees with the Python for every argument (no `None`).
use super::csource::{blank, find, grp, strip};
use super::pattern_repairs::{close, close_paren, finditer, negate, re, re_m, span};
use super::wave5_l_util::Text;
use super::cs;

const FAMILY: &str = "switch_default_in_if";
const IDENT: &str = r"[A-Za-z_]\w*";

fn lstrip_len(t: &[char]) -> usize {
    t.iter().take_while(|&&c| crate::scan::py_isspace(c)).count()
}

/// `_inverse(condition)`.
fn inverse(condition: &[char]) -> Text {
    let condition = strip(condition);
    if let Some(m) = re(r"!\s*\((.*)\)\Z").match_at(condition, 0) {
        let at = condition.iter().position(|&c| c == '(').unwrap();
        if close_paren(condition, at) == Some(condition.len()) {
            return strip(grp(condition, &m, 1).unwrap()).to_vec();
        }
    }
    match negate(condition) {
        Some(n) if !n.is_empty() => n,
        _ => {
            let mut out = cs("!(");
            out.extend_from_slice(condition);
            out.push(')');
            out
        }
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 {
        return vec![];
    }
    let value = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uU]?|[A-Za-z_]\w*";
    let shape = re(&format!(
        r"([ \t]*)({IDENT})\s*=\s*({value})\s*;[ \t]*\n[ \t]*if\s*\((.*)\)\s*\{{[ \t]*\n[ \t]*default\s*:[ \t]*\n[ \t]*(?P=var)\s*=\s*({value})\s*;[ \t]*\n[ \t]*\}}[ \t]*\n[ \t]*break\s*;[ \t]*\n([ \t]*\}}[ \t]*\n)[ \t]*return\s+(?P=var)\s*;"
    ).replace("(?P=var)", r"\2"));
    let mut result = vec![];
    for hit in finditer(&shape, &clean, opening, end) {
        let var = grp(&clean, &hit, 2).unwrap();
        let v: String = var.iter().collect();
        let mentions = re(&format!(r"(?<![\w.>]){v}\b")).find_all(&clean[opening..end]).len();
        if mentions != 4 {
            continue;
        }
        let indent = grp(&clean, &hit, 1).unwrap();
        let closing = grp(&clean, &hit, 6).unwrap();
        let outer = &closing[..lstrip_len(closing)];
        let (cs_, ce) = span(&hit, 4);
        let raw = &source[cs_..ce];
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let (xs, xe) = span(&hit, 6);
        let mut text: Text = source[..hs].to_vec();
        let add = |t: &mut Text, parts: &[&[char]]| {
            for p in parts {
                t.extend_from_slice(p);
            }
        };
        add(&mut text, &[indent, &cs("if ("), &inverse(raw), &cs(") {\n"), indent, &cs("    return "), grp(&clean, &hit, 3).unwrap(), &cs(";\n"), indent, &cs("}\n")]);
        add(&mut text, &[outer, &cs("default:\n"), indent, &cs("return "), grp(&clean, &hit, 5).unwrap(), &cs(";\n")]);
        add(&mut text, &[&source[xs..xe], &source[he..]]);
        let head: Text = text[..hs.min(text.len())].to_vec();
        let decl = re_m(&format!(r"^[ \t]*[\w ]+?\s+{v}\s*;[ \t]*\n")).search(&head, opening);
        if let Some(d) = decl {
            let mut t2 = text[..d[0].unwrap()].to_vec();
            t2.extend_from_slice(&text[d[1].unwrap()..]);
            text = t2;
        }
        result.push((FAMILY.to_string(), text));
    }
    result.truncate(2);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_default_if_repairs.variants" => Some(super::wave5_l_util::answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
