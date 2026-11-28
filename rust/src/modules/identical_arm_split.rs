//! identical_arm_split.py: an identical-arm guard cut into runs, each its own guard, the tail written once after them.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, slice};
use super::wave3_m_util::{finditer, grp, span, sub};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "identical_arm_split";
const LIMIT: usize = 24;

type Out = Vec<(String, Vec<char>)>;

/// `' '.join(text.split())`.
fn squeeze(t: &[char]) -> Vec<char> {
    let mut out: Vec<char> = vec![];
    let mut first = true;
    for w in t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()) {
        if !first {
            out.push(' ');
        }
        first = false;
        out.extend_from_slice(w);
    }
    out
}

/// `_statements(text)`: the arm's statements, each with its `;`, or `None` when a statement is not plain.
fn statements(text: &[char]) -> Option<Vec<Vec<char>>> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (i, ch) in text.iter().enumerate() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ';' if depth == 0 => {
                out.push(squeeze(&text[start..=i]));
                start = i + 1;
            }
            _ => {}
        }
    }
    if text[start..].iter().any(|c| !py_isspace(*c)) || depth != 0 || out.is_empty() {
        return None;
    }
    Some(out)
}

fn push(out: &mut Vec<char>, s: &str) {
    out.extend(s.chars());
}

fn guard(cond: &[char], run: &[Vec<char>], indent: &[char]) -> Vec<char> {
    let mut arm: Vec<char> = vec!['{', '\n'];
    arm.extend_from_slice(indent);
    push(&mut arm, "    ");
    for (k, s) in run.iter().enumerate() {
        if k > 0 {
            arm.push('\n');
            arm.extend_from_slice(indent);
            push(&mut arm, "    ");
        }
        arm.extend_from_slice(s);
    }
    arm.push('\n');
    arm.extend_from_slice(indent);
    push(&mut arm, "  }");
    let mut out = vec![];
    push(&mut out, "if (");
    out.extend_from_slice(super::pattern_repairs::lstrip(super::pattern_repairs::rstrip(cond)));
    push(&mut out, ")\n");
    out.extend_from_slice(indent);
    push(&mut out, "  ");
    out.extend_from_slice(&arm);
    out.push('\n');
    out.extend_from_slice(indent);
    push(&mut out, "else\n");
    out.extend_from_slice(indent);
    push(&mut out, "  ");
    out.extend_from_slice(&arm);
    out
}

fn written(cond: &[char], stmts: &[Vec<char>], cuts: &[usize], hoist: usize, indent: &[char]) -> Vec<char> {
    let kept = &stmts[..stmts.len() - hoist];
    let mut bounds = vec![0usize];
    bounds.extend_from_slice(cuts);
    bounds.push(kept.len());
    let mut pieces: Vec<Vec<char>> = vec![];
    for w in bounds.windows(2) {
        let (a, b) = (w[0], w[1]);
        if a < b {
            pieces.push(guard(cond, &kept[a.min(kept.len())..b.min(kept.len())], indent));
        }
    }
    pieces.extend(stmts[kept.len()..].iter().cloned());
    let mut out = vec![];
    for (k, p) in pieces.iter().enumerate() {
        if k > 0 {
            out.push('\n');
            out.extend_from_slice(indent);
        }
        out.extend_from_slice(p);
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    let arms = re(r"(?P<head>\bif\s*\((?P<cond>[^;{}]*)\)\s*)\{(?P<a>[^{}]*)\}\s*else\s*\{(?P<b>[^{}]*)\}");
    let impure = re(r"[A-Za-z_]\w*\s*\(|(?<![=!<>])=(?!=)|\+\+|--");
    let cast = re(r"\(\s*(?:u|s)(?:8|16|32)\s*\)\s*");
    let (gc, ga, gb) = (arms.names["cond"], arms.names["a"], arms.names["b"]);
    let mut out: Vec<Vec<char>> = vec![];
    for m in finditer(&arms, &part.clean, part.opening, part.end) {
        let cond = grp(&part.clean, &m, gc).unwrap();
        if impure.search(&sub(&cast, &[], cond, 0), 0).is_some() {
            continue;
        }
        let a = statements(grp(&part.clean, &m, ga).unwrap());
        let b = statements(grp(&part.clean, &m, gb).unwrap());
        let (Some(a), true) = (a.clone(), a == b) else { continue };
        if a.len() < 2 {
            continue;
        }
        let (ms, me) = span(&m, 0);
        let ls = part.clean[..ms].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
        let line = &part.clean[ls..ms];
        if line.iter().any(|c| !py_isspace(*c)) {
            continue;
        }
        let indent: Vec<char> = line.iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
        let n = a.len();
        let mut plans: Vec<(Vec<usize>, usize)> = vec![];
        for hoist in 0..3.min(n - 1) {
            let kept = n - hoist;
            for k in 1..kept {
                plans.push((vec![k], hoist));
            }
            if kept > 2 {
                plans.push(((1..kept).collect(), hoist));
            }
        }
        for hoist in 1..=3.min(n - 1) {
            plans.push((vec![], hoist));
        }
        let mut seen: Vec<(Vec<usize>, usize)> = vec![];
        for p in plans {
            if !seen.contains(&p) {
                seen.push(p);
            }
        }
        for (cuts, hoist) in seen {
            if hoist == n {
                continue;
            }
            let text = written(cond, &a, &cuts, hoist, &indent);
            out.push(edit(source, &[(ms, me, text)]));
        }
    }
    let mut uniq: Vec<Vec<char>> = vec![];
    for c in out {
        if !uniq.contains(&c) {
            uniq.push(c);
        }
    }
    uniq.into_iter().filter(|c| c != source).take(LIMIT).map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "identical_arm_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
#[allow(dead_code)]
fn _unused() { let _ = slice; let _ = cs; }
