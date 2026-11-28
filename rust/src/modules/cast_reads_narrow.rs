//! cast_reads_narrow.py: a word local that is only ever read through one narrow cast, declared that narrow.
//! Texts are `&[char]`, every index a code-point offset.
use super::csource::{blank, find, find_char};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, splice, Edit};
use super::{cs, escape};

const FAMILY: &str = "cast_reads_narrow";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `_uses(clean, var, start, end, decl)`: `(kind, [(start, end) of each cast read])` when every use of `var` allows the
/// narrow type, else `None`. `decl` is the declaration's `(start, end)`.
fn uses(clean: &[char], var: &str, start: usize, end: usize, decl: (usize, usize)) -> Option<(Text, Vec<(usize, usize)>)> {
    let head = slice(clean, 0, end);
    let cast = re(&format!(
        r"\(\s*(s16|u16|s8|u8)\s*\)\s*{var}\b(?!\s*(?:\[|\.|->|\+\+|--|\(|(?:<<|>>|[-+*/%&|^])?=(?!=)))"));
    let mut kinds: Vec<Text> = vec![];
    let mut reads = vec![];
    for hit in finditer(&cast, head, 0, head.len()) {
        let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
        if a >= start {
            let k = group(head, &hit, 1).to_vec();
            if !kinds.contains(&k) { kinds.push(k); }
            reads.push((a, b));
        }
    }
    if kinds.len() != 1 { return None; }
    let mut writes = 0;
    let word = re(&format!(r"(?<![\w.>]){var}\b"));
    let incdec = re(r"\s*;");
    let plain = re(r"\s*(?:(?:[-+&|^])?=(?!=)|(?:\+\+|--)\s*;)");
    let else_end = re(r"\belse$");
    for hit in finditer(&word, head, 0, head.len()) {
        let (at, hend) = (hit[0].unwrap(), hit[1].unwrap());
        if at < start || (decl.0 <= at && at < decl.1) || reads.iter().any(|&(a, b)| a <= at && at < b) { continue; }
        let mut before = super::pattern_repairs::rstrip(slice(clean, start - 1, at)).to_vec();
        let written;
        if before.ends_with(&['+', '+']) || before.ends_with(&['-', '-']) {
            before.truncate(before.len() - 2);
            before = super::pattern_repairs::rstrip(&before).to_vec();
            written = incdec.match_at(slice(clean, hend, end), 0).is_some();
        } else {
            written = plain.match_at(slice(clean, hend, end), 0).is_some();
        }
        let last_ok = matches!(before.last(), Some(';' | '{' | '}' | ')' | ':'));
        if !written || !(last_ok || else_end.search(&before, 0).is_some()) { return None; }
        writes += 1;
    }
    if writes > 0 { Some((kinds.pop().unwrap(), reads)) } else { None }
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut sorted = edits.to_vec();
    sorted.sort();
    sorted.reverse();
    splice(source.to_vec(), &sorted)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = find_char(&clean[..span.1.min(clean.len())], '{', span.0);
    let end = if opening >= 0 { close(&clean, opening as usize, '{', '}') } else { None };
    let Some(end) = end else { return vec![] };
    let opening = opening as usize;
    if re(r"#|\b(?:asm|__asm__)\b").search(slice(&clean, opening, end), 0).is_some() { return vec![]; }
    let mut plans: Vec<Vec<Edit>> = vec![];
    let mut seen: Vec<Text> = vec![];
    let decl_re = re(&format!(r"(?<=[;{{}}])(\s*)(s32|u32|int|signed\s+int|unsigned\s+int|unsigned)\s+({IDENT})\s*;"));
    let region = slice(&clean, 0, end);
    for decl in finditer(&decl_re, region, opening, end) {
        let var = group(region, &decl, 3).to_vec();
        let v = esc(&var);
        let body = slice(&clean, opening, end);
        let declarations = re(&format!(
            r"(?:\b(?:[su](?:8|16|32)|int|unsigned|char|short|float|double|f32|f64)|\*)\s+\*?\s*{v}\s*[;=,\[]")).find_all(body).len();
        if seen.contains(&var) || declarations != 1 || re(&format!(r"(?<![&\w\])])&\s*{v}\b")).search(body, 0).is_some() { continue; }
        seen.push(var.clone());
        let whole = (decl[0].unwrap(), decl[1].unwrap());
        if let Some((kind, reads)) = uses(&clean, &v, opening + 1, end, whole) {
            let mut plan: Vec<Edit> = vec![(decl[4].unwrap(), decl[5].unwrap(), kind)];
            plan.extend(reads.into_iter().map(|(a, b)| (a, b, var.clone())));
            plans.push(plan);
        }
    }
    let mut out: Vec<Text> = vec![];
    if plans.len() > 1 {
        let all: Vec<Edit> = plans.iter().flatten().cloned().collect();
        out.push(apply(source, &all));
    }
    for plan in &plans { out.push(apply(source, plan)); }
    let mut unique: Vec<Text> = vec![];
    for t in out { if !unique.contains(&t) { unique.push(t); } }
    let _ = slice_from;
    unique.into_iter().filter(|t| t != source).take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cast_reads_narrow.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
