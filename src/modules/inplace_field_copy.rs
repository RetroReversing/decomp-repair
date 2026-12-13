//! inplace_field_copy.py: a field read of a packed word that the run later overwrites in place, moved after the
//! overwrite through a copy.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, slice};
use super::wave3_m_util::sub;
use super::{cs, escape};
use std::collections::BTreeSet;

const FAMILY: &str = "inplace_field_copy";
const LIMIT: usize = 12;
const CASTS: [&str; 13] = ["char", "u8", "s8", "u16", "s16", "u32", "s32", "int", "unsigned", "signed", "short", "long", "sizeof"];
const TYPE: &str = r"(?:unsigned\s+(?:int|short|char|long)|signed\s+(?:int|short|char)|s32|u32|s16|u16|s8|u8|int|long|short)";

type Text = Vec<char>;
type Stmt = (usize, usize, Text, Text, BTreeSet<Text>);

fn idents(text: &[char]) -> BTreeSet<Text> {
    re(r"[A-Za-z_]\w*").find_all(text).iter().map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `_statement(text)`: `(indent, lhs, reads)` of a simple one-line assignment.
fn statement(text: &[char]) -> Option<(Text, Text, BTreeSet<Text>)> {
    let line = re(r"^(?P<indent>[ \t]*)(?P<lhs>[A-Za-z_]\w*)[ \t]*=(?!=)[ \t]*(?P<rhs>[^;{}\n]+);[ \t]*$");
    let found = line.match_at(text, 0)?;
    let g = |name: &str| {
        let n = line.names[name];
        text[found[2 * n].unwrap()..found[2 * n + 1].unwrap()].to_vec()
    };
    if text.windows(2).any(|w| w == ['+', '+'] || w == ['-', '-']) {
        return None;
    }
    let rhs = g("rhs");
    for m in re(r"\b[A-Za-z_]\w*\s*\(").find_all(&rhs) {
        let word: String = rhs[m[0].unwrap()..m[1].unwrap()].iter().collect::<String>().trim_end_matches(|c| c == '(' || c == ' ' || c == '\t').to_string();
        if !CASTS.contains(&word.as_str()) {
            return None;
        }
    }
    Some((g("indent"), g("lhs"), idents(&rhs)))
}

fn runs(source: &[char], lo: usize, hi: usize) -> Vec<Vec<Stmt>> {
    let (mut runs, mut run, mut at): (Vec<Vec<Stmt>>, Vec<Stmt>, usize) = (vec![], vec![], lo);
    for text in slice(source, lo, hi).split(|&c| c == '\n') {
        let found = statement(text);
        match found {
            Some((indent, lhs, reads)) if run.is_empty() || run.last().unwrap().2 == indent => {
                run.push((at, at + text.len(), indent, lhs, reads));
            }
            other => {
                if run.len() >= 3 {
                    runs.push(std::mem::take(&mut run));
                }
                run = match other {
                    Some((indent, lhs, reads)) => vec![(at, at + text.len(), indent, lhs, reads)],
                    None => vec![],
                };
            }
        }
        at += text.len() + 1;
    }
    if run.len() >= 3 {
        runs.push(run);
    }
    runs
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let body = slice(&part.clean, lo, hi);
    if re(r"\bvolatile\b").search(body, 0).is_some() {
        return vec![];
    }
    let decl = re(&format!(r"(?m)^[ \t]*({TYPE})[ \t]+([A-Za-z_]\w*)[ \t]*;"));
    let mut types: Vec<(Text, Option<Text>)> = vec![];
    for d in finditer(&decl, &part.clean, lo, hi) {
        let n = part.clean[d[4].unwrap()..d[5].unwrap()].to_vec();
        let t = part.clean[d[2].unwrap()..d[3].unwrap()].to_vec();
        let value = if types.iter().any(|(k, _)| *k == n) { None } else { Some(sub(&re(r"\s+"), &[' '], &t, 0)) };
        match types.iter_mut().find(|(k, _)| *k == n) {
            Some(entry) => entry.1 = value,
            None => types.push((n, value)),
        }
    }
    let taken = idents(source);
    let mut out: Vec<(Text, Text)> = vec![];
    for run in runs(source, lo, hi) {
        for j in 0..run.len() {
            let (_, _, _, var, reads_j) = &run[j];
            let ty = types.iter().find(|(k, _)| k == var).and_then(|(_, v)| v.clone());
            let vw: String = var.iter().collect();
            if !reads_j.contains(var) || ty.is_none() || re(&format!(r"(?&)\s*{vw}\b")).search(body, 0).is_some() {
                continue;
            }
            let ty = ty.unwrap();
            for i in (0..j).rev() {
                let (_, _, _, target, reads_i) = &run[i];
                if target == var {
                    break;
                }
                if !reads_i.contains(var) || reads_i.contains(target) {
                    continue;
                }
                let between = &run[i + 1..j + 1];
                if between.iter().any(|(_, _, _, lhs, reads)| lhs == target || reads.contains(target)) {
                    continue;
                }
                if between.iter().any(|(_, _, _, lhs, _)| reads_i.contains(lhs) && lhs != var) {
                    continue;
                }
                let mut n = 1;
                while taken.contains(&cs(&format!("{vw}_{n}"))) {
                    n += 1;
                }
                let copy = cs(&format!("{vw}_{n}"));
                let indent = &run[i].2;
                let (start, end) = (run[i].0, run[j].1);
                let moved = sub(&re(&format!(r"\b{}\b", vw)), &copy, slice(source, run[i].0 + indent.len(), run[i].1), 0);
                let mut lines: Vec<Text> = vec![];
                let mut l1 = indent.clone();
                l1.push('{');
                lines.push(l1);
                let mut l2 = indent.clone();
                l2.extend(cs("    "));
                l2.extend(ty.iter().copied());
                l2.push(' ');
                l2.extend(copy.iter().copied());
                l2.extend(cs(" = "));
                l2.extend(var.iter().copied());
                l2.push(';');
                lines.push(l2);
                for (s, e, _, _, _) in between {
                    let mut l = cs("    ");
                    l.extend_from_slice(slice(source, *s, *e));
                    lines.push(l);
                }
                let mut l3 = indent.clone();
                l3.extend(cs("    "));
                l3.extend(moved);
                lines.push(l3);
                let mut l4 = indent.clone();
                l4.push('}');
                lines.push(l4);
                let text = edit(source, &[(start, end, lines.join(&'\n'))]);
                if text != source && out.iter().all(|(_, t)| *t != text) {
                    out.push((cs(FAMILY), text));
                }
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    let _ = escape;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inplace_field_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
