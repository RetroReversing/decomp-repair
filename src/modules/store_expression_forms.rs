//! store_expression_forms.py: a straight run of float temporaries written out in the stores that use them, the stores in index order.
//! A store index Python's `int(text, 0)` rejects (a decimal with a leading zero) or one beyond 128 bits makes `variants`
//! return `Err(())` (the dispatch answers `ni`).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, finditer, re, slice};
use super::shared_product_repairs::declared_type;
use super::wave3_m_util::{fullmatch, grp, int0};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

const FAMILY: &str = "store_expression_form";
const IDENT: &str = r"[A-Za-z_]\w*";
type Text = Vec<char>;

fn tx(t: &[char]) -> String {
    t.iter().collect()
}

fn assign_pattern() -> Text {
    cs(&format!(r"\s*({IDENT})\s*(\+|-|\*|/)?=(?!=)\s*(.+?)\s*\Z"))
}
fn store_pattern() -> Text {
    cs(&format!(r"\s*({IDENT})\s*\[\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\]\s*=(?!=)\s*(.+?)\s*\Z"))
}

fn balanced(text: &[char]) -> bool {
    text.first() == Some(&'(') && close_paren(text, 0) == Some(text.len())
}

fn paren(text: &[char]) -> Text {
    let plain = !text.is_empty() && text.iter().all(|&c| c == '.' || c == '_' || c.is_alphanumeric());
    if plain || balanced(text) {
        text.to_vec()
    } else {
        let mut o = vec!['('];
        o.extend_from_slice(text);
        o.push(')');
        o
    }
}

type Env = Vec<(Text, Text)>;

fn expand(text: &[char], env: &Env) -> Text {
    let rx = re(&format!(r"(?<![\w.]){IDENT}\b"));
    let mut out: Text = vec![];
    let mut last = 0;
    for m in rx.find_all(text) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&text[last..a]);
        match env.iter().find(|(k, _)| k[..] == text[a..b]) {
            Some((_, v)) => out.extend(paren(v)),
            None => out.extend_from_slice(&text[a..b]),
        }
        last = b;
    }
    out.extend_from_slice(&text[last..]);
    out
}

fn pure(text: &[char]) -> bool {
    let call = re(r"(?<![\w)\]])\w+\s*\(|\w\s*\(");
    let memory = re(r"\[|->|\.(?!\d)|&|(?:^|[(=+\-*/,<>!&|^?:])\s*\*");
    let has = |p: &str| tx(text).contains(p);
    call.search(text, 0).is_none() && memory.search(text, 0).is_none() && !has("++") && !has("--")
}

struct Item {
    begin: usize,
    stop: usize,
    store: bool,
    m: Vec<Option<usize>>,
    text: Text,
}

fn group(it: &Item, n: usize) -> Text {
    grp(&it.text, &it.m, n).map(|g| g.to_vec()).unwrap_or_default()
}

fn runs(statements: &[(usize, usize, Text)], signature: &[char], body: &[char]) -> Vec<Vec<Item>> {
    let keyword = re(r"\s*(?:if|else|for|while|do|switch|case|default|return|goto|break|continue|typedef|struct|union|enum|static|extern|volatile|register|unsigned|signed|const|void|char|short|int|long|float|double|f32|f64|[su](?:8|16|32|64))\b");
    let bad = re(r"[{}:?]");
    let mut out = vec![];
    let mut run: Vec<Item> = vec![];
    for (begin, stop, text) in statements {
        let mut found: Option<(bool, Vec<Option<usize>>)> = None;
        if bad.search(text, 0).is_none() && keyword.match_at(text, 0).is_none() {
            if let Some(m) = fullmatch(&[&store_pattern()], DOTALL, text) {
                found = Some((true, m));
            } else if let Some(m) = fullmatch(&[&assign_pattern()], DOTALL, text) {
                found = Some((false, m));
            }
        }
        let mut ok = false;
        if let Some((store, m)) = &found {
            ok = pure(grp(text, m, 3).unwrap());
            if ok && !store {
                let ty = declared_type(signature, body, grp(text, m, 1).unwrap());
                ok = ty.map_or(false, |t| ["float", "f32", "double", "f64"].contains(&tx(&t).as_str()));
            }
        }
        if ok {
            let (store, m) = found.unwrap();
            run.push(Item { begin: *begin, stop: *stop, store, m, text: text.clone() });
        } else if !run.is_empty() {
            out.push(std::mem::take(&mut run));
        }
    }
    if !run.is_empty() {
        out.push(run);
    }
    out
}

