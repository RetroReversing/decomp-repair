//! list_search_while.py: m2c's `goto` list walk that stops at a match, written as the `while` loop with a `break`.
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;
use crate::scan::py_isspace;

type Text = Vec<char>;

const ID: &str = r"[A-Za-z_]\w*";

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn slice(s: &[char], a: usize, b: usize) -> &[char] {
    let a = a.min(s.len());
    let b = b.min(s.len());
    if b < a { &[] } else { &s[a..b] }
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// (close index, index just past its line) of the block whose body starts at `start`, or None.
fn block_end(source: &[char], start: usize) -> Option<(usize, usize)> {
    let mut depth = 1;
    for i in start..source.len() {
        match source[i] {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => continue,
        }
        if depth == 0 {
            let line_end = source[i..].iter().position(|&c| c == '\n').map(|p| p + i);
            return Some((i, line_end.map_or(source.len(), |e| e + 1)));
        }
    }
    None
}

fn has_label(text: &[char], label: &[char]) -> bool {
    rx(&[&cs(r"\b"), &escape(label), &cs(r"\b")], 0).search(text, 0).is_some()
}

struct Walk {
    start: usize,
    /// the head's groups i0, p, n, link, x as the original source spelled them (a later rewrite works on other text)
    g: [Text; 5],
    body: Text,
    end: usize,
}

fn walks(source: &[char]) -> Vec<Walk> {
    let pat = format!(
        r"^([ \t]*)if \(({ID}) != NULL\) \{{\n({ID}):\n([ \t]*)({ID}) = ([^;\n]+);\n[ \t]*if \(\5 != ([^\n]+)\) \{{\n[ \t]*\2 = \5;\n[ \t]*if \(\2 != NULL\) \{{\n[ \t]*goto \3;\n[ \t]*\}}\n[ \t]*\}} else \{{\n"
    );
    let head = rx(&[&cs(&pat)], MULTILINE);
    let bc = rx(&[&cs(r"\b(?:break|continue)\b")], 0);
    let mut out = vec![];
    for h in head.find_all(source) {
        let (hs, he) = (h[0].unwrap(), h[1].unwrap());
        let Some((else_close, else_end)) = block_end(source, he) else { continue };
        let Some((outer_close, outer_end)) = block_end(source, else_end) else { continue };
        if slice(source, else_end, outer_close).iter().any(|&c| !py_isspace(c)) {
            continue;
        }
        let rf = source[..else_close].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let body = slice(source, he, rf);
        let label = grp(source, &h, 3);
        if bc.search(body, 0).is_some() || has_label(body, label) {
            continue;
        }
        let rest = join(&[&source[..hs], slice(source, outer_end, usize::MAX)]);
        if has_label(&rest, label) {
            continue;
        }
        let g = [1, 2, 5, 6, 7].map(|k| grp(source, &h, k).to_vec());
        out.push(Walk { start: hs, g, body: body.to_vec(), end: outer_end });
    }
    out
}

fn rewrite(source: &[char], w: &Walk) -> Text {
    let (i0, p, n) = (&w.g[0][..], &w.g[1][..], &w.g[2][..]);
    let step: Text = join(&[i0, &cs("    ")]);
    let lines: Vec<&[char]> = w.body.split(|&c| c == '\n').filter(|l| l.iter().any(|&c| !py_isspace(c))).collect();
    let indent_of = |l: &[char]| l.iter().position(|&c| !py_isspace(c)).unwrap_or(l.len());
    let margin = lines.iter().map(|l| indent_of(l)).min().unwrap_or(0);
    let mut inner: Text = vec![];
    for l in &lines {
        inner.extend(join(&[&step, &cs("    "), slice(l, margin, usize::MAX), &cs("\n")]));
    }
    let text = join(&[
        i0, &cs("while ("), p, &cs(" != NULL) {\n"),
        &step, n, &cs(" = "), &w.g[3][..], &cs(";\n"),
        &step, &cs("if ("), n, &cs(" == "), &w.g[4][..], &cs(") {\n"),
        &inner,
        &step, &cs("    break;\n"),
        &step, &cs("}\n"),
        &step, p, &cs(" = "), n, &cs(";\n"),
        i0, &cs("}\n"),
    ]);
    join(&[slice(source, 0, w.start), &text, slice(source, w.end, usize::MAX)])
}

pub fn variants(source: &[char]) -> Vec<(Text, Text)> {
    let ws = walks(source);
    let fam = cs("list_search_while");
    let mut result: Vec<(Text, Text)> = ws.iter().map(|w| (fam.clone(), rewrite(source, w))).collect();
    if ws.len() > 1 {
        let mut text = source.to_vec();
        for w in ws.iter().rev() {
            text = rewrite(&text, w);
        }
        result.push((fam, text));
    }
    result.truncate(8);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "list_search_while.variants" => Some(list(&variants(&text(a[0])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
