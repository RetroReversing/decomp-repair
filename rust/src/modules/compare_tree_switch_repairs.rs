//! compare_tree_switch_repairs.py: m2c's compare tree as a `switch`; carried leaves as direct returns.
//! Complete; `variants` answers `None` (ni) where Python's `int(k, 0)` raises (a leading-zero decimal) or a constant
//! passes 128 bits.
use super::csource::{blank, find};
use super::pattern_repairs::{close, re, re_m, rstrip, slice, slice_from};
use super::wave3_m_util::{grp, int0};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Fact = (Text, &'static str, u128);

const FAMILY: &str = "compare_tree_switch";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

fn negate(op: &str) -> &'static str {
    match op {
        "==" => "!=",
        "!=" => "==",
        "<" => ">=",
        ">=" => "<",
        ">" => "<=",
        _ => ">",
    }
}

fn static_op(op: &str) -> &'static str {
    match op {
        "==" => "==",
        "!=" => "!=",
        "<=" => "<=",
        ">=" => ">=",
        "<" => "<",
        _ => ">",
    }
}

fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}

type Leaf = (Vec<Fact>, Text);

/// `_leaves(...)`: `Some(true)` a tree, `Some(false)` not a tree, `None` Python raises.
fn leaves(source: &[char], clean: &[char], start: usize, stop: usize, facts: &[Fact], out: &mut Vec<Leaf>) -> Option<bool> {
    let text = slice(clean, start, stop);
    let lead = text.iter().take_while(|&&c| py_isspace(c)).count();
    let at = start + lead;
    if at >= stop {
        return Some(false);
    }
    let here = slice(clean, at, stop);
    if let Some(r) = re(r"return\s+([^;]+);\s*$").match_at(here, 0) {
        let (a, b) = (r[2].unwrap(), r[3].unwrap());
        out.push((facts.to_vec(), strip(slice(source, at + a, at + b)).to_vec()));
        return Some(true);
    }
    let Some(head) = re(r"if\s*\(").match_at(here, 0) else { return Some(false) };
    let cond_open = at + head[1].unwrap() - 1;
    let cond_close = super::pattern_repairs::close_paren(clean, cond_open);
    let compare_re = re(&format!(r"\s*(?P<x>{IDENT})\s*(?P<op>==|!=|<=|>=|<|>)\s*(?P<k>{NUMBER})\s*$"));
    let (compare, cc) = match cond_close {
        Some(cc) => {
            let inner = slice(clean, cond_open + 1, cc.saturating_sub(1));
            (compare_re.match_at(inner, 0).map(|m| (m, inner)), cc)
        }
        None => (None, 0),
    };
    let Some((cm, inner)) = compare else { return Some(false) };
    let Some(brace) = re(r"\s*\{").match_at(slice(clean, cc, stop), 0) else { return Some(false) };
    let then_open = cc + brace[1].unwrap() - 1;
    let Some(then_close) = close(clean, then_open, '{', '}') else { return Some(false) };
    let x = grp(inner, &cm, 1).unwrap().to_vec();
    let op = static_op(&super::wave3_m_util::grp(inner, &cm, 2).unwrap().iter().collect::<String>());
    let k_text = grp(inner, &cm, 3).unwrap();
    let mut k_end = k_text.len();
    while k_end > 0 && "uUlL".contains(k_text[k_end - 1]) {
        k_end -= 1;
    }
    let k = match int0(&k_text[..k_end]) {
        Ok(Some(v)) => v,
        _ => return None,
    };
    let fact: Fact = (x.clone(), op, k);
    let negated: Fact = (x, negate(op), k);
    let mut with = facts.to_vec();
    with.push(fact);
    if !leaves(source, clean, then_open + 1, then_close.saturating_sub(1), &with, out)? {
        return Some(false);
    }
    let mut without = facts.to_vec();
    without.push(negated);
    if let Some(other) = re(r"\s*else\s*\{").match_at(slice(clean, then_close, stop), 0) {
        let else_open = then_close + other[1].unwrap() - 1;
        let Some(else_close) = close(clean, else_open, '{', '}') else { return Some(false) };
        if !strip(slice(clean, else_close, stop)).is_empty() {
            return Some(false);
        }
        return leaves(source, clean, else_open + 1, else_close.saturating_sub(1), &without, out);
    }
    leaves(source, clean, then_close, stop, &without, out)
}

