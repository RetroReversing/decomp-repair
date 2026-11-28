//! gbi_post_increment.py: m2c's one-command-at-a-time display-list writes written as libultra's `gfx++` macros.
//! `None` (keep the Python): the function's `{` is not found in its span, or its name is not found before it
//! (Python then slices with negative indexes), or a statement between a command's words is not an assignment
//! (Python raises `TypeError`).
use super::{cs, escape, rx};
use crate::modules::csource::{blank, find, rfind_char, rfind_str, strip, sub};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
const IDENT: &str = r"[A-Za-z_]\w*";
const GFX: &str = "typedef union { struct { unsigned int w0; unsigned int w1; } words; long long force_structure_alignment; } Gfx;\n";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn s(t: &[char]) -> String {
    t.iter().collect()
}
fn slice<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

/// `ASSIGN.fullmatch(text)`: (variable, expression).
fn assign(text: &[char]) -> Option<(Text, Text)> {
    let m = re(&format!(r"^({IDENT}) = (.+);\Z")).search(text, 0)?;
    Some((slice(text, &m, 1).to_vec(), slice(text, &m, 2).to_vec()))
}

fn word_in(text: &[char], temp: &[char], offset: usize) -> Option<Text> {
    let p = join(&[&cs(r"^M2C_FIELD\("), &escape(temp), &cs(&format!(r", [\w ]+\*+, {offset}\) = (.+);\Z"))]);
    let m = rx(&[&p], 0).search(text, 0)?;
    Some(slice(text, &m, 1).to_vec())
}

fn pure(text: &[char], temp: &[char], cursor: &[char]) -> bool {
    let Some((_, e)) = assign(text) else { return false };
    if rx(&[&cs(r"\b(?:"), &escape(temp), &cs("|"), &escape(cursor), &cs(r")\b")], 0).search(text, 0).is_some() {
        return false;
    }
    re(&format!(r"\b(?!sizeof|M2C_FIELD){IDENT}\s*\(")).search(&e, 0).is_none()
}

type Command = (usize, usize, usize, usize, Text, Text, Text);

fn commands(lines: &[Text], cursor: &[char]) -> Vec<Command> {
    let read_re = rx(&[&cs(&format!(r"^({IDENT}) = \*")), &escape(cursor), &cs(r";\Z")], 0);
    let mut out = vec![];
    for i in 0..lines.len().saturating_sub(3) {
        let Some(read) = read_re.search(&lines[i], 0) else { continue };
        let temp = slice(&lines[i], &read, 1).to_vec();
        if lines[i + 1] != join(&[&cs("*"), cursor, &cs(" = "), &temp, &cs(" + 8;")]) {
            continue;
        }
        let mut words: [Option<Text>; 2] = [None, None];
        let mut at = [0usize; 2];
        for j in i + 2..lines.len() {
            let mut broke = false;
            for (n, offset) in [0usize, 4].into_iter().enumerate() {
                let value = word_in(&lines[j], &temp, offset);
                if let Some(v) = value {
                    if words[n].is_none() {
                        words[n] = Some(v);
                        at[n] = j;
                        broke = true;
                        break;
                    }
                }
            }
            if !broke && !pure(&lines[j], &temp, cursor) {
                break;
            }
            if words[0].is_some() && words[1].is_some() {
                break;
            }
        }
        if words[0].is_some() && words[1].is_some() && at[0] < at[1] {
            out.push((i, i + 1, at[0], at[1], temp, words[0].clone().unwrap(), words[1].clone().unwrap()));
        }
    }
    out
}

fn word_re(name: &[char]) -> Regex {
    rx(&[&cs(r"\b"), &escape(name), &cs(r"\b")], 0)
}

