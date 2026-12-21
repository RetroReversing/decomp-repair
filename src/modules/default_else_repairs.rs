//! default_else_repairs.py: a default value set before an `if` that sets it, written in the `if`'s `else` arm, and back.
//! Texts are `&[char]`, offsets code points. Complete (every function of the Python module).
use super::integer_repair_support::view;
use super::line_scan::{apply, block_end, block_open, block_start, lines, mentions, reads_first, relaid, Line};
use super::pattern_repairs::{negate, re, re_m, slice, Edit};
use super::cs;
use super::escape;

type Text = Vec<char>;

const FAMILY: &str = "default_into_else";
const INVERSE: &str = "else_into_default";
const THEN: &str = "default_into_then";
const EXPRESSION: &str = "default_expression_into_else";
const EXPRESSION_THEN: &str = "default_expression_into_then";
const DEFAULT: &str = r"(?:([A-Za-z_]\w*) = (-?(?:0[xX][0-9A-Fa-f]+|\d+)|[A-Za-z_]\w*);)\Z";
const EXPR: &str = r"(?:([A-Za-z_]\w*) = ([^;={}]*[^;={}\s]);)\Z";
const EFFECT: &str = r"[A-Za-z_]\w*\s*\(|\+\+|--|\bvolatile\b|[+\-*/%&|^]=|<<=|>>=";

fn starts(t: &[char], p: &str) -> bool {
    t.starts_with(&cs(p))
}

