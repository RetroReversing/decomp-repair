//! interpreter_arm_steps.py: four arm-level steps of a sound-sequence interpreter (proposals only).
//! `variants` answers `ni` (keep the Python) when the Python raises: `_split_top` indexing past the end of an expression
//! that ends in the operator, or a `re.sub` replacement holding a backslash (compare_into_arms).
use super::csource::{find, strip, sub};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};

type Text = Vec<char>;

const FAMILIES: [&str; 4] = ["sum_accumulate_steps", "arm_tail_share", "compare_into_arms", "operand_preload_temp"];

fn re(s: &str, flags: u32) -> Regex {
    rx(&[&cs(s)], flags)
}

/// `_balanced(text, at)`: end (exclusive) of the parenthesised group starting at `text[at]`, -1 if unbalanced.
fn balanced(text: &[char], at: usize) -> isize {
    let mut depth = 0i64;
    for i in at..text.len() {
        if text[i] == '(' {
            depth += 1;
        } else if text[i] == ')' {
            depth -= 1;
            if depth == 0 {
                return i as isize + 1;
            }
        }
    }
    -1
}

/// `_split_top(expr, op)`; `Err` where the Python raises IndexError (the operator ends the expression).
pub fn split_top(expr: &[char], op: &[char]) -> Result<Option<(Text, Text)>, ()> {
    let n = expr.len();
    let mut depth = 0i64;
    for i in 0..n {
        let ch = expr[i];
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
        } else if depth == 0 && expr[i..].starts_with(op) {
            if expr[(i + n - 1) % n] == ' ' {
                if i + op.len() >= n {
                    return Err(());
                }
                if expr[i + op.len()] == ' ' {
                    return Ok(Some((strip(&expr[..i]).to_vec(), strip(&expr[i + op.len()..]).to_vec())));
                }
            }
        }
    }
    Ok(None)
}

