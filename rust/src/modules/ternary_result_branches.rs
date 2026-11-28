//! ternary_result_branches.py: a stored conditional expression written as an `if`/`else` that picks into a local,
//! then one store.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, lstrip, negate, re, re_m, rstrip, slice, span};
use super::cs;

const FAMILY: &str = "ternary_result_branches";
const I: &str = r"[A-Za-z_]\w*";
const PART: &str = r"[^;?:{}\n]+";
const SCALAR: &str = r"(?:u?s?(?:8|16|32|64)|u(?:8|16|32|64)|f32|f64|float|double|(?:(?:unsigned|signed)\s+)?(?:char|short|int|long))";
const LIMIT: usize = 12;

type Text = Vec<char>;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}

/// `_balanced(text)`.
fn balanced(t: &[char]) -> bool {
    count(t, '(') == count(t, ')') && count(t, '[') == count(t, ']')
}

/// `_local_type(source, lvalue)`: the scalar type a plain name was declared with, `s32` when it cannot be told.
fn local_type(source: &[char], lvalue: &[char]) -> Text {
    if re(&format!(r"(?:{I})\Z")).match_at(lvalue, 0).is_some() {
        let word: String = lvalue.iter().collect();
        let rx = re(&format!(r"\b({SCALAR})\s+(?:volatile\s+)?{word}\s*(?=[;,=)])"));
        if let Some(m) = rx.search(source, 0) {
            return group(source, &m, 1).to_vec();
        }
    }
    cs("s32")
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[sp.0.min(clean.len())..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|i| i + sp.0) else {
        return vec![];
    };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let Some(chosen) = ["chosen", "chosen_2", "chosen_3"].into_iter().find(|n| re(&format!(r"\b{n}\b")).search(&clean, 0).is_none()) else {
        return vec![];
    };
    let lvalue = format!(r"{I}(?:(?:\.|->){I}|\[[^][;=?]*\])*");
    let stmt = re_m(&format!(
        r"^(?P<ind>[ \t]*)(?P<lv>{lvalue})\s*=(?!=)\s*(?P<c>{PART})\?\s*(?P<a>{PART}):\s*(?P<b>{PART});[ \t]*$"
    ));
    let n = stmt.names.clone();
    let mut result: Vec<(Text, Text)> = vec![];
    for hit in finditer(&stmt, &clean, opening, end) {
        let part = |g: &str| strip(slice(source, span(&hit, n[g]).0, span(&hit, n[g]).1)).to_vec();
        let (cond, a, b) = (part("c"), part("a"), part("b"));
        if ![&cond, &a, &b].iter().all(|p| balanced(p)) {
            continue;
        }
        let lv = slice(source, span(&hit, n["lv"]).0, span(&hit, n["lv"]).1);
        let kind = local_type(source, lv);
        let ind = group(&clean, &hit, n["ind"]);
        let bare: Text = if cond.first() == Some(&'(') && cond.last() == Some(&')') && balanced(&cond[1..cond.len() - 1]) {
            cond[1..cond.len() - 1].to_vec()
        } else {
            cond.clone()
        };
        let negated = match negate(&bare) {
            Some(t) if !t.is_empty() => t,
            _ => {
                let mut t = cs("!(");
                t.extend_from_slice(&bare);
                t.push(')');
                t
            }
        };
        for (test, first, second) in [(&bare, &a, &b), (&negated, &b, &a)] {
            let mut block: Text = vec![];
            for piece in [
                ind, &cs("{\n"), ind, &cs("    "), &kind, &cs(" "), &cs(chosen), &cs(";\n"), ind, &cs("    if ("), test, &cs(") {\n"), ind, &cs("        "),
                &cs(chosen), &cs(" = "), first, &cs(";\n"), ind, &cs("    } else {\n"), ind, &cs("        "), &cs(chosen), &cs(" = "), second, &cs(";\n"),
                ind, &cs("    }\n"), ind, &cs("    "), lv, &cs(" = "), &cs(chosen), &cs(";\n"), ind, &cs("}"),
            ] {
                block.extend_from_slice(piece);
            }
            let (hs, he) = span(&hit, 0);
            let mut text = source[..hs].to_vec();
            text.extend(block);
            text.extend_from_slice(&source[he..]);
            result.push((cs(FAMILY), text));
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ternary_result_branches.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
