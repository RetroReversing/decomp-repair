//! arm_local_parameter_default.py: a local that only one arm of a test on a parameter assigns, given the parameter as
//! its value on the other path. `variants(source, name)`.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::close;
use super::wave3_m_util::{finditer, fullmatch, grp, span};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "arm_local_parameter_default";
const LIMIT: usize = 9;
const IDENT: &str = r"[A-Za-z_]\w*";
const KEYWORDS: [&str; 14] = ["return", "goto", "break", "continue", "if", "else", "while", "do", "for", "switch", "case", "default", "sizeof", "typedef"];

fn is_keyword(s: &str) -> bool {
    KEYWORDS.contains(&s) || s == "extern" || s == "static"
}
fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn type_pat() -> String {
    format!(r"((?:(?:const|volatile|unsigned|signed|struct|union|enum)\s+)*{IDENT}(?:\s+{IDENT})*?)")
}
/// `_shape`: `(' '.join(words.split()), number of '*')`.
fn shape(words: &[char], stars: &[char]) -> (String, usize) {
    let w: Vec<&[char]> = words.split(|&c| py_isspace(c)).filter(|x| !x.is_empty()).collect();
    (st(&w.join(&' ')), stars.iter().filter(|&&c| c == '*').count())
}

fn parameters(part: &View) -> Vec<(String, (String, usize))> {
    let head = sl(&part.clean, 0, part.opening);
    let (Some(o), Some(c)) = (head.iter().rposition(|&x| x == '('), head.iter().rposition(|&x| x == ')')) else { return vec![] };
    let mut out: Vec<(String, (String, usize))> = vec![];
    let pat = cs(&format!(r"\s*{}\s*([\s*]*)({IDENT})\s*", type_pat()));
    for piece in sl(head, o + 1, c).split(|&x| x == ',') {
        if let Some(f) = fullmatch(&[&pat], 0, piece) {
            let ty = grp(piece, &f, 1).unwrap();
            if !is_keyword(&st(ty)) {
                let name = st(grp(piece, &f, 3).unwrap());
                let sh = shape(ty, grp(piece, &f, 2).unwrap());
                match out.iter_mut().find(|(n, _)| *n == name) {
                    Some(e) => e.1 = sh,
                    None => out.push((name, sh)),
                }
            }
        }
    }
    out
}

/// `[(name, shape, start of the declaration's name, end)]`.
fn locals(clean: &[char], body_at: usize, body_end: usize) -> Vec<(String, (String, usize), usize, usize)> {
    let region = sl(clean, body_at, body_end);
    let r = re(&format!(r"(?m)^[ \t]*{}\s*([\s*]*)({IDENT})\s*;", type_pat()));
    let mut out = vec![];
    for hit in r.find_all(region) {
        let ty = grp(region, &hit, 1).unwrap();
        let first: String = st(ty.split(|&c| py_isspace(c)).find(|x| !x.is_empty()).unwrap_or(&[]));
        let before = &region[..hit[0].unwrap()];
        if is_keyword(&first) || before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        out.push((st(grp(region, &hit, 3).unwrap()), shape(ty, grp(region, &hit, 2).unwrap()), body_at + hit[6].unwrap(), body_at + hit[1].unwrap()));
    }
    out
}

