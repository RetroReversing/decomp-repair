//! call_argument_result_local.py: `G = (f((H + 7) & ~7) + 7) & ~7;` through one local holding the argument, then the
//! result. Complete for every argument.
use super::integer_repair_support::{edit, split_args, view, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{grp, span, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "call_argument_result_local";
const LIMIT: usize = 4;
const INTEGER: &str = r"(?:(?:un)?signed\s+)?(?:char|short|int|long)|[su](?:8|16|32)";
const KEYWORDS: [&str; 9] = ["if", "while", "for", "switch", "return", "sizeof", "do", "else", "case"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn pick_name(clean: &[char]) -> Option<Text> {
    ["temp", "carry", "value", "staged"].iter().map(|c| cs(c)).find(|c| re(&format!(r"\b{}\b", esc(c))).search(clean, 0).is_none())
}

fn type_of(clean: &[char], lhs: &[char]) -> Text {
    let base: Text = re(IDENT).match_at(lhs, 0).map(|m| lhs[..m[1].unwrap()].to_vec()).unwrap_or_default();
    let b: String = base.iter().collect();
    match re_m(&format!(r"^\s*(?:extern\s+|static\s+)?({INTEGER})\s+{b}\s*(?:\[[^\]]*\])?\s*[;=]")).search(clean, 0) {
        Some(h) => {
            let t = grp(clean, &h, 1).unwrap();
            let words: Vec<String> = t.iter().collect::<String>().split(|c: char| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(String::from).collect();
            cs(&words.join(" "))
        }
        None => cs("s32"),
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let Some(local) = pick_name(&part.clean) else { return vec![] };
    let statement = re(&format!(r"(?<=[;{{}}])(\s*)({IDENT}(?:\s*\[[^\];]*\])?)\s*=(?!=)\s*([^;{{}}]+);"));
    let bad = re(r"\+\+|--|(?<![=!<>])=(?!=)|\?|,(?![^()]*\))");
    let callee_re = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let integer_full = re(&format!(r"\A(?:{INTEGER})\Z"));
    let plain = re(&format!(r#"\A(?:{IDENT}|(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*|"[^"]*")\Z"#));
    let mut out: Vec<Text> = vec![];
    let body_start = part.opening + 1;
    let clean = &part.clean;
    for hit in finditer(&statement, clean, body_start, part.end - 1) {
        let (es, ee) = span(&hit, 3);
        let expression = slice(clean, es, ee);
        if bad.search(expression, 0).is_some() {
            continue;
        }
        let callees: Vec<_> = callee_re
            .find_all(expression)
            .into_iter()
            .filter(|c| {
                let n = grp(expression, c, 1).unwrap();
                !KEYWORDS.iter().any(|k| cs(k) == n) && integer_full.match_at(n, 0).is_none()
            })
            .collect();
        if callees.len() != 1 {
            continue;
        }
        let open_at = es + callees[0][1].unwrap() - 1;
        let Some(end) = close(clean, open_at, '(', ')') else { continue };
        let inside = slice(clean, open_at + 1, end - 1);
        for (a, b) in split_args(inside) {
            let seg = &inside[a..b];
            let argument = strip(seg);
            if argument.is_empty() || plain.match_at(argument, 0).is_some() {
                continue;
            }
            let lead = seg.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
            let start = open_at + 1 + a + lead;
            let stop = start + argument.len();
            let (ls, le) = span(&hit, 2);
            let kind = type_of(clean, slice(clean, ls, le));
            let indent = grp(clean, &hit, 1).unwrap().to_vec();
            let mut written: Text = source[es..start].to_vec();
            written.extend_from_slice(&local);
            written.extend_from_slice(&source[stop..ee]);
            let written = strip(&written).to_vec();
            let mut rep: Text = vec![];
            for piece in [&indent[..], &local, &cs(" = "), &source[start..stop], &cs(";"), &indent, &local, &cs(" = "), &written, &cs(";"),
                          &indent, &source[ls..le], &cs(" = "), &local, &cs(";")] {
                rep.extend_from_slice(piece);
            }
            let mut decl = cs("\n    ");
            decl.extend_from_slice(&kind);
            decl.push(' ');
            decl.extend_from_slice(&local);
            decl.push(';');
            let edits: Vec<Edit> = vec![(body_start, body_start, decl), (hit[0].unwrap(), hit[1].unwrap(), rep)];
            out.push(edit(source, &edits));
            if out.len() == LIMIT {
                break;
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    let mut unique: Vec<Text> = vec![];
    for t in out {
        if !unique.contains(&t) {
            unique.push(t);
        }
    }
    unique.into_iter().filter(|t| t != source).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_argument_result_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
