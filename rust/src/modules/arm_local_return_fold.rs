//! arm_local_return_fold.py: chained constant stores split, arm-local floats, identical returns collapsed and the packed
//! return folded. Complete for every argument (`variants(source, name)`, plus each step by its Python name).
use super::csource::{blank, find};
use super::pattern_repairs::{close, re, re_m};
use super::wave3_m_util::{finditer, grp};
use super::cs;
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const CHAIN: &str = "chained_constant_store_split";
const ARM: &str = "arm_local_split";
const FOLD: &str = "packed_return_fold";
const COLLAPSE: &str = "identical_return_collapse";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPES: &str = r"(?:f32|f64|float|double|s32|u32|s16|u16|s8|u8|int)";

type Out = Vec<(&'static str, Text)>;

fn t(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(x: &[char], a: usize, b: usize) -> &[char] {
    let b = b.min(x.len());
    if a >= b { &[] } else { &x[a..b] }
}
fn s_of(x: &[char]) -> String {
    x.iter().collect()
}

struct M<'a> {
    re: Regex,
    c: Caps,
    t: &'a [char],
}
impl<'a> M<'a> {
    fn g(&self, n: &str) -> &'a [char] {
        grp(self.t, &self.c, self.re.names[n]).unwrap()
    }
    fn s(&self) -> usize {
        self.c[0].unwrap()
    }
    fn e(&self) -> usize {
        self.c[1].unwrap()
    }
}
fn find_in<'a>(r: &Regex, text: &'a [char], pos: usize, end: usize) -> Vec<M<'a>> {
    finditer(r, text, pos, end).into_iter().map(|c| M { re: r.clone(), c, t: text }).collect()
}

/// `_body(source, name)`: (clean, opening, end).
fn body(source: &[char], name: &[char]) -> Option<(Text, usize, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}')?;
    Some((clean, opening, end))
}

fn chain_variants(source: &[char], name: &[char]) -> Out {
    let Some((clean, opening, end)) = body(source, name) else { return vec![] };
    let pat = re(&format!(r"(?P<a>{IDENT})\s*=\s*\(\s*(?P<b>{IDENT})\s*=\s*(?P<c>-?[\d.]+f?)\s*\)\s*;"));
    let found = find_in(&pat, &clean, opening, end);
    if found.is_empty() {
        return vec![];
    }
    let mut text = source.to_vec();
    for m in found.iter().rev() {
        let repl = t(&[m.g("b"), &cs(" = "), m.g("c"), &cs(";\n    "), m.g("a"), &cs(" = "), m.g("c"), &cs(";")]);
        text = t(&[sl(&text, 0, m.s()), &repl, sl(&text, m.e(), text.len())]);
    }
    vec![(CHAIN, text)]
}

