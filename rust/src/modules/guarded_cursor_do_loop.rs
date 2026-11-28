//! guarded_cursor_do_loop.py: a `for` loop that steps pointers started just before it, written as the guarded `do { } while`.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::csource::rfind_char;
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, span, Edit};
use crate::pyre::Regex;
use crate::scan::py_isspace;

const FAMILY: &str = "guarded_cursor_do_loop";
type S = Vec<char>;

fn chars(s: &str) -> S {
    s.chars().collect()
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

/// `_split(text)`: the top-level comma pieces, each stripped.
fn split(text: &[char]) -> Vec<S> {
    let (mut parts, mut depth, mut start) = (vec![], 0i64, 0);
    for (at, &c) in text.iter().enumerate() {
        depth += i64::from("([{".contains(c)) - i64::from(")]}".contains(c));
        if c == ',' && depth == 0 {
            parts.push(strip(&text[start..at]).to_vec());
            start = at + 1;
        }
    }
    parts.push(strip(&text[start..]).to_vec());
    parts
}

fn gn(r: &Regex, t: &[char], m: &[Option<usize>], n: &str) -> Option<S> {
    let k = r.names[n];
    m[2 * k].map(|a| t[a..m[2 * k + 1].unwrap()].to_vec())
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let for_re = re(r"\bfor\s*\(");
    let step = re(&format!(r"(?:(?P<a>{IDENT})\s*(?:\+\+|\+=\s*{NUMBER})|\+\+\s*(?P<b>{IDENT}))$"));
    let decl = re_m(&format!(r"^(?P<lead>[ \t]*)(?P<type>(?:\w+[ \t]+)+\**[ \t]*)(?P<v>{IDENT})[ \t]*=[ \t]*(?P<init>[^;\n]+);[ \t]*\n"));
    let init_re = re(&format!(r"\s*(?P<c>{IDENT})\s*=\s*0\s*\Z"));
    let mut out = vec![];
    for hit in finditer(&for_re, clean, part.opening + 1, part.end) {
        let h_end = hit[1].unwrap();
        let Some(shut) = close_paren(clean, h_end - 1) else { continue };
        let inner = slice(clean, h_end, shut - 1);
        let pieces: Vec<&[char]> = inner.split(|&c| c == ';').collect();
        if pieces.len() != 3 {
            continue;
        }
        let Some(init) = init_re.match_at(pieces[0], 0) else { continue };
        let steps = split(pieces[2]);
        let stepped: Vec<Option<Vec<Option<usize>>>> = steps.iter().map(|s| step.match_at(s, 0)).collect();
        if stepped.iter().any(|m| m.is_none()) || steps.len() < 2 {
            continue;
        }
        let counter = gn(&init_re, pieces[0], &init, "c").unwrap();
        let mut names: Vec<S> = vec![];
        for (s, m) in steps.iter().zip(&stepped) {
            let m = m.as_ref().unwrap();
            names.push(gn(&step, s, m, "a").or_else(|| gn(&step, s, m, "b")).unwrap());
        }
        let mut uniq = names.clone();
        uniq.sort();
        uniq.dedup();
        if !names.contains(&counter) || uniq.len() != names.len() {
            continue;
        }
        let cond = strip(pieces[1]);
        let body_open = re(r"\s*\{").match_at(&clean[shut.min(clean.len())..], 0);
        let (true, Some(body_open)) = (!cond.is_empty(), body_open) else { continue };
        let open_at = shut + body_open[1].unwrap() - 1;
        let end = close(clean, open_at, '{', '}');
        let Some(end) = end else { continue };
        if re_m(r"\b(?:continue|goto)\b|^\s*\w+\s*:(?!:)").search(slice(clean, open_at, end), 0).is_some() {
            continue;
        }
        let before = &clean[..hit[0].unwrap()];
        let mut starts: Vec<Vec<Option<usize>>> = vec![];
        let mut at = rstrip_tabs(before);
        let mut found = finditer(&decl, before, part.opening + 1, before.len());
        found.reverse();
        for d in found {
            if d[1].unwrap() != at {
                break;
            }
            at = d[0].unwrap();
            starts.push(d);
        }
        starts.reverse();
        let mut cursors: Vec<S> = starts.iter().map(|d| gn(&decl, before, d, "v").unwrap()).collect();
        cursors.sort();
        cursors.dedup();
        let mut wanted: Vec<S> = names.iter().filter(|n| **n != counter).cloned().collect();
        wanted.sort();
        wanted.dedup();
        if starts.is_empty() || cursors != wanted {
            continue;
        }
        let ls = rfind_char(source, '\n', hit[0].unwrap()) + 1;
        let indent: S = source[ls as usize..].iter().take_while(|&&c| c == ' ' || c == '\t').cloned().collect();
        let mut edits: Vec<Edit> = vec![];
        let mut assigns: S = vec![];
        for d in &starts {
            let ty = gn(&decl, before, d, "type").unwrap();
            let kind = rstrip(&ty).to_vec();
            let v = gn(&decl, before, d, "v").unwrap();
            let mut t = gn(&decl, before, d, "lead").unwrap();
            t.extend_from_slice(&kind);
            if kind.last() != Some(&'*') {
                t.push(' ');
            }
            t.extend_from_slice(&v);
            t.extend(chars(";\n"));
            edits.push((d[0].unwrap(), d[1].unwrap(), t));
            let (i0, i1) = span(d, decl.names["init"]);
            assigns.extend_from_slice(&indent);
            assigns.extend(chars("  "));
            assigns.extend_from_slice(&v);
            assigns.extend(chars(" = "));
            assigns.extend_from_slice(strip(&source[i0..i1]));
            assigns.extend(chars(";\n"));
        }
        let (l0, l1) = (pieces[0].len(), pieces[1].len());
        let test = strip(slice(source, h_end + l0 + 1, h_end + l0 + 1 + l1)).to_vec();
        let step_raw = slice(source, h_end + l0 + l1 + 2, shut - 1);
        let step_text: S = {
            let mut parts: Vec<S> = vec![];
            for s in step_raw.split(|&c| c == ',') {
                let mut p = strip(s).to_vec();
                p.push(';');
                parts.push(p);
            }
            parts.join(&' ')
        };
        let mut head = counter.clone();
        head.extend(chars(" = 0;\n"));
        head.extend_from_slice(&indent);
        head.extend(chars("if ("));
        head.extend_from_slice(&test);
        head.extend(chars(")\n"));
        head.extend_from_slice(&indent);
        head.extend(chars("{\n"));
        head.extend_from_slice(&assigns);
        head.extend_from_slice(&indent);
        head.extend(chars("  do\n"));
        head.extend_from_slice(&indent);
        head.extend(chars("  {"));
        edits.push((hit[0].unwrap(), open_at + 1, head));
        let mut tail = indent.clone();
        tail.extend(chars("  "));
        tail.extend_from_slice(&step_text);
        tail.push('\n');
        tail.extend_from_slice(&indent);
        tail.extend(chars("  } while ("));
        tail.extend_from_slice(&test);
        tail.extend(chars(");\n"));
        tail.extend_from_slice(&indent);
        tail.push('}');
        edits.push((end - 1, end, tail));
        out.push((chars(FAMILY), edit(source, &edits)));
    }
    out
}

/// `len(before.rstrip(' \t'))`.
fn rstrip_tabs(t: &[char]) -> usize {
    let mut b = t.len();
    while b > 0 && (t[b - 1] == ' ' || t[b - 1] == '\t') {
        b -= 1;
    }
    b
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_cursor_do_loop.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
