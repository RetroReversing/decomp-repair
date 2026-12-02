//! element_pointer_direct_index.py: a pointer local set once to a global array's element (`P = &ARRAY[INDEX];`) and read only
//! as `P->member` (or `*P`, or handed to the first call), written as the element. `variants(source, name, header, every_deref)`
//! is complete.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, rstrip, slice, slice_from};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "element_pointer_direct_index";
const LIMIT: usize = 8;
const KEYWORDS: [&str; 8] = ["if", "while", "for", "switch", "return", "sizeof", "do", "else"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn keyword(t: &[char]) -> bool {
    let s = st(t);
    KEYWORDS.contains(&s.as_str()) || s == "M2C_FIELD"
}

/// `_block_end`: the unmatched `}` at or after `position` and before `hi`.
fn block_end(clean: &[char], position: usize, hi: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in position..hi.min(clean.len()) {
        match clean[i] {
            '{' => depth += 1,
            '}' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

fn modifies(text: &[char], name: &[char]) -> bool {
    let n = esc(name);
    re(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+\s*{n}\b|--\s*{n}\b|\b{n}\s*(?:\+\+|--)")).search(text, 0).is_some()
}

fn calls(text: &[char]) -> bool {
    re(&format!(r"\b({IDENT})\s*\(")).find_all(text).iter().any(|m| !keyword(group(text, m, 1)))
}

/// `_passing_call`: (callee start, closing parenthesis) of the call whose argument list holds the bare name at `position`.
fn passing_call(clean: &[char], position: usize, length: usize) -> Option<(usize, usize)> {
    if re(r"[(,]\s*\Z").search(&clean[..position], 0).is_none() || re(r"\s*[,)]").match_at(slice_from(clean, position + length), 0).is_none() {
        return None;
    }
    let (mut depth, mut opening) = (0i64, None);
    for i in (0..position).rev() {
        let c = clean[i];
        if ";{}".contains(c) {
            return None;
        }
        if c == ')' {
            depth += 1;
        } else if c == '(' {
            if depth == 0 {
                opening = Some(i);
                break;
            }
            depth -= 1;
        }
    }
    let opening = opening?;
    let callee = re(&format!(r"(?<![\w.>])({IDENT})\s*\Z")).search(&clean[..opening], 0)?;
    if keyword(group(&clean[..opening], &callee, 1)) {
        return None;
    }
    let mut depth = 0i64;
    for i in opening..clean.len() {
        if clean[i] == '(' {
            depth += 1;
        } else if clean[i] == ')' {
            depth -= 1;
            if depth == 0 {
                return Some((callee[2].unwrap(), i));
            }
        }
    }
    None
}

/// `variants(source, name, header='', every_deref=True)`.
pub fn variants(source: &[char], name: &[char], header: &[char], every_deref: bool) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let body: Text = slice(&clean, lo, hi).to_vec();
    let mut out: Vec<(String, Text)> = vec![];
    let mut derefs: Vec<bool> = vec![];
    let set = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*&\s*({IDENT}(?:\.{IDENT})*)((?:\s*\[[^\[\]();=?,]+\])+)\s*;"));
    let subscript = re(r"\s*\[\s*([^\[\]]*?)\s*\]");
    let plain = format!(r"(?:{IDENT}|0[xX][0-9A-Fa-f]+|\d+)(?:\s*[-+*]\s*(?:{IDENT}|0[xX][0-9A-Fa-f]+|\d+))*");
    let names_re = re(&format!(r"(?<![\w.]){IDENT}"));
    for hit in set.find_all(&body) {
        let (pointer, array) = (group(&body, &hit, 1), group(&body, &hit, 2));
        let isub = group(&body, &hit, 3);
        let subscripts: Vec<Text> = subscript.find_all(isub).iter().map(|m| group(isub, m, 1).to_vec()).collect();
        if !subscripts.iter().all(|s| fullmatch(&[&cs(&plain)], 0, s).is_some()) {
            continue;
        }
        let index: Text = subscripts.join(&cs("][")[..]);
        let names: BTreeSet<Text> = names_re.find_all(&index).iter().map(|m| group(&index, m, 0).to_vec()).collect();
        let first_array: Text = array.split(|&c| c == '.').next().unwrap().to_vec();
        if names.contains(pointer) || pointer == first_array.as_slice() {
            continue;
        }
        let (start, after) = (lo + hit[0].unwrap(), lo + hit[1].unwrap());
        let p = esc(pointer);
        if re(&format!(r"\b{IDENT}\s*\*\s*{p}\s*;")).search(&body, 0).is_none() {
            continue;
        }
        let uses: Vec<usize> = re(&format!(r"(?<![\w.>]){p}\b")).find_all(&body).iter().map(|m| lo + m[0].unwrap()).collect();
        let decl_before = re(&format!(r"(?:\A|[;{{}}])\s*{IDENT}\s*\*\s*\Z"));
        let declaration: Vec<usize> = uses
            .iter()
            .copied()
            .filter(|&u| re(&format!(r"{p}\s*;")).match_at(slice_from(&clean, u), 0).is_some() && decl_before.search(slice(&clean, lo, u), 0).is_some())
            .collect();
        let others: Vec<usize> = uses.iter().copied().filter(|u| !declaration.contains(u) && *u != start).collect();
        if others.is_empty() || others.iter().any(|&u| u < after) {
            continue;
        }
        let mut stars: Vec<(usize, usize)> = vec![];
        for &u in &others {
            let pre = slice(&clean, lo, u);
            let r = rstrip(pre);
            if r.last() == Some(&'*') {
                stars.push((u, r.len() + lo - 1));
            }
        }
        let star_of = |u: usize| stars.iter().find(|s| s.0 == u).map(|s| s.1);
        let arrow = re(&format!(r"{p}\s*->"));
        let mut passed: Vec<(usize, (usize, usize))> = vec![];
        for &u in &others {
            if star_of(u).is_some() || arrow.match_at(slice_from(&clean, u), 0).is_some() {
                continue;
            }
            if let Some(call) = passing_call(&clean, u, pointer.len()) {
                passed.push((u, call));
            }
        }
        let passed_of = |u: usize| passed.iter().find(|s| s.0 == u).map(|s| s.1);
        let member = re(&format!(r"{p}\s*->\s*{IDENT}"));
        if !others.iter().all(|&u| star_of(u).is_some() || passed_of(u).is_some() || member.match_at(slice_from(&clean, u), 0).is_some()) {
            continue;
        }
        let Some(end) = block_end(&clean, after, hi) else { continue };
        let last = *others.last().unwrap();
        if last > end {
            continue;
        }
        let mut region = slice(&clean, after, last).to_vec();
        if !passed.is_empty() {
            let mut calls_set: Vec<(usize, usize)> = vec![];
            for (_, c) in &passed {
                if !calls_set.contains(c) {
                    calls_set.push(*c);
                }
            }
            let (call_start, call_end) = calls_set[0];
            let open = clean[call_start..].iter().position(|&c| c == '(').unwrap() + call_start;
            let arguments = slice(&clean, open + 1, call_end).to_vec();
            region = slice(&clean, after, call_end).to_vec();
            if calls_set.len() > 1
                || last > call_end
                || call_end > end
                || calls(slice(&clean, after, call_start))
                || calls(&arguments)
                || names.iter().any(|n| modifies(&region, n))
                || modifies(&region, pointer)
            {
                continue;
            }
        } else if calls(&region) || names.iter().any(|n| modifies(&region, n)) || modifies(&region, pointer) {
            continue;
        }
        if let Some(tail) = re(r"[^;]*;").search(slice(&clean, last, end), 0) {
            let tt = slice(slice(&clean, last, end), tail[0].unwrap(), tail[1].unwrap());
            if names.iter().any(|n| modifies(tt, n)) {
                continue;
            }
        }
        let nl_at = |i: usize| source.get(i) == Some(&'\n');
        let mut edits: Vec<(usize, usize, Text)> = vec![(start, after + nl_at(after) as usize, vec![])];
        let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |q| q + 1);
        if strip(slice(source, line, start)).is_empty() && nl_at(after) {
            edits = vec![(line, after + 1, vec![])];
        }
        let (a_, i_) = (st(array), st(&index));
        for &u in &others {
            if let Some(s) = star_of(u) {
                edits.push((s, u + pointer.len(), cs(&format!("{a_}[{i_}]"))));
                continue;
            }
            if passed_of(u).is_some() {
                edits.push((u, u + pointer.len(), cs(&format!("&{a_}[{i_}]"))));
                continue;
            }
            let ar = re(&format!(r"{p}\s*->\s*")).match_at(slice_from(&clean, u), 0).unwrap();
            edits.push((u, u + ar[1].unwrap(), cs(&format!("{a_}[{i_}]."))));
        }
        for &d in &declaration {
            let semi = clean[d..].iter().position(|&c| c == ';').unwrap() + d + 1;
            let dline = source[..d].iter().rposition(|&c| c == '\n').map_or(0, |q| q + 1);
            let dend: isize = source[semi.min(source.len())..].iter().position(|&c| c == '\n').map_or(-1, |q| (q + semi) as isize);
            let text = slice(source, dline, if dend < 0 { source.len().saturating_sub(1) } else { dend as usize });
            if fullmatch(&[&cs(&format!(r"\s*{IDENT}\s*\*\s*{p}\s*;\s*"))], 0, text).is_some() {
                edits.push((dline, (dend + 1) as usize, vec![]));
            }
        }
        out.push((FAMILY.to_string(), edit(source, &edits)));
        derefs.push(!stars.is_empty());
    }
    if every_deref && derefs.iter().filter(|&&d| d).count() > 1 {
        let (mut every, mut done) = (source.to_vec(), 0);
        while done < LIMIT {
            let stars_in = |t: &[char]| t.iter().filter(|&&c| c == '*').count();
            let children: Vec<Text> =
                variants(&every, name, header, false).into_iter().map(|(_, c)| c).filter(|c| stars_in(c) < stars_in(&every)).collect();
            if children.is_empty() {
                break;
            }
            every = children[0].clone();
            done += 1;
        }
        out.insert(0, (FAMILY.to_string(), every));
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for o in out {
        if !uniq.contains(&o) {
            uniq.push(o);
        }
    }
    uniq.truncate(LIMIT);
    uniq
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "element_pointer_direct_index.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let every = if a.len() > 3 { boolean(a[3]) } else { true };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header, every), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
