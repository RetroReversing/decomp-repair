//! const_read_inline.py: locals that only copy reads through read-only pointers, written at their uses, with those
//! pointers `const`. `variants(source, name, asm)` returns `[(family, new_source)]` (`asm` is not read); complete for
//! every argument (`_top_level` is the pure loop, which the typed kernel answers identically).
use super::const_read_repairs::written;
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "const_read_inline";
const MAX_KEPT: usize = 8;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}
fn find_from(hay: &[char], ch: char, a: usize, b: usize) -> Option<usize> {
    (a..b.min(hay.len())).find(|&i| hay[i] == ch)
}
fn is_atom(v: &[char]) -> bool {
    !v.is_empty() && v.iter().all(|&c| c.is_alphanumeric() || c == '_' || ".>-[]".contains(c))
}
fn wrap(value: &[char]) -> Text {
    if is_atom(value) {
        value.to_vec()
    } else {
        let mut w = vec!['('];
        w.extend_from_slice(value);
        w.push(')');
        w
    }
}
fn word_re(name: &[char]) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){}\b", escape(name).iter().collect::<String>()))
}
fn substitute(expr: &[char], values: &[(Text, Text)]) -> Text {
    let mut expr = expr.to_vec();
    for (name, value) in values {
        expr = sub(&word_re(name), &expr, &wrap(value));
    }
    expr
}
/// `_python_top_level(clean_body)`: offsets of line starts directly inside the function's braces.
fn top_level(body: &[char]) -> BTreeSet<usize> {
    let (mut depth, mut offsets) = (0i64, BTreeSet::new());
    for (i, &c) in body.iter().enumerate() {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
        } else if depth == 1 && (i == 0 || body[i - 1] == '\n') {
            offsets.insert(i);
        }
    }
    offsets
}

struct Local {
    start: usize,
    end: usize,
    name: Text,
    expr: Text,
}

fn copy_locals(body: &[char], depth_one: &BTreeSet<usize>, pointers: &BTreeSet<Text>) -> Vec<Local> {
    let local_re = re_m(r"^([ \t]*)((?:unsigned\s+)?[A-Za-z_]\w*)[ \t]+(\w+)[ \t]*=[ \t]*([^;{}\n]+);[ \t]*\n");
    let (bad1, bad2) = (re(r"\w\s*\(|\+\+|--|[^=!<>]=[^=]|&&|\|\||\?|;"), re(r"(?<![-\w\s)\]])&|&(?=[A-Za-z_])"));
    let (field, ident) = (re(r"->\s*\w+|\.\s*\w+"), re(r"[A-Za-z_]\w*"));
    let mut found: Vec<Local> = vec![];
    let mut names: BTreeSet<Text> = BTreeSet::new();
    for decl in finditer(&local_re, body, 0, body.len()) {
        let (ds, de) = span(&decl, 0);
        let ty: String = group(body, &decl, 2).iter().collect();
        if !depth_one.contains(&ds) || ["return", "else", "goto", "case"].contains(&ty.as_str()) {
            continue;
        }
        let name = group(body, &decl, 3).to_vec();
        let expr = strip(group(body, &decl, 4)).to_vec();
        if bad1.search(&expr, 0).is_some() || bad2.search(&expr, 0).is_some() {
            continue;
        }
        let bare = sub(&field, &expr, &[' ']);
        let idents: BTreeSet<Text> = ident.find_all(&bare).iter().map(|m| group(&bare, m, 0).to_vec()).collect();
        let allowed = idents.iter().all(|i| pointers.contains(i) || names.contains(i));
        if !allowed || re(r"->|\[").search(&expr, 0).is_none() || !idents.iter().any(|i| pointers.contains(i)) {
            continue;
        }
        let n: String = escape(&name).iter().collect();
        let writes = re(&format!(
            r"(?<![\w.>]){n}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)|(?&)\s*{n}\b"
        ));
        if writes.search(slice_from(body, de), 0).is_some() {
            continue;
        }
        names.insert(name.clone());
        found.push(Local { start: ds, end: de, name, expr });
    }
    found
}