/// `_python_blocks(clean, opening, end)`.
fn blocks(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut starts) = (vec![], 0i64, vec![]);
    for pos in opening..end {
        match clean[pos] {
            '{' => {
                depth += 1;
                starts.push(pos);
            }
            '}' => {
                let start = starts.pop().unwrap();
                if depth == 2 {
                    out.push((start, pos + 1));
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    out.sort();
    out
}

fn count(x: &[char], c: char) -> usize {
    x.iter().filter(|&&y| y == c).count()
}

fn sub_all(pattern: &Regex, text: &[char], repl: &[char]) -> Text {
    let mut out = vec![];
    let mut last = 0;
    for m in pattern.find_all(text) {
        out.extend_from_slice(&text[last..m[0].unwrap()]);
        out.extend_from_slice(repl);
        last = m[1].unwrap();
    }
    out.extend_from_slice(&text[last..]);
    out
}

fn split_arm(source: &[char], name: &[char], var: &[char]) -> Option<Text> {
    let (clean, opening, end) = body(source, name)?;
    let bl = blocks(&clean, opening, end);
    let v = s_of(var);
    let decl = re_m(&format!(r"^[ \t]*(?P<t>{TYPES})\s+{v}\s*;"));
    let found = find_in(&decl, &clean, opening, end).into_iter().next()?;
    let fs = found.s();
    if count(sl(&clean, opening, fs), '{') != count(sl(&clean, opening, fs), '}') + 1 {
        return None;
    }
    let word = re(&format!(r"(?<![\w.>]){v}\b"));
    let assign = re(r"\s*=(?!=)");
    let mut first_sets = vec![];
    for &(start, stop) in &bl {
        let inner = sl(&clean, start + 1, stop);
        if let Some(m) = word.search(inner, 0) {
            if assign.match_at(sl(&clean, start + 1 + m[1].unwrap(), stop), 0).is_some() {
                first_sets.push((start, stop));
            }
        }
    }
    if first_sets.is_empty() {
        return None;
    }
    let (start, stop) = first_sets[0];
    let fresh = format!("{v}_arm");
    if re(&format!(r"\b{fresh}\b")).search(&clean, 0).is_some() {
        return None;
    }
    let region = sl(&clean, stop, end.saturating_sub(1));
    let outside: Vec<Caps> = finditer(&word, region, 0, region.len())
        .into_iter()
        .filter(|m| !first_sets.iter().any(|&(a, b)| a <= stop + m[0].unwrap() && stop + m[0].unwrap() < b))
        .collect();
    if let Some(o) = outside.first() {
        if assign.match_at(sl(&clean, stop + o[1].unwrap(), end), 0).is_none() {
            return None;
        }
    } else if first_sets.len() < 2 {
        return None;
    }
    let inner = sl(source, start + 1, stop.saturating_sub(1));
    let renamed = sub_all(&word, inner, &cs(&fresh));
    let ws = renamed.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
    let lead: Text = renamed[..ws].iter().skip_while(|&&c| c == '\n').copied().collect();
    let indent = if lead.is_empty() { cs("    ") } else { lead };
    let ty = found.g("t");
    let renamed = t(&[&cs("\n"), &indent, ty, &cs(" "), &cs(&fresh), &cs(";"), &renamed]);
    Some(t(&[sl(source, 0, start + 1), &renamed, sl(source, stop.saturating_sub(1), source.len())]))
}

fn arm_variants(source: &[char], name: &[char]) -> Out {
    let Some((clean, opening, end)) = body(source, name) else { return vec![] };
    let region = sl(&clean, opening, end);
    let names: Vec<Text> = re_m(&format!(r"^[ \t]*{TYPES}\s+({IDENT})\s*;"))
        .find_all(region)
        .iter()
        .map(|m| grp(region, m, 1).unwrap().to_vec())
        .collect();
    let (mut out, mut everything) = (vec![], source.to_vec());
    for var in &names {
        if let Some(one) = split_arm(source, name, var) {
            out.push((ARM, one));
        }
        if let Some(more) = split_arm(&everything, name, var) {
            everything = more;
        }
    }
    if everything != source && out.len() > 1 {
        out.push((ARM, everything));
    }
    out.truncate(LIMIT);
    out
}

fn fold_variants(source: &[char], name: &[char]) -> Out {
    let Some((clean, opening, end)) = body(source, name) else { return vec![] };
    let pat = re(&format!(
        r"(?P<d1>[ \t]*)(?P<t>{TYPES})\s+(?P<a>{IDENT})\s*=\s*(?P<ea>[^;]+);\s*(?P<d2>[ \t]*)(?P=t)\s+(?P<b>{IDENT})\s*=\s*(?P<eb>[^;]+);\s*return\s*\(\(\s*(?P=a)\s*&\s*(?P<m>0x[0-9A-Fa-f]+|\d+)\s*\)\s*<<\s*(?P<s>\d+)\s*\)\s*\|\s*\(\s*(?P=b)\s*&\s*(?P=m)\s*\)\s*;"
    ));
    let Some(m) = find_in(&pat, &clean, opening, end).into_iter().next() else { return vec![] };
    let ind: Text = if m.g("d1").is_empty() { cs("    ") } else { m.g("d1").to_vec() };
    let (ty, a, b, mm, s) = (m.g("t"), m.g("a"), m.g("b"), m.g("m"), m.g("s"));
    let head = t(&[&ind, ty, &cs(" "), a, &cs(" = "), m.g("ea"), &cs(";\n"), &ind, ty, &cs(" "), b, &cs(" = "), m.g("eb"), &cs(";\n")]);
    let barrier = t(&[&ind, &cs("do { } while (0);\n")]);
    let fold = t(&[
        &ind, a, &cs(" = ("), a, &cs(" & "), mm, &cs(") << "), s, &cs(";\n"), &ind, &cs("return "), a, &cs(" | ("), b, &cs(" & "), mm, &cs(");"),
    ]);
    let plain = t(&[&ind, &cs("return (("), a, &cs(" & "), mm, &cs(") << "), s, &cs(") | ("), b, &cs(" & "), mm, &cs(");")]);
    let mut out = vec![];
    for tail in [t(&[&barrier, &fold]), t(&[&barrier, &plain]), fold.clone()] {
        let new = t(&[&head, &tail]);
        out.push((FOLD, t(&[sl(source, 0, m.s()), &new, sl(source, m.e(), source.len())])));
    }
    out
}

fn collapse_variants(source: &[char], name: &[char]) -> Out {
    let Some((clean, opening, end)) = body(source, name) else { return vec![] };
    let pat = re(&format!(
        r"if\s*\(\s*!?{IDENT}\s*\)\s*\{{\s*return\s+(?P<e>[^;{{}}]+);\s*\}}\s*else\s*\{{\s*return\s+(?P=e)\s*;\s*\}}"
    ));
    let Some(m) = find_in(&pat, &clean, opening, end).into_iter().next() else { return vec![] };
    vec![(COLLAPSE, t(&[sl(source, 0, m.s()), &cs("return "), m.g("e"), &cs(";"), sl(source, m.e(), source.len())]))]
}

fn combined(source: &[char], name: &[char]) -> Out {
    let mut text = source.to_vec();
    for step in [chain_variants, collapse_variants] {
        if let Some(f) = step(&text, name).into_iter().next() {
            text = f.1;
        }
    }
    if let Some(f) = arm_variants(&text, name).into_iter().last() {
        text = f.1;
    }
    if let Some(f) = fold_variants(&text, name).into_iter().next() {
        text = f.1;
    }
    if text != source { vec![(FOLD, text)] } else { vec![] }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out = combined(source, name);
    for step in [chain_variants, arm_variants, collapse_variants, fold_variants] {
        out.extend(step(source, name));
    }
    for (_, collapsed) in collapse_variants(source, name) {
        out.extend(fold_variants(&collapsed, name));
    }
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    seen.insert(source.to_vec());
    let mut unique = vec![];
    for (family, text) in out {
        if seen.insert(text.clone()) {
            unique.push((cs(family), text));
        }
    }
    unique.truncate(LIMIT * 4);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |r: Out| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "arm_local_return_fold.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "arm_local_return_fold.chain_variants" => Some(out(chain_variants(&text(a[0]), &text(a[1])))),
        "arm_local_return_fold.arm_variants" => Some(out(arm_variants(&text(a[0]), &text(a[1])))),
        "arm_local_return_fold.fold_variants" => Some(out(fold_variants(&text(a[0]), &text(a[1])))),
        "arm_local_return_fold.collapse_variants" => Some(out(collapse_variants(&text(a[0]), &text(a[1])))),
        "arm_local_return_fold.combined" => Some(out(combined(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