fn is(t: &[char], p: &str) -> bool {
    t == &cs(p)[..]
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_test_after(body, i)`.
fn test_after(body: &[Line], i: usize) -> Option<usize> {
    if i + 1 >= body.len() {
        return None;
    }
    if starts(body[i + 1].stripped(), "if (") && i + 2 < body.len() {
        return Some(i + 1);
    }
    if is(body[i + 1].stripped(), "}") && i + 2 < body.len() && starts(body[i + 2].stripped(), "if (") {
        let first = block_start(body, i + 1);
        let before: &[char] = match first {
            Some(f) if f > 0 => body[f - 1].stripped(),
            _ => &[],
        };
        if let Some(f) = first {
            if f > 0 && is(body[f].stripped(), "{") && matches!(before.last(), Some(';') | Some('{') | Some('}')) {
                return Some(i + 2);
            }
        }
    }
    None
}

/// `_top_level_set(inside, x)`.
fn top_level_set(inside: &[Line], x: &[char]) -> bool {
    if inside.is_empty() {
        return false;
    }
    let level = inside[0].indent();
    let pat = re(&format!(r"{} =(?!=)", esc(x)));
    inside.iter().any(|l| l.indent() == level && pat.match_at(l.stripped(), 0).is_some())
}

fn default_of(t: &[char]) -> Option<(Text, Text)> {
    let m = re(DEFAULT).match_at(t, 0)?;
    Some((t[m[2].unwrap()..m[3].unwrap()].to_vec(), t[m[4].unwrap()..m[5].unwrap()].to_vec()))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let source = relaid(source, name);
    let Some(part) = view(&source, name) else { return vec![] };
    let body = lines(&part, &source);
    let mut out: Vec<(String, Text)> = vec![];
    let effect = re(EFFECT);
    // every default moved into an else, for the one child that does them all
    let mut defaults: Vec<Edit> = vec![];
    let mut sites = 0;
    for i in 0..body.len() {
        let line = &body[i];
        let stripped = line.stripped();
        let mut hit = default_of(stripped);
        let mut expression = false;
        if hit.is_none() {
            let mut e = re(EXPR).match_at(stripped, 0).map(|m| (stripped[m[2].unwrap()..m[3].unwrap()].to_vec(), stripped[m[4].unwrap()..m[5].unwrap()].to_vec()));
            if let Some((x, d)) = &e {
                if effect.search(d, 0).is_some() || mentions(d, x) || default_of(stripped).is_some() {
                    e = None;
                }
            }
            expression = e.is_some();
            hit = e;
        }
        let j = if hit.is_some() { test_after(&body, i) } else { None };
        if let (Some((x, _d)), Some(j)) = (hit.as_ref(), j) {
            // `if (c)` with one unbraced assignment to x under it: the default becomes its `else`
            let head = body[j].stripped();
            if head.ends_with(&[')']) && starts(head, "if (") && j + 1 < body.len() {
                let only = body[j + 1].stripped();
                let sets = only.ends_with(&[';']) && re(&format!(r"{} =(?!=)", esc(x))).match_at(only, 0).is_some();
                let chained = j + 2 < body.len() && starts(body[j + 2].stripped(), "else");
                if sets && !chained && body[j + 1].indent().len() > body[j].indent().len() {
                    if expression || mentions(&body[j].text, x) || reads_first(only, x) {
                        continue;
                    }
                    let mut arm: Text = vec![];
                    arm.extend_from_slice(body[j].indent());
                    arm.extend(cs("else\n"));
                    arm.extend_from_slice(body[j + 1].indent());
                    arm.extend_from_slice(stripped);
                    arm.push('\n');
                    let e: Vec<Edit> = vec![(line.start, line.end, vec![]), (body[j + 1].end, body[j + 1].end, arm)];
                    defaults.extend(e.iter().cloned());
                    sites += 1;
                    out.push((FAMILY.to_string(), apply(&source, &e)));
                    continue;
                }
            }
            if !body[j].stripped().ends_with(&[';']) {
                let opening = block_open(&body, j);
                let closing = opening.and_then(|o| block_end(&body, o));
                let Some(closing) = closing else { continue };
                let opening = opening.unwrap();
                if closing + 1 < body.len() && starts(body[closing + 1].stripped(), "else") {
                    continue;
                }
                let mut inside: Text = vec![];
                for (k, l) in body[opening + 1..closing].iter().enumerate() {
                    if k > 0 {
                        inside.push('\n');
                    }
                    inside.extend_from_slice(&l.text);
                }
                let sets = re_m(&format!(r"^\s*{} =(?!=)", esc(x))).search(&inside, 0).is_some();
                if mentions(&body[j].text, x) || !sets || reads_first(&inside, x) {
                    continue;
                }
                if expression {
                    let head = re(r"^\s*if\b");
                    let jt = &body[j].text;
                    let rest: Text = match head.search(jt, 0) {
                        Some(m) => jt[m[1].unwrap()..].to_vec(),
                        None => jt.clone(),
                    };
                    if effect.search(&rest, 0).is_some() || !top_level_set(&body[opening + 1..closing], x) {
                        continue;
                    }
                }
                let indent = body[j].indent().to_vec();
                let mut arm: Text = vec![];
                arm.extend_from_slice(&indent);
                arm.extend(cs("else\n"));
                arm.extend_from_slice(&indent);
                arm.extend(cs("{\n"));
                arm.extend_from_slice(&indent);
                arm.extend(cs("  "));
                arm.extend_from_slice(stripped);
                arm.push('\n');
                arm.extend_from_slice(&indent);
                arm.extend(cs("}\n"));
                let e1: Vec<Edit> = vec![(line.start, line.end, vec![]), (body[closing].end, body[closing].end, arm)];
                if !expression {
                    defaults.extend(e1.iter().cloned());
                    sites += 1;
                }
                out.push((if expression { EXPRESSION } else { FAMILY }.to_string(), apply(&source, &e1)));
                let jst = body[j].stripped();
                if jst.len() >= 5 && starts(jst, "if (") && jst.last() == Some(&')') {
                    let cond = slice(jst, 4, jst.len() - 1);
                    if let Some(inverse) = negate(cond).filter(|n| !n.is_empty()) {
                        let mut text: Text = vec![];
                        for l in &body[opening + 1..closing] {
                            text.extend_from_slice(&l.source);
                            text.push('\n');
                        }
                        let mut whole: Text = vec![];
                        let mut push = |t: &[char]| whole.extend_from_slice(t);
                        push(&indent);
                        push(&cs("if ("));
                        push(&inverse);
                        push(&cs(")\n"));
                        push(&indent);
                        push(&cs("{\n"));
                        push(&indent);
                        push(&cs("  "));
                        push(stripped);
                        push(&cs("\n"));
                        push(&indent);
                        push(&cs("}\n"));
                        push(&indent);
                        push(&cs("else\n"));
                        push(&indent);
                        push(&cs("{\n"));
                        push(&text);
                        push(&indent);
                        push(&cs("}\n"));
                        let e2: Vec<Edit> = vec![(line.start, line.end, vec![]), (body[j].start, body[closing].end, whole)];
                        out.push((if expression { EXPRESSION_THEN } else { THEN }.to_string(), apply(&source, &e2)));
                    }
                }
            }
        }
        if is(stripped, "else") {
            let opening = block_open(&body, i);
            let closing = opening.and_then(|o| block_end(&body, o));
            let (Some(opening), Some(closing)) = (opening, closing) else { continue };
            if closing - opening != 2 || default_of(body[opening + 1].stripped()).is_none() {
                continue;
            }
            if i == 0 || !is(body[i - 1].stripped(), "}") {
                continue;
            }
            let first = block_start(&body, i - 1);
            let ifs = match first {
                Some(f) if f > 0 => f - 1,
                _ => continue,
            };
            if !starts(body[ifs].stripped(), "if (") {
                continue;
            }
            let mut moved: Text = body[ifs].indent().to_vec();
            moved.extend_from_slice(body[opening + 1].stripped());
            moved.push('\n');
            let e3: Vec<Edit> = vec![(body[i].start, body[closing].end, vec![]), (body[ifs].start, body[ifs].start, moved)];
            out.push((INVERSE.to_string(), apply(&source, &e3)));
        }
    }
    defaults.sort();
    if sites > 1 && defaults.windows(2).all(|w| w[0].1 <= w[1].0) {
        out.push((FAMILY.to_string(), apply(&source, &defaults)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "default_else_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_default_under_an_unbraced_if_and_all_sites_together() {
        let src = "void f(s32 c) {\n    s32 x;\n    if (c) {\n        x = 1;\n        if (c & 8)\n            x = 2;\n    }\n    x = 3;\n    if (c & 4)\n        x = 4;\n    g(x);\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(out.iter().any(|t| t.contains("        if (c & 8)\n            x = 2;\n        else\n            x = 1;\n    }")), "{out:?}");
        assert!(out.iter().any(|t| t.contains("else\n            x = 1;") && t.contains("else\n        x = 3;")), "{out:?}");
    }
}
