//! walk_exit_global_reload.py: a list walk's exit that reads the global it started from again (`v = G;` written once more
//! before the first `if` after the loop). `variants(source, name, asm)`; `asm` empty or absent: not checked.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m};
use super::wave3_m_util::strip;
use super::{escape, fmt};

type Text = Vec<char>;
const IDENT: &str = r"[A-Za-z_]\w*";
const FAMILY: &str = "walk_exit_global_reload";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `_statement_end(clean, i)`: just past the loop (or `if` holding a loop) starting at `i`, `None` for anything else.
fn statement_end(clean: &[char], i: usize) -> Option<usize> {
    if let Some(d) = re(r"do\s*\{").match_at(clean, i) {
        let end = close(clean, d[1].unwrap() - 1, '{', '}')?;
        let tail = re(r"\s*while\s*\(").match_at(clean, end)?;
        let stop = close_paren(clean, tail[1].unwrap() - 1)?;
        let semi = re(r"\s*;").match_at(clean, stop)?;
        return semi[1];
    }
    let head = re(r"while\s*\(").match_at(clean, i).or_else(|| re(r"if\s*\(").match_at(clean, i))?;
    let stop = close_paren(clean, head[1].unwrap() - 1)?;
    let block = re(r"\s*\{").match_at(clean, stop)?;
    let end = close(clean, block[1].unwrap() - 1, '{', '}')?;
    if re(r"\s*else\b").match_at(clean, end).is_some() {
        return None;
    }
    Some(end)
}

fn reads(clean: &[char], g: &[char]) -> usize {
    re(&format!(r"\b{}\b(?!\s*=(?!=))", esc(g))).find_all(clean).len()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = s1.min(clean.len());
    let opening = (s0..hi).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let outside = &clean[..s0];
    let body = &clean[opening..end];
    let mut kids: Vec<Text> = vec![];
    let assign = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*({IDENT})\s*;"));
    for m in finditer(&assign, &clean, opening, end) {
        let (v, g) = (group(&clean, &m, 1), group(&clean, &m, 2));
        if v == g || re(&format!(r"\bextern\b[^;{{}}]*\b{}\b", esc(g))).search(outside, 0).is_none() {
            continue;
        }
        let local = re_m(&format!(
            r"^[ \t]*(?!return\b|else\b|goto\b){IDENT}[ \t]+\**[ \t]*{}\s*[;=\[]",
            esc(g)
        ));
        if local.search(body, 0).is_some() {
            continue;
        }
        let first = re(r"\s*").match_at(&clean, m[1].unwrap()).unwrap()[1].unwrap();
        let Some(stop) = statement_end(&clean, first) else { continue };
        let seg = &clean[first..stop.max(first).min(clean.len())];
        if re(&format!(r"\b{}\s*=(?!=)", esc(v))).search(seg, 0).is_none() {
            continue;
        }
        let after = re(r"\s*").match_at(&clean, stop).unwrap()[1].unwrap();
        let Some(test) = re(r"if\s*\(").match_at(&clean, after) else { continue };
        let Some(cond_end) = close_paren(&clean, test[1].unwrap() - 1) else { continue };
        let cond = &clean[test[1].unwrap()..cond_end];
        if re(&format!(r"\b{}\b", esc(v))).search(cond, 0).is_none() {
            continue;
        }
        if !asm.is_empty() {
            let loads = re(&format!(r"\blw\s+\$\w+\s*,\s*%lo\(\s*{}\s*\)", esc(g))).find_all(asm).len();
            if loads <= reads(body, g) {
                continue;
            }
        }
        let line = source[..after].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let between = &source[line..after];
        let indent: Text = if strip(between).is_empty() {
            between.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
        } else {
            vec![]
        };
        let mut k = source[..after].to_vec();
        k.extend_from_slice(v);
        k.extend(" = ".chars());
        k.extend_from_slice(g);
        k.extend(";\n".chars());
        k.extend_from_slice(&indent);
        k.extend_from_slice(&source[after..]);
        kids.push(k);
    }
    let mut uniq: Vec<Text> = vec![];
    for k in kids {
        if !uniq.contains(&k) {
            uniq.push(k);
        }
    }
    uniq.into_iter().filter(|k| k != source).take(LIMIT).map(|k| (FAMILY.to_string(), k)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use fmt::*;
    match name {
        "walk_exit_global_reload.variants" => {
            let asm = if a.len() < 3 || a[2] == "none" { vec![] } else { text(a[2]) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
