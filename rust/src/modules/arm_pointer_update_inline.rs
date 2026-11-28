//! arm_pointer_update_inline.py: a pointer set only to be updated through, written as the update on the place itself.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, re, slice};
use super::wave3_m_util::sub;
use super::{cs, escape};

const FAMILY: &str = "arm_pointer_update_inline";
type Text = Vec<char>;

fn text_of(t: &[char]) -> String {
    t.iter().collect()
}

fn number() -> &'static str {
    r"(?:-?(?:0[xX][0-9A-Fa-f]+|\d+(?:\.\d+f?)?)[uUlL]*)"
}

/// `_uses(text, word)`: where `word` is read as itself (not a member, not after `->`).
fn uses(text: &[char], word: &str) -> Vec<usize> {
    re(&format!(r"(?<![\w.])(?<!->){word}\b")).find_all(text).iter().map(|m| m[0].unwrap()).collect()
}

/// `_update(clean, at, p)`: `(end, operator, operand, value local or None)`.
fn update(clean: &[char], at: usize, p: &str) -> Option<(usize, Text, Text, Option<Text>)> {
    let k = format!(r"(?:{}|[A-Za-z_]\w*)", number());
    let place = format!(r"\*\s*{p}");
    let patterns = [
        format!(r"\s*{place}\s*(?P<op>[-+|&^])=\s*(?P<k>{k})\s*;"),
        format!(r"\s*{place}\s*=\s*{place}\s*(?P<op>[-+|&^])\s*(?P<k>{k})\s*;"),
        format!(r"\s*(?P<v>[A-Za-z_]\w*)\s*=\s*{place}\s*(?P<op>[-+|&^])\s*(?P<k>{k})\s*;\s*{place}\s*=\s*(?P=v)\s*;"),
    ];
    for pattern in &patterns {
        let rx = re(pattern);
        if let Some(hit) = rx.match_at(clean, at) {
            let g = |name: &str| rx.names.get(name).and_then(|&n| match (hit[2 * n], hit[2 * n + 1]) {
                (Some(a), Some(b)) => Some(clean[a..b].to_vec()),
                _ => None,
            });
            let kk = g("k").unwrap();
            if text_of(&kk) != p {
                let value = g("v");
                let keep = match &value {
                    None => true,
                    Some(v) => text_of(v) != p && *v != kk,
                };
                if keep {
                    return Some((hit[1].unwrap(), g("op").unwrap(), kk, value));
                }
            }
        }
    }
    None
}

/// `_local(body, value, kind)`: `value`'s declaration when it is a plain local of type `kind`.
fn local(body: &[char], value: &[char], kind: &[char]) -> Option<Text> {
    let rx = re(&format!(r"(?m)^[ \t]*({}\s+{}\s*;)[ \t]*\n", text_of(&escape(kind)), text_of(value)));
    let found = rx.find_all(body);
    if found.len() == 1 {
        Some(body[found[0][2].unwrap()..found[0][3].unwrap()].to_vec())
    } else {
        None
    }
}

struct Row {
    start: usize,
    stop: usize,
    op: Text,
    k: Text,
    value: Option<Text>,
    expression: Text,
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body = slice(&clean, opening, end);
    let set = re(r"(?<=[;{}:])(?P<lead>\s*)(?P<p>[A-Za-z_]\w*)\s*=(?!=)\s*(?P<e>[^;{}=]+);");
    let (gp, ge) = (set.names["p"], set.names["e"]);
    let impure = re(r"\+\+|--|\?");
    let mut sites: Vec<(Text, Vec<Row>)> = vec![];
    for hit in finditer(&set, &clean, opening + 1, end) {
        let p = clean[hit[2 * gp].unwrap()..hit[2 * gp + 1].unwrap()].to_vec();
        let expression = strip(&source[hit[2 * ge].unwrap()..hit[2 * ge + 1].unwrap()]).to_vec();
        let pw = text_of(&p);
        if impure.search(&expression, 0).is_some() || re(&format!(r"\b{pw}\b")).search(&expression, 0).is_some() {
            continue;
        }
        if let Some((stop, op, k, value)) = update(&clean, hit[1].unwrap(), &pw) {
            let row = Row { start: hit[2 * gp].unwrap(), stop, op, k, value, expression };
            match sites.iter_mut().find(|(q, _)| *q == p) {
                Some((_, rows)) => rows.push(row),
                None => sites.push((p, vec![row])),
            }
        }
    }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut dropped: Vec<String> = vec![];
    let declared_rx_for = |p: &str| {
        re(&format!(
            r"(?m)^[ \t]*((?:(?:const|volatile|signed|unsigned|struct|union)\s+)*[A-Za-z_]\w*)\s*\*\s*{p}\s*;[ \t]*\n"
        ))
    };
    for (p, rows) in &sites {
        let pw = text_of(p);
        let rx = declared_rx_for(&pw);
        let declared: Vec<Text> = rx.find_all(body).iter().map(|m| body[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
        if declared.len() != 1 {
            continue;
        }
        let inside: Vec<(usize, usize)> = rows.iter().map(|r| (r.start, r.stop)).collect();
        let outside_of = |word: &str| -> usize {
            uses(body, word).into_iter().filter(|at| !inside.iter().any(|&(a, b)| a <= at + opening && at + opening < b)).count()
        };
        let mut values: Vec<Text> = vec![];
        for r in rows {
            if let Some(v) = &r.value {
                if !values.contains(v) {
                    values.push(v.clone());
                }
            }
        }
        let decls: Vec<Option<Text>> = values.iter().map(|v| local(body, v, &declared[0])).collect();
        if outside_of(&pw) != 1
            || decls.iter().any(|d| d.is_none())
            || values.iter().any(|v| {
                let vw = text_of(v);
                outside_of(&vw) != 1 || rows.iter().any(|r| !uses(&r.expression, &vw).is_empty())
            })
        {
            continue;
        }
        for r in rows {
            let mut expression = r.expression.clone();
            if !(expression.first() == Some(&'(') && close(&expression, 0, '(', ')') == Some(expression.len())) {
                let mut wrapped = vec!['('];
                wrapped.extend(expression);
                wrapped.push(')');
                expression = wrapped;
            }
            let mut t = cs("*(");
            t.extend_from_slice(&declared[0]);
            t.extend(cs(" *)"));
            t.extend(expression);
            t.push(' ');
            t.extend_from_slice(&r.op);
            t.extend(cs("= "));
            t.extend_from_slice(&r.k);
            t.push(';');
            edits.push((r.start, r.stop, t));
        }
        dropped.push(format!(r"(?m)^[ \t]*{}\s*\*\s*{pw}\s*;[ \t]*\n", text_of(&escape(&declared[0]))));
        for d in decls.into_iter().flatten() {
            dropped.push(format!(r"(?m)^[ \t]*{}[ \t]*\n", text_of(&escape(&d))));
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    let mut text = slice(source, opening, end).to_vec();
    edits.sort();
    for (start, stop, new) in edits.iter().rev() {
        let mut next = slice(&text, 0, start - opening).to_vec();
        next.extend_from_slice(new);
        next.extend_from_slice(super::pattern_repairs::slice_from(&text, stop - opening));
        text = next;
    }
    for pattern in &dropped {
        text = sub(&re(pattern), &[], &text, 1);
    }
    let mut out = source[..opening].to_vec();
    out.extend(text);
    out.extend_from_slice(&source[end..]);
    vec![(cs(FAMILY), out)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_pointer_update_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