fn strip_parens(expr: &[char]) -> Text {
    let mut e = strip(expr);
    while e.first() == Some(&'(') && balanced(e, 0) == e.len() as isize {
        e = strip(&e[1..e.len() - 1]);
    }
    e.to_vec()
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn g(t: &[char], m: &[Option<usize>], n: usize) -> Text {
    t[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].to_vec()
}

fn splice(body: &[char], m: &[Option<usize>], new: &[char]) -> Text {
    cat(&[&body[..m[0].unwrap()], new, &body[m[1].unwrap()..]])
}

fn sum_accumulate_steps(body: &[char]) -> Result<Vec<Text>, ()> {
    let mut out = vec![];
    let line = re(r"\n([ \t]*)(\w+) = ([^;\n]+);", 0);
    let shape = re(r"(?:\(\(\(s32\) \((.*)\)\) >> (\w+)\))\Z", 0);
    for m in line.find_all(body) {
        let (name, expr) = (g(body, &m, 2), g(body, &m, 3));
        let parts = match split_top(&expr, &cs("+"))? {
            Some(p) => p,
            None => continue,
        };
        for (head, prod) in [(&parts.0, &parts.1), (&parts.1, &parts.0)] {
            let prod = strip(prod);
            let p = match shape.match_at(prod, 0) {
                Some(p) => p,
                None => continue,
            };
            let inner = strip_parens(&prod[p[2].unwrap()..p[3].unwrap()]);
            let xy = match split_top(&inner, &cs("*"))? {
                Some(xy) => xy,
                None => continue,
            };
            let ind = g(body, &m, 1);
            let shift = g(prod, &p, 2);
            let new = cat(&[
                &cs("\n"), &ind, &name, &cs(" = "), &strip_parens(&xy.0), &cs(";\n"),
                &ind, &name, &cs(" = ("), &name, &cs(" * "), &xy.1, &cs(") >> "), &shift, &cs(";\n"),
                &ind, &name, &cs(" += "), head, &cs(";"),
            ]);
            out.push(splice(body, &m, &new));
            break;
        }
    }
    Ok(out)
}

fn arm_tail_share(body: &[char]) -> Vec<Text> {
    let pat = re(r"\n[ \t]*(\w+) = (\w+);\s*\n[ \t]*break;\s*\n([ \t]*)\}(\s*\n[ \t]*)\1 = \2;\s*\n[ \t]*break;", 0);
    let mut out = vec![];
    for m in pat.find_all(body) {
        let g4 = g(body, &m, 4);
        let lead = g4.iter().position(|&c| c != '\n').unwrap_or(g4.len());
        let new = cat(&[&cs("\n"), &g(body, &m, 3), &cs("}"), &g4, &g(body, &m, 1), &cs(" = "), &g(body, &m, 2), &cs(";\n"), &g4[lead..], &cs("break;")]);
        out.push(splice(body, &m, &new));
    }
    out
}

fn word_sub(word: &[char], repl: &[char], text: &[char]) -> Result<Text, ()> {
    let rx_w = rx(&[&cs(r"\b"), word, &cs(r"\b")], 0);
    if rx_w.search(text, 0).is_none() {
        return Ok(text.to_vec());
    }
    if repl.contains(&'\\') {
        return Err(());
    }
    Ok(sub(&rx_w, text, repl))
}

fn compare_into_arms(body: &[char]) -> Result<Vec<Text>, ()> {
    let pat = re(
        r"(\n[ \t]*)if \(([^\n]+)\)\s*\{(.*?)\n[ \t]*\}\s*else\s*\{(.*?)\n[ \t]*\}\s*\n[ \t]*if \((\w+) == (\w+)\)\s*\{\s*return (\w+);\s*\}",
        DOTALL,
    );
    let mut out = vec![];
    for m in pat.find_all(body) {
        let (a, b) = (g(body, &m, 5), g(body, &m, 6));
        let mut arms: Vec<(Text, Text, Text)> = vec![];
        let mut complete = true;
        for arm in [g(body, &m, 3), g(body, &m, 4)] {
            let sets_re = rx(&[&cs(r"\n[ \t]*("), &a, &cs("|"), &b, &cs(r") = ([^;]+);")], 0);
            let mut values: Vec<(Text, Text)> = vec![];
            for s in sets_re.find_all(&arm) {
                let (k, v) = (g(&arm, &s, 1), g(&arm, &s, 2));
                match values.iter_mut().find(|x| x.0 == k) {
                    Some(x) => x.1 = v,
                    None => values.push((k, v)),
                }
            }
            let keys_ok = values.iter().all(|x| x.0 == a || x.0 == b) && values.iter().any(|x| x.0 == a) && values.iter().any(|x| x.0 == b);
            if !keys_ok {
                complete = false;
                break;
            }
            let val = |k: &Text| values.iter().find(|x| &x.0 == k).unwrap().1.clone();
            let rest = sub(&rx(&[&cs(r"\n[ \t]*("), &a, &cs("|"), &b, &cs(r") = [^;]+;")], 0), &arm, &[]);
            let (mut va, mut vb) = (val(&a), val(&b));
            vb = word_sub(&a, &val(&a), &vb)?;
            va = word_sub(&b, &val(&b), &va)?;
            arms.push((rest, va, vb));
        }
        if !complete {
            continue;
        }
        let ind = g(body, &m, 1);
        let ret = g(body, &m, 7);
        for swap in [false, true] {
            let mut parts: Vec<Text> = vec![];
            for (k, (rest, va, vb)) in arms.iter().enumerate() {
                let (left, right) = if swap && k == 1 { (vb, va) } else { (va, vb) };
                parts.push(cat(&[rest, &ind, &cs("  if ("), left, &cs(" == "), right, &cs(")"), &ind, &cs("  {"), &ind, &cs("    return "), &ret, &cs(";"), &ind, &cs("  }")]));
            }
            let new = cat(&[&ind, &cs("if ("), &g(body, &m, 2), &cs(")"), &ind, &cs("{"), &parts[0], &ind, &cs("}"), &ind, &cs("else"), &ind, &cs("{"), &parts[1], &ind, &cs("}")]);
            out.push(splice(body, &m, &new));
        }
    }
    Ok(out)
}

fn operand_preload_temp(body: &[char]) -> Vec<Text> {
    let pat = re(r"\n([ \t]*)(\w+) = ([^;\n]+?) \+ (\(?\*\(\([us]\d+ \*\) \(&\w+\)\)\)?);\s*\n[ \t]*(\w+) = \2;", 0);
    let mut out = vec![];
    for m in pat.find_all(body) {
        let (ind, x, a, gg, t) = (g(body, &m, 1), g(body, &m, 2), g(body, &m, 3), g(body, &m, 4), g(body, &m, 5));
        let new = cat(&[&cs("\n"), &ind, &t, &cs(" = "), &gg, &cs(";\n"), &ind, &x, &cs(" = "), &a, &cs(" + "), &t, &cs(";\n"), &ind, &t, &cs(" = "), &x, &cs(";")]);
        out.push(splice(body, &m, &new));
    }
    out
}

/// `variants(source, name)`: [(family, child)]; `None` where the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let (s, e) = match find(source, name) {
        Some(sp) => sp,
        None => return Some(vec![]),
    };
    let body = &source[s..e];
    let mut out = vec![];
    let families: [(&str, Option<Vec<Text>>); 4] = [
        (FAMILIES[0], Some(sum_accumulate_steps(body).ok()?)),
        (FAMILIES[1], Some(arm_tail_share(body))),
        (FAMILIES[2], None),
        (FAMILIES[3], Some(operand_preload_temp(body))),
    ];
    for (fam, children) in families {
        if let Some(children) = children {
            for child in children.into_iter().take(8) {
                out.push((cs(fam), cat(&[&source[..s], &child, &source[e..]])));
            }
        }
    }
    for child in compare_into_arms(&source[..s]).ok()?.into_iter().take(4) {
        out.push((cs(FAMILIES[2]), cat(&[&child, &source[s..]])));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "interpreter_arm_steps.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
