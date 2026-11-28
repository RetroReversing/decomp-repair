//! arm_variable_share.py: the same role in the two arms of an `if`/`else` written as one variable.
//! Complete for every argument.
use super::integer_repair_support::{edit, locals_for, view, Decl, View};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::wave3_m_util::{fullmatch, strip, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "arm_variable_share";
const LIMIT: usize = 6;

fn txt(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { txt(&escape(t)) }

type Arms = ((usize, usize), (usize, usize));

/// `_python_arms(clean, part)`.
fn arms(clean: &[char], part: &View) -> Vec<Arms> {
    let mut found = vec![];
    for hit in re(r"\}\s*else\s*\{").find_all(slice(clean, part.opening, part.end)) {
        let end_then = part.opening + hit[0].unwrap();
        let start_else = part.opening + hit[1].unwrap() - 1;
        let end_else = close(clean, start_else, '{', '}');
        let (mut depth, mut position, mut start_then) = (0i64, end_then, None);
        while position > part.opening {
            let c = clean[position];
            depth += (c == '}') as i64;
            depth -= (c == '{') as i64;
            if depth == 0 { start_then = Some(position); break; }
            position -= 1;
        }
        if let (Some(ee), Some(st)) = (end_else, start_then) {
            found.push(((st + 1, end_then), (start_else + 1, ee)));
        }
    }
    found
}

/// `_first_assignment(clean, name, span)`.
fn first_assignment(clean: &[char], name: &[char], span: (usize, usize)) -> Option<Text> {
    let region = slice(clean, span.0, span.1);
    let mention = re(&format!(r"(?<![\w.>]){}\b", esc(name))).search(region, 0)?;
    let rest = &region[mention[0].unwrap()..];
    let line = re(&format!(r"{}\s*=(?!=)\s*([^;{{}}]+);", esc(name))).match_at(rest, 0)?;
    Some(strip(group(rest, &line, 1)).to_vec())
}

/// `_confined(clean, part, decl, span, before)`.
fn confined(clean: &[char], part: &View, decl: &Decl, span: (usize, usize), before: bool) -> bool {
    let name = decl.name(part);
    let base = part.opening + 1;
    let inside: Vec<usize> = re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(slice(clean, base, part.end))
        .iter().map(|m| base + m[0].unwrap()).filter(|&p| !(decl.start <= p && p < decl.end)).collect();
    !inside.is_empty() && inside.iter().all(|&p| (span.0 <= p && p < span.1) || (before && p < span.0))
}

fn word_sub(name: &[char], repl: &[char], t: &[char]) -> Text {
    sub(&re(&format!(r"(?<![\w.>]){}\b", esc(name))), repl, t, 0)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re_m(r"\b(?:asm|__asm__|volatile)\b|^\s*#").search(part.body(), 0).is_some() { return Some(vec![]); }
    let clean = &part.clean;
    let decls: Vec<(Text, Decl)> = locals_for(&part).into_iter().map(|d| (d.name(&part).to_vec(), d)).collect();
    let mut sites: Vec<Vec<(Text, Text)>> = vec![];
    for (then, other) in arms(clean, &part) {
        let mut merged: Vec<(Text, Text)> = vec![];
        let mut pairs: Vec<(Text, Text)> = vec![];
        for _ in 0..3 {
            let mut progress = false;
            for (first, a) in &decls {
                if merged.iter().any(|(k, _)| k == first) || !confined(clean, &part, a, then, true) { continue; }
                for (second, b) in &decls {
                    if merged.iter().any(|(_, v)| v == second) || second == first || a.type_(&part) != b.type_(&part)
                        || !confined(clean, &part, b, other, false) { continue; }
                    let (left, right) = (first_assignment(clean, first, then), first_assignment(clean, second, other));
                    let (Some(left), Some(mut right)) = (left, right) else { continue };
                    if left.is_empty() || right.is_empty() { continue; }
                    right = word_sub(second, first, &right);
                    for (kept, dropped) in &merged { right = word_sub(dropped, kept, &right); }
                    if left == right {
                        let mut ok = left == ['0'];
                        if !ok {
                            for (kept, _) in &merged {
                                let k = esc(kept);
                                let pat = cs(&format!(r"(?:\(\s*\w+\s*\)\s*)?\(?\s*{k}\s*\)?\s*(?:&\s*0x[0-9A-Fa-f]+)?"));
                                if fullmatch(&[&pat], 0, &left).is_some() { ok = true; break; }
                            }
                        }
                        if ok {
                            merged.push((first.clone(), second.clone()));
                            pairs.push((first.clone(), second.clone()));
                            progress = true;
                            break;
                        }
                    }
                }
            }
            if !progress { break; }
        }
        if !pairs.is_empty() { sites.push(pairs); }
    }
    if sites.is_empty() { return Some(vec![]); }
    let rewrite = |pairs: &[(Text, Text)]| -> Text {
        let mut edits = vec![];
        for (first, second) in pairs {
            let d = &decls.iter().find(|(n, _)| n == second).unwrap().1;
            edits.push((d.start, d.end, vec![]));
            let pat = re(&format!(r"(?<![\w.>]){}\b", esc(second)));
            for hit in pat.find_all(slice(clean, d.end, part.end)) {
                edits.push((d.end + hit[0].unwrap(), d.end + hit[1].unwrap(), first.clone()));
            }
        }
        edit(source, &edits)
    };
    let everything: Vec<(Text, Text)> = sites.into_iter().flatten().collect();
    let mut found = vec![];
    if everything.len() > 1 { found.push((cs(FAMILY), rewrite(&everything))); }
    for pair in everything.iter().take(LIMIT) { found.push((cs(FAMILY), rewrite(std::slice::from_ref(pair)))); }
    let _ = finditer;
    Some(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_variable_share.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