pub fn variants(source: &[char], name: &[char], _asm: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let (Some(paren), Some(opening)) = (find_from(&clean, '(', sp.0, sp.1), find_from(&clean, '{', sp.0, sp.1)) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let Some(shut) = close(&clean, paren, '(', ')') else { return vec![] };
    if shut > opening {
        return vec![];
    }
    let shut = shut - 1;
    let params = slice(source, paren + 1, shut);
    let body = slice(source, opening, end);
    let clean_body = slice(&clean, opening, end);
    let pieces: Vec<&[char]> = params.split(|&c| c == ',').collect();
    let param = re(r"^(\s*)(const\s+)?((?!const\b)[A-Za-z_][\w ]*?)\s*\*\s*(\w+)\s*$");
    let mut pointers: BTreeSet<Text> = BTreeSet::new();
    let mut make: Vec<Option<Text>> = vec![None; pieces.len()];
    for (k, piece) in pieces.iter().enumerate() {
        if let Some(hit) = param.match_at(piece, 0) {
            let var = group(piece, &hit, 4).to_vec();
            if !written(body, &var) {
                pointers.insert(var);
                if hit[4].is_none() {
                    let at = hit[6].unwrap();
                    let mut t = piece[..at].to_vec();
                    t.extend("const ".chars());
                    t.extend_from_slice(&piece[at..]);
                    make[k] = Some(t);
                }
            }
        }
    }
    if pointers.is_empty() {
        return vec![];
    }
    let top = top_level(clean_body);
    let locals = copy_locals(clean_body, &top, &pointers);
    if locals.is_empty() {
        return vec![];
    }
    // `uses` is a dict by name: the last local of a name decides.
    let mut uses: Vec<(Text, usize)> = vec![];
    for l in &locals {
        let n = word_re(&l.name).find_all(slice_from(clean_body, l.end)).len();
        match uses.iter_mut().find(|u| u.0 == l.name) {
            Some(u) => u.1 = n,
            None => uses.push((l.name.clone(), n)),
        }
    }
    let used = |n: &Text| uses.iter().find(|u| &u.0 == n).unwrap().1;
    let locals: Vec<Local> = locals.into_iter().filter(|l| used(&l.name) != 0).collect();
    if locals.is_empty() {
        return vec![];
    }
    let mut kept_choices: Vec<Option<Text>> = vec![None];
    kept_choices.extend(locals.iter().filter(|l| used(&l.name) >= 2).map(|l| Some(l.name.clone())).take(MAX_KEPT));
    let mut new_params: Text = vec![];
    for (k, piece) in pieces.iter().enumerate() {
        if k > 0 {
            new_params.push(',');
        }
        new_params.extend_from_slice(make[k].as_deref().unwrap_or(piece));
    }
    let mut found: Vec<(String, Text)> = vec![];
    for kept in &kept_choices {
        let mut values: Vec<(Text, Text)> = vec![];
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for l in &locals {
            let expr = substitute(&l.expr, &values);
            if kept.as_ref() == Some(&l.name) {
                let seg = slice(body, l.start, l.end);
                let eq = seg.iter().position(|&c| c == '=').unwrap();
                let mut x = strip(&seg[eq + 1..]);
                while x.last() == Some(&';') {
                    x = &x[..x.len() - 1];
                }
                let mut replaced = seg.to_vec();
                if x.is_empty() {
                    let mut t = expr.clone();
                    t.extend_from_slice(seg);
                    replaced = t;
                } else if let Some(p) = (0..=seg.len().saturating_sub(x.len())).find(|&i| i + x.len() <= seg.len() && seg[i..i + x.len()] == *x) {
                    let mut t = seg[..p].to_vec();
                    t.extend_from_slice(&expr);
                    t.extend_from_slice(&seg[p + x.len()..]);
                    replaced = t;
                }
                edits.push((l.start, l.end, replaced));
            } else {
                match values.iter_mut().find(|v| v.0 == l.name) {
                    Some(v) => v.1 = expr,
                    None => values.push((l.name.clone(), expr)),
                }
                edits.push((l.start, l.end, vec![]));
            }
        }
        let mut text = body.to_vec();
        for (a, b, r) in edits.iter().rev() {
            let mut out = slice(&text, 0, *a).to_vec();
            out.extend_from_slice(r);
            out.extend_from_slice(slice_from(&text, *b));
            text = out;
        }
        for (local, value) in &values {
            text = sub(&word_re(local), &text, &wrap(value));
        }
        let mut candidate = slice(source, 0, paren + 1).to_vec();
        candidate.extend_from_slice(&new_params);
        candidate.extend_from_slice(slice(source, shut, opening));
        candidate.extend_from_slice(&text);
        candidate.extend_from_slice(slice_from(source, end));
        let entry = (FAMILY.to_string(), candidate);
        if entry.1 != source && !found.contains(&entry) {
            found.push(entry);
        }
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "const_read_inline.variants" => {
            let asm = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
