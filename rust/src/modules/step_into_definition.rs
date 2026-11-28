//! step_into_definition.py: a later `v = v + K;` folded into the statement that set `v`.
use super::c_scan;
use super::csource::strip;
use super::integer_repair_support::{address_taken, edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{re, re_m, rstrip, slice, slice_from, Edit};
use super::wave3_m_util::{finditer, fullmatch, grp};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "step_into_definition";
const LIMIT: usize = 8;
const CONTROL: &str = r"[{}?#]|\b(?:if|else|for|while|do|switch|case|default|goto|return|break|continue)\b|(?<!:):(?!:)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_simple(expression)`: needs no parentheses before a binary operator.
pub fn simple(expression: &[char]) -> bool {
    let text = strip(expression);
    if fullmatch(&[&cs(&format!(r"{IDENT}(?:(?:\.|->){IDENT})*"))], 0, text).is_some() {
        return true;
    }
    match re(&format!(r"(?:{IDENT})?\(")).match_at(text, 0) {
        Some(hit) => c_scan::close(text, hit[1].unwrap() as isize - 1, &['('], &[')']) == Some(text.len() as isize - 1),
        None => false,
    }
}

/// `_top(text)`: `text` without what sits inside parentheses or brackets.
pub fn top(text: &[char]) -> Text {
    let (mut depth, mut out) = (0i64, vec![]);
    for &c in text {
        depth += (c == '(' || c == '[') as i64;
        depth -= (c == ')' || c == ']') as i64;
        if depth == 0 {
            out.push(c);
        }
    }
    out
}

type Site = (Edit, Edit);

fn sites(part: &View) -> Vec<Site> {
    let (clean, lo, hi) = (&part.clean, part.opening, part.end);
    let local_re = re_m(&format!(r"^[ \t]*(?:(?:unsigned|signed|struct)[ \t]+)?{IDENT}[ \t*]+({IDENT})[ \t]*;"));
    let locals: BTreeSet<Text> = finditer(&local_re, clean, lo, hi).iter().map(|h| grp(clean, h, 1).unwrap().to_vec()).collect();
    let step_re = re(&format!(
        r"(?<![\w.>])({IDENT})[ \t]*(?:=[ \t]*\1[ \t]*(\+|-|&|\||\^|<<)[ \t]*({NUMBER})|(\+|-|&|\||\^|<<)=[ \t]*({NUMBER})|(\+\+|--))[ \t]*;"
    ));
    let control = re(CONTROL);
    let mut out = vec![];
    for step in finditer(&step_re, clean, lo, hi) {
        let name = grp(clean, &step, 1).unwrap();
        let (s0, s1) = (step[0].unwrap(), step[1].unwrap());
        let before = rstrip(slice(clean, 0, s0));
        if !locals.contains(name) || !matches!(before.last(), Some(&';') | Some(&'}')) || address_taken(slice(clean, lo, hi), name) {
            continue;
        }
        let nt = st(&escape(name));
        let mention_re = re(&format!(r"(?<![\w.>]){nt}\b"));
        let mentions = mention_re.find_all(slice(clean, lo, s0));
        if mentions.is_empty() {
            continue;
        }
        let mut found = None;
        for mention in mentions.iter().rev() {
            let at = lo + mention[0].unwrap();
            let head = rstrip(slice(clean, 0, at));
            if let Some(assign) = re(&format!(r"{nt}[ \t]*=(?!=)")).match_at(slice(clean, at, s0), 0) {
                if matches!(head.last(), Some(&';') | Some(&'{') | Some(&'}')) {
                    found = Some((at, at + assign[1].unwrap()));
                    break;
                }
            }
        }
        let Some(found) = found else { continue };
        let Some(semicolon) = (found.1..clean.len()).find(|&i| clean[i] == ';') else { continue };
        if semicolon >= s0 {
            continue;
        }
        let right = (found.1, semicolon);
        let right_text = slice(clean, right.0, right.1);
        if control.search(right_text, 0).is_some() || top(right_text).contains(&',') {
            continue;
        }
        let between = slice(clean, semicolon + 1, s0);
        if control.search(between, 0).is_some() || mention_re.search(between, 0).is_some() {
            continue;
        }
        let operator: Text = if let Some(o) = grp(clean, &step, 2) {
            o.to_vec()
        } else if let Some(o) = grp(clean, &step, 4) {
            o.to_vec()
        } else {
            grp(clean, &step, 6).map_or(vec![], |i| i[..1].to_vec())
        };
        let constant: Text = grp(clean, &step, 3).or_else(|| grp(clean, &step, 5)).map_or(cs("1"), |k| k.to_vec());
        let mut expression = strip(slice(&part.source, right.0, right.1)).to_vec();
        if !simple(right_text) && fullmatch(&[&cs(r"\w*\([^;]*\)")], 0, &expression).is_none() {
            let mut e = cs("(");
            e.extend(expression);
            e.push(')');
            expression = e;
        }
        let src = &part.source;
        let mut start = src[..s0.min(src.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let mut end = s1;
        if strip(slice(src, start, s0)).is_empty() && slice_from(src, end).first() == Some(&'\n') {
            end += 1;
        } else {
            start = s0;
        }
        let mut repl = cs(" ");
        repl.extend(expression);
        repl.push(' ');
        repl.extend(operator);
        repl.push(' ');
        repl.extend(constant);
        out.push(((right.0, right.1, repl), (start, end, vec![])));
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let all = sites(&part);
    let mut out: Vec<Text> = vec![];
    let mut push = |t: Text| {
        if !out.contains(&t) {
            out.push(t);
        }
    };
    for site in all.iter().take(LIMIT) {
        push(edit(source, &[site.0.clone(), site.1.clone()]));
    }
    if all.len() > 1 {
        let edits: Vec<Edit> = all.iter().flat_map(|s| [s.0.clone(), s.1.clone()]).collect();
        push(edit(source, &edits));
    }
    out.into_iter().filter(|c| c != source).map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave7_i_util::answer;
    match name {
        "step_into_definition.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