fn hits(text: &[char], pat: &str, start: usize, end: Option<usize>) -> Vec<usize> {
    let region = sl(text, start, end.unwrap_or(text.len()));
    re(pat).find_all(region).iter().map(|m| start + m[0].unwrap()).collect()
}
fn uses(text: &[char], name: &str, start: usize, end: Option<usize>) -> Vec<usize> {
    hits(text, &format!(r"(?<![\w.>]){}\b", st(&escape(&cs(name)))), start, end)
}
fn assigns(text: &[char], name: &str, start: usize, end: Option<usize>) -> Vec<usize> {
    hits(text, &format!(r"(?<![\w.>]){}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", st(&escape(&cs(name)))), start, end)
}
fn written(body: &[char], parameter: &str) -> bool {
    let name = st(&escape(&cs(parameter)));
    re(&format!(r"(?<![\w.>]){name}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(body, 0).is_some()
        || re(&format!(r"(?:\+\+|--)\s*{name}\b|(?<![\w.>]){name}\s*(?:\+\+|--)")).search(body, 0).is_some()
        || re(&format!(r"(?&)\s*{name}\b(?!\s*[-.\[])")).search(body, 0).is_some()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body_at = part.opening + 1;
    let body = sl(clean, body_at, part.end);
    let params = parameters(&part);
    if params.is_empty() {
        return vec![];
    }
    let _if = re(r"(?<![\w.])if\s*\(");
    let else_open = re(r"\s*else\s*\{");
    let brace = re(r"\s*\{");
    let else_kw = re(r"\s*else\b");
    let else_end_re = re(r"\belse\s*$");
    let mut out: Vec<Text> = vec![];
    for (local, shp, _name_at, decl_end) in locals(clean, body_at, part.end) {
        if params.iter().any(|(n, _)| *n == local) {
            continue;
        }
        for (parameter, kind) in &params {
            if *kind != shp || written(body, parameter) || uses(body, parameter, 0, None).is_empty() {
                continue;
            }
            for hit in finditer(&_if, clean, decl_end, part.end) {
                let (hs, he) = span(&hit, 0);
                if else_end_re.search(sl(clean, body_at, hs), 0).is_some() {
                    continue;
                }
                let Some(condition_end) = close(clean, he - 1, '(', ')') else { continue };
                let condition = sl(clean, he, condition_end - 1);
                if uses(condition, parameter, 0, None).is_empty() || !uses(condition, &local, 0, None).is_empty() {
                    continue;
                }
                let Some(then_open) = brace.match_at(sl(clean, condition_end, clean.len()), 0) else { continue };
                let then_at = condition_end + then_open[1].unwrap() - 1;
                let Some(then_end) = close(clean, then_at, '{', '}') else { continue };
                if assigns(clean, &local, then_at, Some(then_end)).is_empty() {
                    continue;
                }
                let other = else_open.match_at(clean, then_end);
                let else_end = other.as_ref().and_then(|o| close(clean, o[1].unwrap() - 1, '{', '}'));
                if other.is_some() && else_end.is_none() {
                    continue;
                }
                let join = else_end.unwrap_or(then_end);
                if else_kw.match_at(sl(clean, join, clean.len()), 0).is_some()
                    || (other.is_none() && else_kw.match_at(sl(clean, then_end, clean.len()), 0).is_some())
                {
                    continue;
                }
                let inside = assigns(clean, &local, then_at, Some(then_end)).len();
                if assigns(clean, &local, decl_end, None).len() != inside {
                    continue;
                }
                if !uses(clean, &local, decl_end, Some(hs)).is_empty() || uses(clean, &local, join, Some(part.end)).is_empty() {
                    continue;
                }
                let line = (0..hs).rev().find(|&i| clean[i] == '\n').map_or(0, |p| p + 1);
                let indent: Text = clean[line..].iter().take_while(|&&c| c == ' ' || c == '\t').cloned().collect();
                if !strip(sl(clean, line, hs)).is_empty() {
                    continue;
                }
                let ind = st(&indent);
                out.push(edit(source, &[(line, line, cs(&format!("{ind}{local} = {parameter};\n")))]));
                out.push(edit(source, &[(decl_end - 1, decl_end - 1, cs(&format!(" = {parameter}")))]));
                if let Some(o) = &other {
                    let oe = o[1].unwrap();
                    out.push(edit(source, &[(oe, oe, cs(&format!("\n{ind}    {local} = {parameter};")))]));
                } else {
                    out.push(edit(source, &[(then_end, then_end, cs(&format!(" else {{\n{ind}    {local} = {parameter};\n{ind}}}")))]));
                }
            }
        }
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_local_parameter_default.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
