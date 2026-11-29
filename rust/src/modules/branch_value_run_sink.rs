//! branch_value_run_sink.py: statements that use a value both arms of an `if`/`else` set, written out in each arm.
//! `variants(source, name)` answers `(family, new_source)` pairs, at most `LIMIT`.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, re, re_m};
use super::wave3_m_util::sub;
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "branch_value_run_sink";
const IDENT: &str = r"[A-Za-z_]\w*";
const LITERAL: &str = r"-?(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";
const LIMIT: usize = 8;

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn if_re() -> Regex {
    re(r"(?<![\w.])if\s*\(")
}
fn control() -> Regex {
    re(r"(?<![\w.])(?:if|else|for|while|do|switch|case|default|goto|return|break|continue)\b|(?<!\?):(?!:)")
}
fn assign() -> Regex {
    re(&format!(r"\s*({IDENT})\s*=(?!=)\s*([^;]+);\s*\Z"))
}
fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}
fn skip(clean: &[char], mut at: usize) -> usize {
    while at < clean.len() && py_isspace(clean[at]) {
        at += 1;
    }
    at
}

/// `_flat`: the `;`-terminated statements of a block with no nested braces, labels or control flow.
fn flat(text: &[char]) -> Option<Vec<Text>> {
    if text.iter().any(|&c| c == '{' || c == '}' || c == '#') {
        return None;
    }
    let parts: Vec<&[char]> = text.split(|&c| c == ';').collect();
    if !strip(parts[parts.len() - 1]).is_empty() {
        return None;
    }
    let statements: Vec<Text> = parts[..parts.len() - 1]
        .iter()
        .map(|p| {
            let mut v = p.to_vec();
            v.push(';');
            v
        })
        .collect();
    let ctl = control();
    if statements.iter().any(|s| ctl.search(s, 0).is_some() && !s.contains(&'?')) {
        return None;
    }
    Some(statements)
}

fn word(name: &str) -> Regex {
    re(&format!(r"(?<![\w.])(?<!->){}\b", esc(name)))
}
fn writes_pat(name: &str) -> String {
    let w = esc(name);
    format!(r"(?<![\w.>]){w}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--|(?<!&)&)\s*{w}\b|(?<![\w.>]){w}\s*(?:\+\+|--)")
}
fn writes(name: &str, text: &[char]) -> bool {
    re(&writes_pat(name)).search(text, 0).is_some()
}

struct Diamond {
    first: (usize, usize),
    second: (usize, usize),
    after: usize,
}

fn diamonds(clean: &[char], start: usize, end: usize) -> Vec<Diamond> {
    let mut out = vec![];
    let keyword = re(r"\s*else\s*\{");
    for hit in finditer(&if_re(), clean, start, end) {
        let Some(after) = close(clean, hit[1].unwrap() - 1, '(', ')') else { continue };
        let first = skip(clean, after);
        if clean.get(first) != Some(&'{') {
            continue;
        }
        let Some(first_end) = close(clean, first, '{', '}') else { continue };
        let Some(k) = keyword.match_at(clean, first_end) else { continue };
        let second = k[1].unwrap() - 1;
        let Some(second_end) = close(clean, second, '{', '}') else { continue };
        out.push(Diamond { first: (first + 1, first_end - 1), second: (second + 1, second_end - 1), after: second_end });
    }
    out
}

/// (variable, value, statements before, statements after the assignment) of one arm.
type ArmItem = (Text, Text, Vec<Text>, Vec<Text>);