type Stores = Vec<(Text, u128, Text)>;

/// `_forms(run, tail)`: `Ok(None)` is Python's `None`; `Err(())` an index Python's `int(.., 0)` rejects or that is too big.
fn forms(run: &[Item], tail: &[char]) -> Result<Option<Stores>, ()> {
    let mut env: Env = vec![];
    let mut stores: Stores = vec![];
    let mut defined: Vec<Text> = vec![];
    let set = |env: &mut Env, k: Text, v: Text| match env.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 = v,
        None => env.push((k, v)),
    };
    for it in run {
        if !it.store {
            let (name, op, rhs) = (group(it, 1), grp(&it.text, &it.m, 2).map(|g| g.to_vec()), expand(&group(it, 3), &env));
            if !defined.contains(&name) {
                defined.push(name.clone());
            }
            if let Some(op) = op {
                let old = env.iter().find(|e| e.0 == name).map(|e| e.1.clone()).unwrap_or_else(|| name.clone());
                let mut v = if op == ['+'] || op == ['-'] { old } else { paren(&old) };
                v.push(' ');
                v.extend(op);
                v.push(' ');
                v.extend(paren(&rhs));
                set(&mut env, name, v);
            } else {
                set(&mut env, name, rhs);
            }
        } else {
            let idx = match int0(&group(it, 2))? {
                Some(v) => v,
                None => return Err(()),
            };
            stores.push((group(it, 1), idx, expand(&group(it, 3), &env)));
        }
    }
    if stores.is_empty() || defined.is_empty() {
        return Ok(None);
    }
    for n in &defined {
        if re(&format!(r"(?<![\w.]){}\b", tx(&escape(n)))).search(tail, 0).is_some() {
            return Ok(None);
        }
    }
    for (base, _, rhs) in &stores {
        if re(&format!(r"(?<![\w.]){}\b", tx(&escape(base)))).search(rhs, 0).is_some() {
            return Ok(None);
        }
    }
    Ok(Some(stores.into_iter().map(|(b, i, r)| {
        let r = if balanced(&r) { r[1..r.len() - 1].to_vec() } else { r };
        (b, i, r)
    }).collect()))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(vec![]) };
    let body = slice(&clean, opening, end);
    if re(r"\bgoto\b").search(body, 0).is_some() {
        return Ok(vec![]);
    }
    let signature = slice(&clean, span.0, opening);
    let mut statements: Vec<(usize, usize, Text)> = vec![];
    let mut begin = opening + 1;
    let hi = end - 1;
    for k in opening + 1..hi.max(opening + 1) {
        if clean[k] == ';' {
            statements.push((begin, k, clean[begin..k].to_vec()));
            begin = k + 1;
        }
    }
    let mut result: Vec<(Text, Text)> = vec![];
    for run in runs(&statements, signature, body) {
        let (mut first, last) = (run[0].begin, run.last().unwrap().stop);
        let seg = &clean[first..last];
        first += seg.iter().take_while(|&&c| py_isspace(c)).count();
        let pre = &clean[opening..first];
        if pre.iter().filter(|&&c| c == '{').count() as isize - pre.iter().filter(|&&c| c == '}').count() as isize != 1 {
            continue;
        }
        let Some(stores) = forms(&run, slice(&clean, last + 1, end))? else { continue };
        let line = (0..first).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
        let indent: Text = source[line..first].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut orders = vec![stores.clone()];
        let mut by_index = stores.clone();
        by_index.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
        let keys: BTreeSet<(&Text, u128)> = stores.iter().map(|s| (&s.0, s.1)).collect();
        if keys.len() == stores.len() && by_index != stores {
            orders.push(by_index);
        }
        for order in orders {
            let mut text: Text = vec![];
            for (k, (base, index, rhs)) in order.iter().enumerate() {
                if k > 0 {
                    text.push('\n');
                    text.extend_from_slice(&indent);
                }
                text.extend_from_slice(base);
                text.extend(cs(&format!("[{index}] = ")));
                text.extend_from_slice(rhs);
                text.push(';');
            }
            let mut cand = source[..first].to_vec();
            cand.extend(text);
            cand.extend_from_slice(&source[(last + 1).min(source.len())..]);
            if cand != source && !result.iter().any(|(_, c)| *c == cand) {
                result.push((cs(FAMILY), cand));
            }
        }
    }
    Ok(result)
}

#[allow(dead_code)]
fn _unused(_: &Regex) { let _ = rx; let _ = finditer; }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_expression_forms.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}
