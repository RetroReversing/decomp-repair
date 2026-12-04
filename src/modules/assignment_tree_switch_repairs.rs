//! assignment_tree_switch_repairs.py: m2c's compare tree for a `switch` whose cases set values, written back as the
//! `switch`. `variants` is `None` where Python would raise outside its own `try` (a case literal `int(x, 0)` rejects, a
//! `{` missing after the condition, a brace that never closes after the `if`).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, slice};
use super::pointer_table_deref::int0;
use super::cs;
use std::collections::BTreeMap;

type Text = Vec<char>;
type Path = Vec<(bool, Text)>;
type Assigned = Vec<(Text, Text)>;
type Leaf = (Path, Assigned);

const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn find_from(t: &[char], ch: char, from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i] == ch)
}

/// `_block`: `Err(())` is any of `_NotATree`, `ValueError`, `TypeError`.
#[allow(clippy::too_many_arguments)]
fn block(source: &[char], clean: &[char], start: usize, stop: usize, var: &[char], path: &Path, assigned: &Assigned, leaves: &mut Vec<Leaf>) -> Result<(), ()> {
    let compare = re(&format!(r"\s*({IDENT})\s*(==|!=)\s*({NUMBER})\s*$"));
    let assign = re(&format!(r"\s*({IDENT})\s*=(?!=)\s*({NUMBER})\s*;"));
    let mut at = start;
    let mut assigned = assigned.clone();
    loop {
        let rest = slice(clean, at, stop);
        if strip(rest).is_empty() {
            leaves.push((path.clone(), assigned));
            return Ok(());
        }
        at += rest.len() - lstrip(rest).len();
        if let Some(m) = assign.match_at(clean, at) {
            if m[1].unwrap() <= stop {
                let v = group(clean, &m, 1).to_vec();
                assigned.retain(|(n, _)| *n != v);
                assigned.push((v, slice(source, m[4].unwrap(), m[5].unwrap()).to_vec()));
                at = m[1].unwrap();
                continue;
            }
        }
        if re(r"if\s*\(").match_at(slice(clean, at, stop), 0).is_none() {
            return Err(());
        }
        let cond_open = find_from(clean, '(', at).ok_or(())?;
        let cond_close = close(clean, cond_open, '(', ')').ok_or(())?;
        let inside = slice(clean, cond_open + 1, cond_close - 1);
        let test = compare.match_at(inside, 0).ok_or(())?;
        if group(inside, &test, 1) != var {
            return Err(());
        }
        let op_eq = group(inside, &test, 2) == ['=', '='];
        let k = group(inside, &test, 3).to_vec();
        let tail_clean = &clean[cond_close.min(clean.len())..];
        let then_open = cond_close + tail_clean.len() - lstrip(tail_clean).len();
        if clean.get(then_open) != Some(&'{') {
            return Err(());
        }
        let then_close = close(clean, then_open, '{', '}').ok_or(())?;
        let seg = slice(clean, then_close, stop);
        let after = then_close + seg.len() - lstrip(seg).len();
        let has_else = re(r"else\s*\{").match_at(slice(clean, after, stop), 0).is_some();
        let (else_open, else_close) = if has_else {
            let eo = find_from(clean, '{', after).ok_or(())?;
            (Some(eo), Some(close(clean, eo, '{', '}').ok_or(())?))
        } else {
            (None, None)
        };
        let tail = else_close.unwrap_or(then_close);
        if !strip(slice(clean, tail, stop)).is_empty() {
            let mut arms: Vec<(Option<usize>, Option<usize>, bool)> = vec![(Some(then_open), Some(then_close), true)];
            arms.push(if has_else { (else_open, else_close, false) } else { (None, None, false) });
            for (a, b, taken) in arms {
                let mut sub: Vec<Leaf> = vec![];
                let mut p = path.clone();
                p.push((op_eq == taken, k.clone()));
                match a {
                    None => sub.push((p, assigned.clone())),
                    Some(a) => block(source, clean, a + 1, b.unwrap() - 1, var, &p, &assigned, &mut sub)?,
                }
                for (p2, values) in sub {
                    block(source, clean, tail, stop, var, &p2, &values, leaves)?;
                }
            }
            return Ok(());
        }
        let mut arms = vec![(then_open, then_close, true)];
        if has_else {
            arms.push((else_open.unwrap(), else_close.unwrap(), false));
        }
        for (a, b, taken) in arms {
            let mut p = path.clone();
            p.push((op_eq == taken, k.clone()));
            block(source, clean, a + 1, b - 1, var, &p, &assigned, leaves)?;
        }
        if !has_else {
            let mut p = path.clone();
            p.push((!op_eq, k.clone()));
            leaves.push((p, assigned.clone()));
        }
        return Ok(());
    }
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Some(vec![]),
    };
    let compare = re(&format!(r"\s*({IDENT})\s*(==|!=)\s*({NUMBER})\s*$"));
    let head = re_m(r"^([ \t]*)if\s*\(");
    let mut result: Vec<(Text, Text)> = vec![];
    for hit in finditer(&head, &clean, 0, end) {
        let hs = hit[0].unwrap();
        if hs < opening {
            continue;
        }
        let cond_open = find_from(&clean, '(', hs)?;
        let Some(cond_close) = close(&clean, cond_open, '(', ')') else { continue };
        let inside = slice(&clean, cond_open + 1, cond_close - 1);
        let Some(test) = compare.match_at(inside, 0) else { continue };
        let var = group(inside, &test, 1).to_vec();
        let then_open = find_from(&clean, '{', cond_close)?;
        let then_close = close(&clean, then_open, '{', '}')?;
        let rest = &clean[then_close..];
        let after = then_close + rest.len() - lstrip(rest).len();
        if re(r"else\s*\{").match_at(slice(&clean, after, end), 0).is_none() {
            continue;
        }
        let else_open = find_from(&clean, '{', after)?;
        let else_close = close(&clean, else_open, '{', '}')?;
        let indent = group(&clean, &hit, 1).to_vec();
        let mut leaves: Vec<Leaf> = vec![];
        if block(source, &clean, hit[2].unwrap() + indent.len(), else_close, &var, &vec![], &vec![], &mut leaves).is_err() {
            continue;
        }
        let mut cases: BTreeMap<i128, Assigned> = BTreeMap::new();
        let mut default: Option<Assigned> = None;
        let mut order: Vec<Text> = vec![];
        let mut broke = false;
        let same = |a: &Assigned, b: &Assigned| a.len() == b.len() && a.iter().all(|(k, v)| b.iter().any(|(k2, v2)| k == k2 && v == v2));
        for (path, values) in &leaves {
            for (v, _) in values {
                if !order.contains(v) {
                    order.push(v.clone());
                }
            }
            let mut equal: Vec<i128> = vec![];
            for (fact, k) in path {
                if *fact {
                    let mut e = k.len();
                    while e > 0 && "uUlL".contains(k[e - 1]) {
                        e -= 1;
                    }
                    equal.push(int0(&k[..e])?);
                }
            }
            if let Some(&last) = equal.last() {
                cases.entry(last).or_insert_with(|| values.clone());
            } else if default.is_none() {
                default = Some(values.clone());
            } else if !same(default.as_ref().unwrap(), values) {
                broke = true;
                break;
            }
        }
        if broke || cases.len() < 2 {
            continue;
        }
        let Some(default) = default else { continue };
        let ind = st(&indent);
        let body = |values: &Assigned| -> String {
            let mut s = String::new();
            for v in &order {
                if let Some((_, val)) = values.iter().find(|(n, _)| n == v) {
                    s += &format!("{ind}    {} = {};\n", st(v), st(val));
                }
            }
            s + &format!("{ind}    break;\n")
        };
        let asc: Vec<i128> = cases.keys().copied().collect();
        let desc: Vec<i128> = asc.iter().rev().copied().collect();
        for keys in [asc, desc] {
            let mut text = format!("{ind}switch ({}) {{\n", st(&var));
            for k in &keys {
                text += &format!("{ind}case {k}:\n{}", body(&cases[k]));
            }
            text += &format!("{ind}default:\n{}{ind}}}\n", body(&default));
            let line_end = find_from(&clean, '\n', else_close).map_or(0, |i| i + 1);
            let mut cand = source[..hs].to_vec();
            cand.extend(cs(&text));
            cand.extend(&source[line_end..]);
            if !result.iter().any(|(_, t)| *t == cand) {
                result.push((cs("assignment_tree_switch"), cand));
            }
        }
    }
    result.truncate(2);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "assignment_tree_switch_repairs.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