fn arm(source: &[char], clean: &[char], span: (usize, usize)) -> Vec<ArmItem> {
    let Some(statements) = flat(sl(clean, span.0, span.1)) else { return vec![] };
    if statements.is_empty() {
        return vec![];
    }
    let mut texts: Vec<Text> = vec![];
    let mut at = span.0;
    for s in &statements {
        texts.push(strip(sl(source, at, at + s.len())).to_vec());
        at += s.len();
    }
    let asg = assign();
    let mut found = vec![];
    for (index, statement) in statements.iter().enumerate() {
        let Some(m) = asg.match_at(statement, 0) else { continue };
        let var: Text = statement[m[2].unwrap()..m[3].unwrap()].to_vec();
        let v: String = var.iter().collect();
        let w = word(&v);
        let rest = &statements[index + 1..];
        if rest.iter().any(|item| w.search(item, 0).is_none() || writes(&v, item)) {
            continue;
        }
        if statements[..index].iter().any(|item| w.search(item, 0).is_some()) {
            continue;
        }
        if let Some(vm) = asg.match_at(&texts[index], 0) {
            let value = strip(&texts[index][vm[4].unwrap()..vm[5].unwrap()]).to_vec();
            found.push((var, value, texts[..index].to_vec(), texts[index + 1..].to_vec()));
        }
    }
    found
}

fn run(source: &[char], clean: &[char], at: usize, var: &str) -> (Vec<Text>, usize) {
    let line = re(r"[ \t\r\n]*([^;{}#]+;)");
    let (ctl, w) = (control(), word(var));
    let mut texts = vec![];
    let mut end = at;
    while let Some(hit) = line.match_at(clean, end) {
        let (a, b) = (hit[2].unwrap(), hit[3].unwrap());
        let statement = &clean[a..b];
        if ctl.search(statement, 0).is_some() || w.search(statement, 0).is_none() || writes(var, statement) {
            break;
        }
        texts.push(strip(&source[a..b]).to_vec());
        end = hit[1].unwrap();
    }
    (texts, end)
}

fn fullm(p: &str, t: &[char]) -> bool {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0).is_some()
}

