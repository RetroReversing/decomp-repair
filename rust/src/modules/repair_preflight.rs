//! repair_preflight.py: conservative checks before generated repairs spend a compiler invocation.
//! The Python's `lru_cache` on `_header` is not reproduced (it only saves time).
use super::csource::{find, grp, strip};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};

type S = Vec<char>;
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPE: &str = r"(?:void|char|short|int|long|float|double|signed|unsigned|const|volatile|struct\s+\w+|u(?:8|16|32|64)|s(?:8|16|32|64))";

pub fn proto_re() -> Regex {
    rx(&[&cs(&format!(r"(?:^|(?<=[;}}]))\s*(?:extern\s+|static\s+)?(?:{TYPE}\s+|\*\s*)+({IDENT})\s*\(([^(){{}};]*)\)\s*;"))], MULTILINE)
}

pub fn unknown_text(text: &[char]) -> bool {
    rx(&[&cs(r"^\s*#")], MULTILINE).search(text, 0).is_some() || cs_unknown(text)
}
fn cs_unknown(text: &[char]) -> bool {
    rx(&[&cs(r"::|\b(?:class|template|namespace)\b")], 0).search(text, 0).is_some()
}

/// `clean(text)`: comments become one space, string and character literals one `0`.
pub fn clean(text: &[char]) -> S {
    let re = rx(&[&cs(r#"//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'"#)], DOTALL);
    super::csource::sub_with(&re, text, |t, m| if matches!(t[m[0].unwrap()], '"' | '\'') { vec!['0'] } else { vec![' '] })
}

/// `arguments(text)`: the number of top-level comma-separated arguments.
pub fn arguments(text: &[char]) -> usize {
    let mut depth = 0i64;
    let mut count = if strip(text).is_empty() { 0 } else { 1 };
    for &c in text {
        depth += "([{".contains(c) as i64 - ")]}".contains(c) as i64;
        if c == ',' && depth == 0 { count += 1; }
    }
    count
}

fn type_start(p: &[char]) -> bool {
    rx(&[&cs(&format!(r"^{TYPE}\b"))], 0).match_at(strip(p), 0).is_some()
}

fn plain_params(params: &[char]) -> bool {
    params == cs("void").as_slice() || params.split(|&c| c == ',').all(type_start)
}

pub type Protos = Vec<(S, Vec<Option<usize>>)>;

fn add(p: &mut Protos, name: &[char], v: Option<usize>) {
    match p.iter_mut().find(|e| e.0 == name) {
        Some(e) => { if !e.1.contains(&v) { e.1.push(v) } }
        None => p.push((name.to_vec(), vec![v])),
    }
}

/// `_prototypes(text)`: name -> the set of argument counts its prototypes show (`None`: not a fixed arity).
pub fn prototypes(text: &[char]) -> Protos {
    let mut out: Protos = vec![];
    for m in proto_re().find_all(text) {
        let name = grp(text, &m, 1).unwrap();
        let params = strip(grp(text, &m, 2).unwrap());
        if params.is_empty() || params.windows(3).any(|w| w == ['.', '.', '.']) || params.contains(&'=') {
            add(&mut out, name, None);
            continue;
        }
        if !plain_params(params) {
            add(&mut out, name, None);
            continue;
        }
        add(&mut out, name, Some(if params == cs("void").as_slice() { 0 } else { arguments(params) }));
    }
    out
}

/// `invalid_call(source, name, header='')`.
pub fn invalid_call(source: &[char], name: &[char], header: &[char]) -> S {
    let htext = clean(header);
    let unknown = unknown_text(&htext);
    let complete = strip(&htext).is_empty() || matches!(htext.iter().rev().find(|c| !crate::scan::py_isspace(**c)), Some(';' | '}'));
    let declared: Protos = if complete && !unknown { prototypes(&htext) } else { vec![] };
    if unknown { return vec![]; }
    let body_text = clean(source);
    let text = if !complete {
        let mut j = header.to_vec();
        j.push('\n');
        j.extend_from_slice(source);
        clean(&j)
    } else { body_text.clone() };
    if unknown_text(&text) { return vec![]; }
    let Some(span) = find(source, name) else { return vec![] };
    let body_full = clean(&source[span.0..span.1.min(source.len())]);
    let body = &body_full[body_full.iter().position(|&c| c == '{').map_or(0, |i| i + 1)..];
    let mut protos: Protos = if complete { declared } else { vec![] };
    for (callee, counts) in prototypes(&text) {
        for c in counts { add(&mut protos, &callee, c); }
    }
    let call_re = rx(&[&cs(&format!(r"(?<![\w.>])({IDENT})\s*\("))], 0);
    let mut shadows: Vec<(S, bool)> = vec![];
    let (mut pos, mut adv) = (0, false);
    while let Some(c) = call_re.search_from(body, pos, adv) {
        adv = c[1] == c[0];
        pos = c[1].unwrap();
        let callee = grp(body, &c, 1).unwrap();
        let Some(counts) = protos.iter().find(|p| p.0 == callee).map(|p| &p.1) else { continue };
        if counts.len() != 1 || counts.contains(&None) { continue; }
        let shadowed = match shadows.iter().find(|s| s.0 == callee) {
            Some(s) => s.1,
            None => {
                let re = rx(&[&cs(r"\b"), &escape(callee), &cs(r"\b(?!\s*\()")], 0);
                let v = re.search(&body_text, 0).is_some();
                shadows.push((callee.to_vec(), v));
                v
            }
        };
        if shadowed { continue; }
        let start = c[1].unwrap();
        let (mut depth, mut end) = (1i64, start);
        while end < body.len() && depth != 0 {
            depth += (body[end] == '(') as i64 - (body[end] == ')') as i64;
            end += 1;
        }
        if depth != 0 { continue; }
        let actual = arguments(&body[start..end - 1]);
        let expected = counts[0].unwrap();
        if actual != expected {
            return cs(&format!("{} expects {} arguments; generated call has {}.", callee.iter().collect::<String>(), expected, actual));
        }
    }
    vec![]
}

/// `drop_argument_allowed(source, callee, args, header='')`.
pub fn drop_argument_allowed(source: &[char], callee: &[char], args: &[char], header: &[char]) -> bool {
    let mut j = header.to_vec();
    j.push('\n');
    j.extend_from_slice(source);
    let mut text = clean(&j);
    let dre = rx(&[&cs(r"^[ \t]*#[^\n]*")], MULTILINE);
    let directives = dre.find_all(&text);
    let mut macros: Vec<S> = vec![];
    let def = rx(&[&cs(&format!(r"\s*#\s*define\s+({IDENT})\b"))], 0);
    for d in &directives {
        let dt = &text[d[0].unwrap()..d[1].unwrap()];
        let Some(m) = def.match_at(dt, 0) else { return true };
        let trimmed = dt.iter().rposition(|c| !crate::scan::py_isspace(*c)).map_or(0, |i| i + 1);
        if trimmed > 0 && dt[trimmed - 1] == '\\' { return true; }
        macros.push(grp(dt, &m, 1).unwrap().to_vec());
    }
    for d in directives.iter().rev() {
        let (a, b) = (d[0].unwrap(), d[1].unwrap());
        for c in &mut text[a..b] { *c = ' '; }
    }
    if cs_unknown(&text) { return true; }
    let pre = proto_re();
    let protos: Vec<Vec<Option<usize>>> = pre.find_all(&text);
    let protos: Vec<_> = protos.into_iter().filter(|m| grp(&text, m, 1).unwrap() == callee).collect();
    let word = rx(&[&cs(r"\b"), &escape(callee), &cs(r"\b(?!\s*\()")], 0);
    if protos.is_empty() || word.search(&clean(source), 0).is_some() { return true; }
    let ident = rx(&[&cs(IDENT)], 0);
    let mut counts: Vec<usize> = vec![];
    for p in &protos {
        let params = strip(grp(&text, p, 2).unwrap());
        let mut hay = text[p[0].unwrap()..p[1].unwrap()].to_vec();
        hay.push(' ');
        hay.extend_from_slice(args);
        let words: Vec<S> = ident.find_all(&hay).iter().map(|m| hay[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        if macros.iter().any(|m| words.contains(m)) || params.is_empty()
            || params.windows(3).any(|w| w == ['.', '.', '.']) || params.iter().any(|c| "=[]".contains(*c)) { return true; }
        if !plain_params(params) { return true; }
        let n = if params == cs("void").as_slice() { 0 } else { arguments(params) };
        if !counts.contains(&n) { counts.push(n); }
    }
    if counts.len() != 1 { return true; }
    arguments(args) as i64 - 1 == counts[0] as i64
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt = |i: usize| a.get(i).map_or(vec![], |x| text(x));
    match name {
        "repair_preflight.clean" => Some(s(&clean(&text(a[0])))),
        "repair_preflight.arguments" => Some(i(arguments(&text(a[0])))),
        "repair_preflight.invalid_call" => Some(s(&invalid_call(&text(a[0]), &text(a[1]), &opt(2)))),
        "repair_preflight.drop_argument_allowed" => Some(b(drop_argument_allowed(&text(a[0]), &text(a[1]), &text(a[2]), &opt(3)))),
        _ => None,
    }
}

/// `_header(header)`: `(cleaned text, unknown, complete, prototypes)`; the prototypes are empty unless `complete and not unknown`.
pub fn header_info(header: &[char]) -> (S, bool, bool, Protos) {
    let text = clean(header);
    let unknown = unknown_text(&text);
    let complete = strip(&text).is_empty() || matches!(text.iter().rev().find(|c| !crate::scan::py_isspace(**c)), Some(';' | '}'));
    let declared = if complete && !unknown { prototypes(&text) } else { vec![] };
    (text, unknown, complete, declared)
}