fn variants_one(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let body = slice(&clean, opening + 1, end.saturating_sub(1));
    let mut tree: Option<(usize, Vec<Leaf>)> = None;
    if let Some(m) = re_m(r"^[ \t]*if\s*\(").search(body, 0) {
        let mut found = vec![];
        let at = opening + 1 + m[0].unwrap();
        if leaves(source, &clean, at, end.saturating_sub(1), &[], &mut found)? {
            tree = Some((at, found));
        }
    }
    let Some((start, lv)) = tree else { return Some(vec![]) };
    let mut names: Vec<&Text> = vec![];
    for (facts, _) in &lv {
        for f in facts {
            if !names.contains(&&f.0) {
                names.push(&f.0);
            }
        }
    }
    if names.len() != 1 || lv.len() < 3 {
        return Some(vec![]);
    }
    let var = names[0].clone();
    let mut cases: Vec<(u128, Text)> = vec![];
    let mut defaults: Vec<Text> = vec![];
    for (facts, expr) in &lv {
        let mut values: Vec<u128> = vec![];
        for f in facts {
            if f.1 == "==" && !values.contains(&f.2) {
                values.push(f.2);
            }
        }
        if values.len() > 1 {
            return Some(vec![]);
        }
        if let Some(&k) = values.first() {
            if cases.iter().any(|(c, _)| *c == k) {
                return Some(vec![]);
            }
            cases.push((k, expr.clone()));
        } else {
            defaults.push(expr.clone());
        }
    }
    let norm = |d: &Text| -> Vec<Text> { d.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect() };
    let mut distinct: Vec<Vec<Text>> = vec![];
    for d in &defaults {
        let n = norm(d);
        if !distinct.contains(&n) {
            distinct.push(n);
        }
    }
    if cases.len() < 2 || distinct.len() > 1 {
        return Some(vec![]);
    }
    let default = defaults.first();
    let line_start = source[..start.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent: Text = slice_from(source, line_start).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
    let order: Vec<u128> = cases.iter().map(|c| c.0).collect();
    let mut reversed = order.clone();
    reversed.reverse();
    let mut ascending = order.clone();
    ascending.sort();
    let mut result: Vec<(String, Text)> = vec![];
    for keys in [reversed, order.clone(), ascending] {
        let mut lines: Text = vec![];
        let put = |lines: &mut Text, parts: &[&[char]]| {
            for p in parts {
                lines.extend_from_slice(p);
            }
        };
        put(&mut lines, &[&indent, &cs("switch ("), &var, &cs(") {\n")]);
        for k in keys {
            let expr = &cases.iter().find(|c| c.0 == k).unwrap().1;
            put(&mut lines, &[&indent, &cs(&format!("case 0x{k:X}:\n")), &indent, &cs("    return "), expr, &cs(";\n")]);
        }
        put(&mut lines, &[&indent, &cs("}\n")]);
        if let Some(d) = default {
            put(&mut lines, &[&indent, &cs("return "), d, &cs(";\n")]);
        }
        let mut text = slice(source, 0, start).to_vec();
        text.extend(lines);
        text.extend_from_slice(slice_from(source, end.saturating_sub(1)));
        if !result.iter().any(|(_, t)| *t == text) {
            result.push((FAMILY.to_string(), text));
        }
    }
    Some(result)
}

fn direct(source: &[char]) -> Text {
    let carried = re_m(&format!(
        r"^(?P<i>[ \t]*)(?P<v>{IDENT}) = (?P<k>-?{NUMBER});[ \t]*\n(?P<guard>[ \t]*if \([^\n]*\) \{{[ \t]*\n[ \t]*return [^;\n]+;[ \t]*\n[ \t]*\}}[ \t]*\n)?(?:[ \t]*/\*[^\n]*\*/[ \t]*\n)?[ \t]*return (?P=v);"
    ));
    let hits = carried.find_all(source);
    if hits.is_empty() {
        return source.to_vec();
    }
    let mut text: Text = vec![];
    let mut at = 0;
    for m in &hits {
        text.extend_from_slice(&source[at..m[0].unwrap()]);
        if let Some(g) = grp(source, m, 4) {
            text.extend_from_slice(g);
        }
        text.extend_from_slice(grp(source, m, 1).unwrap());
        text.extend(cs("return "));
        text.extend_from_slice(grp(source, m, 3).unwrap());
        text.push(';');
        at = m[1].unwrap();
    }
    text.extend_from_slice(&source[at..]);
    if text == source {
        return source.to_vec();
    }
    let mut vars: Vec<Text> = vec![];
    for m in &hits {
        let v = grp(source, m, 2).unwrap().to_vec();
        if !vars.contains(&v) {
            vars.push(v);
        }
    }
    for var in vars {
        let v: String = var.iter().collect();
        if re(&format!(r"\b{v}\b")).find_all(&blank(&text)).len() == 1 {
            if let Some(m) = re_m(&format!(r"^[ \t]*[\w ]+?\s+{v}\s*;[ \t]*\n")).search(&text, 0) {
                let mut t = text[..m[0].unwrap()].to_vec();
                t.extend_from_slice(&text[m[1].unwrap()..]);
                text = t;
            }
        }
    }
    let _ = rstrip;
    text
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut found = variants_one(source, name)?;
    let d = direct(source);
    if d != source {
        let before: Vec<Text> = found.iter().map(|(_, t)| t.clone()).collect();
        for (f, t) in variants_one(&d, name)? {
            if !before.contains(&t) {
                found.push((f, t));
            }
        }
    }
    Some(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_tree_switch_repairs.variants" => {
            let r = match variants(&text(a[0]), &text(a[1])) {
                Some(r) => r,
                None => return Some("ni".to_string()),
            };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