fn constant(body: &[char], value: &[char]) -> Option<Text> {
    if fullm(LITERAL, value) {
        return Some(value.to_vec());
    }
    if !fullm(IDENT, value) {
        return None;
    }
    let v: String = value.iter().collect();
    let declared = re_m(&format!(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+{v}[ \t]*=[ \t]*({LITERAL})[ \t]*;")).find_all(body);
    let writes = re(&format!(r"(?<![\w.>]){v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--|(?<!&)&)\s*{v}\b|(?<![\w.>]){v}\s*(?:\+\+|--)")).find_all(body).len();
    if declared.len() == 1 && writes == 1 {
        Some(body[declared[0][2].unwrap()..declared[0][3].unwrap()].to_vec())
    } else {
        None
    }
}

fn start_of(clean: &[char], first: (usize, usize)) -> usize {
    finditer(&if_re(), clean, 0, first.0).iter().map(|h| h[0].unwrap()).max().unwrap()
}

type Forms = Vec<(&'static str, Text)>;

fn sites(source: &[char], clean: &[char], start: usize, end: usize) -> Vec<(usize, usize, Forms)> {
    let body = sl(clean, start, end);
    let mut out = vec![];
    for d in diamonds(clean, start, end) {
        let (first, second, after) = (d.first, d.second, d.after);
        let (left, right) = (arm(source, clean, first), arm(source, clean, second));
        for (var, value, before, own) in &left {
            let Some(other) = right.iter().find(|i| i.0 == *var) else { continue };
            let v: String = var.iter().collect();
            let (runs, stop) = run(source, clean, after, &v);
            if runs.is_empty() || (runs.len() < 2 && own.is_empty() && other.3.is_empty()) {
                continue;
            }
            let arms = [(first, value, before, own), (second, &other.1, &other.2, &other.3)];
            let outside = sl(clean, stop, end);
            let w = word(&v);
            let later = w.search(outside, 0);
            let declared = re_m(&format!(r"^[ \t]*(?:[A-Za-z_]\w*[ \t*]+)+{}[ \t]*(?:=[^;]*)?;", esc(&v))).search(body, 0).is_some();
            let live = later.is_some() && re(r"\s*=(?!=)").match_at(sl(outside, later.as_ref().unwrap()[1].unwrap(), outside.len()), 0).is_none();
            let mut forms: Forms = vec![];
            for form in ["literal", "kept"] {
                let mut values: Vec<Text> = vec![];
                if form == "literal" {
                    let vs: Vec<Option<Text>> = arms.iter().map(|i| constant(body, i.1)).collect();
                    if live || later.is_some() || !declared || vs.iter().any(|x| x.is_none()) {
                        continue;
                    }
                    values = vs.into_iter().map(|x| x.unwrap()).collect();
                }
                let mut rebuilt: Vec<Text> = vec![];
                for (number, (span, written, head, tail)) in arms.iter().enumerate() {
                    let mut moved: Vec<Text> = tail.iter().cloned().chain(runs.iter().cloned()).collect();
                    let lines: Vec<Text>;
                    if form == "literal" {
                        moved = moved.iter().map(|item| sub(&w, &values[number], item, 0)).collect();
                        lines = head.iter().cloned().chain(moved).collect();
                    } else {
                        let mut assign_line = var.clone();
                        assign_line.extend(cs(" = "));
                        assign_line.extend_from_slice(written);
                        assign_line.push(';');
                        lines = head.iter().cloned().chain(std::iter::once(assign_line)).chain(moved).collect();
                    }
                    let old = sl(source, span.0, span.1);
                    let pad: Text = re(r"\n([ \t]+)\S").search(old, 0).map_or_else(|| cs("        "), |m| old[m[2].unwrap()..m[3].unwrap()].to_vec());
                    let closing: Text = match old.iter().rposition(|&c| c == '\n') {
                        Some(p) => old[p..].to_vec(),
                        None => cs("\n    "),
                    };
                    let mut r = vec![];
                    for line in &lines {
                        r.push('\n');
                        r.extend_from_slice(&pad);
                        r.extend_from_slice(line);
                    }
                    r.extend(closing);
                    rebuilt.push(r);
                }
                let mut text: Text = sl(source, start_of(clean, first), first.0).to_vec();
                text.extend_from_slice(&rebuilt[0]);
                text.extend_from_slice(sl(source, first.1, second.0));
                text.extend_from_slice(&rebuilt[1]);
                text.extend_from_slice(sl(source, second.1, after));
                forms.push((if form == "literal" { "literal" } else { "kept" }, text));
            }
            if !forms.is_empty() {
                out.push((start_of(clean, first), stop, forms));
            }
            break;
        }
    }
    out
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut e = edits.to_vec();
    e.sort();
    e.reverse();
    let mut source = source.to_vec();
    for (start, stop, text) in e {
        let mut n = sl(&source, 0, start).to_vec();
        n.extend(text);
        n.extend_from_slice(sl(&source, stop, source.len()));
        source = n;
    }
    source
}

fn get<'a>(forms: &'a Forms, key: &str) -> Option<&'a Text> {
    forms.iter().find(|f| f.0 == key).map(|f| &f.1)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let all = sites(source, &clean, opening, end);
    if all.is_empty() {
        return Some(vec![]);
    }
    let mut sorted: Vec<&(usize, usize, Forms)> = all.iter().collect();
    sorted.sort_by_key(|s| (s.0, s.1));
    let mut apart: Vec<&(usize, usize, Forms)> = vec![];
    for site in sorted {
        if apart.is_empty() || site.0 >= apart[apart.len() - 1].1 {
            apart.push(site);
        }
    }
    let mut result: Vec<Text> = vec![];
    for (form, other) in [("literal", "kept"), ("kept", "literal")] {
        if apart.len() > 1 {
            let edits: Vec<(usize, usize, Text)> = apart
                .iter()
                .map(|(a, b, f)| (*a, *b, get(f, form).or_else(|| get(f, other)).unwrap().clone()))
                .collect();
            result.push(apply(source, &edits));
        }
    }
    for (a, b, forms) in &apart {
        for (_, text) in forms {
            result.push(apply(source, &[(*a, *b, text.clone())]));
        }
    }
    let mut seen: Vec<Text> = vec![];
    let mut out = vec![];
    for t in result {
        if seen.contains(&t) {
            continue;
        }
        seen.push(t.clone());
        if t != source {
            out.push((FAMILY.to_string(), t));
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "branch_value_run_sink.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}