fn shared(lines: &[Text]) -> Vec<Text> {
    let mut lines: Vec<Text> = lines.to_vec();
    let mut at = 0;
    let simple = re(r"^[\w\s()+\-<>&|^]*\Z");
    let field = re(r"\s*M2C_FIELD\([^=]*\) = ");
    let ident = re(&format!(r"\b{IDENT}\b"));
    while at < lines.len() {
        let found = assign(strip(&lines[at]));
        at += 1;
        let Some((name, value)) = found else { continue };
        if simple.search(&value, 0).is_none() {
            continue;
        }
        let word = word_re(&name);
        let decl = rx(&[&cs(r"^[\w ]+\*? ?"), &escape(&name), &cs(r";\Z")], 0);
        let uses: Vec<usize> = (0..lines.len())
            .filter(|&k| k != at - 1 && word.search(&lines[k], 0).is_some() && decl.search(strip(&lines[k]), 0).is_none())
            .collect();
        if uses.is_empty() || uses[0] < at || !uses.iter().all(|&k| field.match_at(&lines[k], 0).is_some()) {
            continue;
        }
        let skip = ["s32", "u32", "s16", "u16", "s8", "u8"];
        let operands: BTreeSet<Text> = ident.find_all(&value).iter().map(|m| value[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let operands: Vec<String> = operands.iter().map(|o| s(o)).filter(|o| !skip.contains(&o.as_str())).collect();
        if !operands.is_empty() {
            let alt = operands.join("|");
            let changed = re(&format!(r"\b(?:{alt})\b\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|\b(?:{alt})\b\s*(?:\+\+|--)"));
            if lines[at.min(lines.len())..uses[uses.len() - 1].max(at.min(lines.len()))].iter().any(|l| changed.search(l, 0).is_some()) {
                continue;
            }
        }
        let repl = join(&[&cs("("), &value, &cs(")")]);
        for &k in &uses {
            lines[k] = sub(&word, &lines[k], &repl);
        }
        lines.remove(at - 1);
        at -= 1;
    }
    lines
}

fn block(indent: &[char], cursor: &[char], w0: &[char], w1: &[char]) -> Text {
    join(&[
        indent, &cs("{ Gfx *_g = (Gfx *)((*(Gfx **)"), cursor, &cs(")++); _g->words.w0 = ("), w0,
        &cs("); _g->words.w1 = (unsigned int)("), w1, &cs("); }"),
    ])
}

fn rewrite(lines: &[Text], cmds: &[Command], cursor: &[char], clean: &[char], inline: bool) -> Option<Vec<Text>> {
    let mut dropped: BTreeSet<usize> = BTreeSet::new();
    let mut placed: Vec<(usize, Text)> = vec![];
    for (read, advance, first, second, _, w0, w1) in cmds {
        let (mut w0, mut w1) = (w0.clone(), w1.clone());
        let mut taken = vec![];
        let mut wh = *second;
        if inline {
            let between: Vec<usize> = (advance + 1..*second).filter(|k| k != first).collect();
            for &k in between.iter().rev() {
                let (name, e) = assign(strip(&lines[k]))?;
                let w = word_re(&name);
                let both = join(&[&w0, &cs("|"), &w1]);
                let uses = w.find_all(&both).len();
                if uses == 0 || w.find_all(clean).len() != uses + 2 {
                    break;
                }
                let value = join(&[&cs("("), &e, &cs(")")]);
                w0 = sub(&w, &w0, &value);
                w1 = sub(&w, &w1, &value);
                taken.push(k);
            }
            if taken.len() == between.len() {
                wh = *read;
            }
        }
        let indent: Text = lines[*read].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        dropped.extend([*read, *advance, *first, *second]);
        dropped.extend(taken);
        let b = block(&indent, cursor, &w0, &w1);
        match placed.iter_mut().find(|(k, _)| *k == wh) {
            Some(p) => p.1 = b,
            None => placed.push((wh, b)),
        }
    }
    Some(
        lines
            .iter()
            .enumerate()
            .filter_map(|(k, line)| match placed.iter().find(|(p, _)| *p == k) {
                Some((_, b)) => Some(b.clone()),
                None if !dropped.contains(&k) => Some(line.clone()),
                None => None,
            })
            .collect(),
    )
}

fn joined(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    if name.is_empty() {
        return None;
    }
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = clean[span.0..span.1].iter().position(|&c| c == '{')? + span.0;
    let nm = rfind_str(&clean, name, opening);
    if nm < 0 {
        return None;
    }
    let head_start = (rfind_char(&clean, '\n', nm as usize) + 1) as usize;
    let head = &clean[head_start..opening];
    let body = &source[opening..span.1];
    let start = (rfind_char(source, '\n', nm as usize) + 1) as usize;
    let typedef_seen = re(r"\}\s*Gfx\s*;").search(&join(&[header, &source[..opening]]), 0).is_some();
    let param = re(&format!(r"(?:void|s32|u32|int|Gfx)\s*\*\s*\*\s*({IDENT})\s*(?=[,)])"));
    let mut result: Vec<(Text, Text)> = vec![];
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    for p in param.find_all(head) {
        let cursor = slice(head, &p, 1).to_vec();
        for (inline, sh) in [(false, false), (true, false), (true, true)] {
            let mut lines: Vec<Text> = body.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
            if sh {
                lines = shared(&lines);
            }
            let stripped: Vec<Text> = lines.iter().map(|l| strip(l).to_vec()).collect();
            let cmds = commands(&stripped, &cursor);
            if cmds.is_empty() {
                break;
            }
            let text = joined(&rewrite(&lines, &cmds, &cursor, &joined(&lines), inline)?);
            if !seen.insert(text.clone()) {
                continue;
            }
            let td = if typedef_seen { vec![] } else { cs(GFX) };
            result.push((cs("gbi_post_increment"), join(&[&source[..start], &td, &source[start..opening], &text, &source[span.1..]])));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gbi_post_increment.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]))?;
            Some(list(&r, |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)])))
        }
        _ => None,
    }
}
