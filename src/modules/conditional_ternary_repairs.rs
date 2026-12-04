//! conditional_ternary_repairs.py: `v = a; if (c) { v = b; } return v;` written as the conditional expression it came from.
//!
//! `None` (keep the Python): a replacement text (the assigned expression `a`) holding a backslash that `re.sub` would read as a
//! template escape (it may raise or expand), when it has to be substituted for the variable in `b` or `c`.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, negate, re, slice, span};

type Text = Vec<char>;

const FAMILY: &str = "conditional_ternary";
const I: &str = r"[A-Za-z_]\w*";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `re.sub(r'\bv\b', a, text)` for a replacement without a backslash (`None`: it has one).
fn replace_word(v: &[char], a: &[char], text: &[char]) -> Option<Text> {
    if a.contains(&'\\') {
        return None;
    }
    let word = re(&format!(r"\b{}\b", v.iter().collect::<String>()));
    let mut out = vec![];
    let mut last = 0;
    for m in word.find_all(text) {
        let (s, e) = span(&m, 0);
        out.extend_from_slice(&text[last..s]);
        out.extend_from_slice(a);
        last = e;
    }
    out.extend_from_slice(&text[last..]);
    Some(out)
}

/// `variants(source, name)`: at most two `(family, child)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}')).filter(|e| *e != 0);
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let shape = re(&format!(
        r"(?m)^([ \t]*)({I})\s*=\s*([^;\n]+);[ \t]*\n[ \t]*if \(([^\n]*)\) \{{[ \t]*\n[ \t]*\2\s*=\s*([^;\n]+);[ \t]*\n[ \t]*\}}[ \t]*\n[ \t]*(?:return \2|({I})\s*=(?!=)\s*\2);"
    ));
    let call_or_step = re(&format!(r"\b{I}\s*\(|\+\+|--"));
    let mut result: Vec<(String, Text)> = vec![];
    for hit in finditer(&shape, &clean, opening, end) {
        let v = group(&clean, &hit, 2).to_vec();
        let (a0, a1) = span(&hit, 3);
        let a = strip(slice(source, a0, a1)).to_vec();
        let word = re(&format!(r"\b{}\b", v.iter().collect::<String>()));
        if call_or_step.search(&a, 0).is_some() || word.search(&a, 0).is_some() {
            continue;
        }
        let (b0, b1) = span(&hit, 5);
        let b = replace_word(&v, &a, strip(slice(source, b0, b1)))?;
        let (c0, c1) = span(&hit, 4);
        let mut c = strip(slice(source, c0, c1)).to_vec();
        if word.search(&c, 0).is_some() {
            c = replace_word(&v, &a, &c)?;
        }
        let ind = group(&clean, &hit, 1).to_vec();
        let (h0, h1) = span(&hit, 0);
        let lead = if hit[12].is_none() { chars("return ") } else { cat(&[group(&clean, &hit, 6), &chars(" = ")]) };
        if hit[12].is_some() && word.search(slice(&clean, h1, end), 0).is_some() {
            continue;
        }
        let mut forms: Vec<Text> = vec![];
        if let Some(inverse) = negate(&c).filter(|x| !x.is_empty()) {
            forms.push(cat(&[&ind, &lead, &['('], &inverse, &chars(") ? "), &a, &chars(" : "), &b, &[';']]));
        }
        forms.push(cat(&[&ind, &lead, &['('], &c, &chars(") ? "), &b, &chars(" : "), &a, &[';']]));
        for form in forms {
            let mut text = cat(&[slice(source, 0, h0), &form, super::pattern_repairs::slice_from(source, h1)]);
            let tail: Text = text[opening.min(text.len())..].to_vec();
            let decl = re(&format!(r"(?m)^[ \t]*[\w ]+?\s+{}\s*;[ \t]*\n", v.iter().collect::<String>())).search(&tail, 0);
            if let Some(d) = decl {
                let uses = word.find_all(&blank(&text)[opening.min(text.len())..]).len();
                if uses == 1 {
                    let (d0, d1) = span(&d, 0);
                    text = cat(&[&text[..opening + d0], &text[opening + d1..]]);
                }
            }
            result.push((FAMILY.to_string(), text));
        }
    }
    result.truncate(2);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "conditional_ternary_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
