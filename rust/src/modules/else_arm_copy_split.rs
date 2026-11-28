//! else_arm_copy_split.py: a copy the `then` arm overwrites, moved into the `else` arm, with the later reuse of its source
//! split off. Complete for every argument; where the Python raises the answer is `ni`.
use super::integer_repair_support::{edit, view, INTEGER};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, slice_from};
use super::cs;
use super::escape;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "else_arm_copy_split";
const LIMIT: usize = 6;
const ID: &str = r"[A-Za-z_]\w*";

fn txt(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { txt(&escape(t)) }
fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

/// `_match(text, at, opener)`: the position where the bracket opened at `at` closes (depth 0), else `None`.
fn matching(text: &[char], at: usize, opener: char) -> Option<usize> {
    let closer = if opener == '{' { '}' } else { ')' };
    let mut depth = 0i64;
    for position in at..text.len() {
        depth += (text[position] == opener) as i64;
        depth -= (text[position] == closer) as i64;
        if depth == 0 { return Some(position); }
    }
    None
}

/// `_statement(clean, at)`: `(end, then `{`, then `}`, where the else part starts)`.
fn statement(clean: &[char], at: usize) -> Option<(usize, usize, usize, Option<usize>)> {
    let head = re(r"if\s*\(").match_at(clean, at)?;
    let close = matching(clean, head[1].unwrap() - 1, '(');
    let block = match close { Some(c) => re(r"\s*\{").match_at(clean, c + 1), None => None }?;
    let opening = block[1].unwrap() - 1;
    let closing = matching(clean, opening, '{')?;
    let (mut stop, mut tail) = (closing + 1, None);
    let else_re = re(r"\s*else\b\s*");
    loop {
        let Some(other) = else_re.match_at(clean, stop) else { return Some((stop, opening, closing, tail)) };
        if tail.is_none() { tail = other[0]; }
        let oe = other[1].unwrap();
        if clean[oe..].starts_with(&['i', 'f']) {
            let sub = statement(clean, oe)?;
            stop = sub.0;
            continue;
        }
        if clean.get(oe) != Some(&'{') { return None; }
        stop = matching(clean, oe, '{')? + 1;
    }
}

/// `_refs(clean, name, lo, hi)`.
fn refs(clean: &[char], name: &[char], lo: usize, hi: usize) -> Vec<usize> {
    re(&format!(r"(?<![\w.]){}\b", esc(name))).find_all(slice(clean, lo, hi)).iter().map(|m| lo + m[0].unwrap()).collect()
}

fn word_in(name: &[char], t: &[char]) -> bool { re(&format!(r"\b{}\b", esc(name))).search(t, 0).is_some() }

/// `variants(source, name)`; `None` when the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let copy = re_m(&format!(r"^([ \t]*)({ID})[ \t]*=[ \t]*({ID})[ \t]*;[ \t]*\n([ \t]*)(?=if[ \t]*\()"));
    let decl = re_m(&format!(r"^([ \t]*)({INTEGER})\s+({ID}(?:\s*,\s*{ID})*)\s*;[ \t]*$"));
    let id = re(ID);
    let decls: Vec<Caps> = finditer(&decl, clean, part.opening + 1, part.end);
    let mut locals: Vec<Text> = vec![];
    for d in &decls {
        for m in id.find_all(group(clean, d, 3)) {
            locals.push(group(group(clean, d, 3), &m, 0).to_vec());
        }
    }
    let mut out: Vec<Text> = vec![];
    for hit in finditer(&copy, clean, part.opening + 1, part.end) {
        let (y, x) = (group(clean, &hit, 2), group(clean, &hit, 3));
        if y == x || !locals.iter().any(|l| l == y) { continue; }
        let hit_end = hit[1].unwrap();
        let Some((stop, opening, closing, tail)) = statement(clean, hit_end) else { continue };
        let Some(tail) = tail else { continue };
        let inner = refs(clean, y, opening, closing);
        let assigned = match inner.first() {
            Some(&i) => re(&format!(r"{}\s*=(?!=)([^;]*);", esc(y))).match_at(clean, i),
            None => None,
        };
        let Some(assigned) = assigned else { continue };
        if word_in(y, group(clean, &assigned, 1)) { continue; }
        if re(&format!(r"(?<![\w.]){}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", esc(x))).search(slice(clean, hit_end, closing), 0).is_some() { continue; }
        let indent = group(clean, &hit, 1);
        let Some(other) = re(r"\s*else\s*").match_at(clean, tail) else { return None };
        let oe = other[1].unwrap();
        let ind = txt(indent);
        let (ys, xs) = (txt(y), txt(x));
        let mut sink: Vec<(usize, usize, Text)> = if clean.get(oe) == Some(&'{') {
            vec![(oe + 1, oe + 1, cs(&format!("\n{ind}    {ys} = {xs};")))]
        } else {
            let nested = txt(slice(source, oe, stop)).replace('\n', "\n    ");
            vec![(oe, stop, cs(&format!("{{\n{ind}    {ys} = {xs};\n{ind}    {nested}\n{ind}}}")))]
        };
        sink.push((hit[0].unwrap(), hit_end, group(clean, &hit, 4).to_vec()));
        let after = refs(clean, x, stop, part.end);
        let mut split: Option<Vec<(usize, usize, Text)>> = None;
        if let Some(&first) = after.first() {
            let ls = clean[..first].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let line = &clean[ls..first];
            let assign = re(&format!(r"{}\s*=(?!=)([^;]*);", esc(x))).match_at(clean, first);
            let declared: Vec<&Caps> = decls.iter().filter(|d| word_in(x, group(clean, d, 3))).collect();
            if rstrip(super::pattern_repairs::lstrip(line)).is_empty() && !declared.is_empty() {
                if let Some(assign) = assign {
                    if !word_in(x, group(clean, &assign, 1)) {
                        let mut fresh = format!("{xs}_next");
                        let mut number = 0;
                        while word_in(&cs(&fresh), clean) { number += 1; fresh = format!("{xs}_next{number}"); }
                        let mut sp: Vec<(usize, usize, Text)> = after.iter().map(|&at| (at, at + x.len(), cs(&fresh))).collect();
                        let ty = txt(group(clean, declared[declared.len() - 1], 2));
                        sp.push((part.opening + 1, part.opening + 1, cs(&format!("\n    {ty} {fresh};"))));
                        split = Some(sp);
                    }
                }
            }
        }
        if let Some(sp) = &split {
            let mut all = sink.clone();
            all.extend(sp.iter().cloned());
            out.push(edit(source, &all));
        }
        out.push(edit(source, &sink));
        if let Some(sp) = &split { out.push(edit(source, sp)); }
    }
    let mut seen: Vec<Text> = vec![];
    for t in out { if !seen.contains(&t) { seen.push(t); } }
    let _ = slice_from;
    Some(seen.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_arm_copy_split.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
