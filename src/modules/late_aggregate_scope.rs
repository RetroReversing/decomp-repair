//! late_aggregate_scope.py: stack arrays declared in a block that opens after the call taking a scalar's address.
//! `variants` is `None` where Python would raise (`pop` from an empty stack of braces, a statement start past the text).
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::{cs, escape};
use crate::scan::{brace_depths, py_isspace, statement_start_in_block};

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn strip_empty(t: &[char]) -> bool {
    t.iter().all(|&c| py_isspace(c))
}

fn permutations(n: usize) -> Vec<Vec<usize>> {
    fn go(cur: &mut Vec<usize>, used: &mut Vec<bool>, n: usize, out: &mut Vec<Vec<usize>>) {
        if cur.len() == n {
            out.push(cur.clone());
            return;
        }
        for i in 0..n {
            if !used[i] {
                used[i] = true;
                cur.push(i);
                go(cur, used, n, out);
                cur.pop();
                used[i] = false;
            }
        }
    }
    let mut out = vec![];
    go(&mut vec![], &mut vec![false; n], n, &mut out);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm|__asm__|goto)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let flat = brace_depths(clean, part.opening as isize, part.end as isize)?;
    let top = |s: usize| if part.opening <= s && s < part.end { flat[s - part.opening] == 1 } else { false };
    let array_rx = re_m(&format!(r"^[ \t]*(?:(?:const|unsigned|signed|struct|union)\s+)*{IDENT}\s+({IDENT})\s*\[\s*\d+\s*\]\s*;[ \t]*\n"));
    let scalar_rx = re_m(&format!(r"^[ \t]*(?:(?:const|unsigned|signed)\s+)*{IDENT}\s+({IDENT})\s*;"));
    let volatile = re(r"\b(?:volatile|register)\b");
    // (start, end, name)
    let arrays: Vec<(usize, usize, Text)> = finditer(&array_rx, clean, part.opening + 1, part.end)
        .into_iter()
        .filter(|h| top(h[0].unwrap()))
        .map(|h| (h[0].unwrap(), h[1].unwrap(), group(clean, &h, 1).to_vec()))
        .collect();
    let scalars: Vec<(usize, usize, Text)> = finditer(&scalar_rx, clean, part.opening + 1, part.end)
        .into_iter()
        .filter(|h| {
            let (s, e) = span(h, 0);
            top(s) && volatile.search(slice(clean, s, e), 0).is_none() && address_taken(part.body(), group(clean, h, 1))
        })
        .map(|h| (h[0].unwrap(), h[1].unwrap(), group(clean, &h, 1).to_vec()))
        .collect();
    if arrays.is_empty() || scalars.is_empty() {
        return Some(vec![]);
    }
    let mut taken: Vec<usize> = vec![];
    for (_, send, sname) in &scalars {
        let region = slice(clean, *send, part.end);
        if let Some(site) = re(&format!(r"(?&)\s*{}\b", st(&escape(sname)))).search(region, 0) {
            let at = site[0].unwrap();
            if address_taken(slice(clean, send + at, part.end), sname) {
                taken.push(send + at);
            }
        }
    }
    let Some(&after) = taken.iter().min() else { return Some(vec![]) };
    let mut moved: Vec<&(usize, usize, Text)> = vec![];
    let mut uses: Vec<usize> = vec![];
    for array in &arrays {
        let esc = st(&escape(&array.2));
        let region = slice(clean, array.1, part.end);
        let found: Vec<usize> = re(&format!(r"\b{esc}\b")).find_all(region).iter().map(|m| array.1 + m[0].unwrap()).collect();
        if found.is_empty() || found[0] <= after {
            continue;
        }
        if re(&format!(r"\b{IDENT}\s+{esc}\b")).find_all(part.body()).len() != 1 {
            continue;
        }
        moved.push(array);
        uses.extend(found);
    }
    if moved.is_empty() {
        return Some(vec![]);
    }
    let (first, last) = (*uses.iter().min().unwrap(), *uses.iter().max().unwrap());
    let mut opens: Vec<usize> = vec![];
    for position in part.opening..first {
        if clean[position] == '{' {
            opens.push(position);
        } else if clean[position] == '}' {
            opens.pop()?;
        }
    }
    let mut found_block = None;
    for &candidate in opens.iter().rev() {
        if let Some(stop) = close(clean, candidate, '{', '}') {
            if stop > last {
                found_block = Some((candidate, stop - 1));
                break;
            }
        }
    }
    let Some((block, end)) = found_block else { return Some(vec![]) };
    if block == part.opening {
        return Some(vec![]);
    }
    let start = statement_start_in_block(clean, block as isize, first as isize)?;
    if start < 0 {
        return Some(vec![]);
    }
    let mut start = start as usize;
    while start < clean.len() && py_isspace(clean[start]) {
        start += 1;
    }
    if start >= clean.len() {
        return None;
    }
    if re(r"(?:else|case|default)\b").match_at(slice(clean, start, clean.len()), 0).is_some() || start <= after {
        return Some(vec![]);
    }
    let src = &part.source;
    let line = src[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let own_line = strip_empty(slice(src, line, start));
    let indent: Text = if own_line { slice(src, line, start).to_vec() } else { vec![] };
    let close_line = src[..end].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let closing_own = strip_empty(slice(src, close_line, end));
    let orders: Vec<Vec<usize>> = if moved.len() <= 3 { permutations(moved.len()) } else { vec![(0..moved.len()).collect(), (0..moved.len()).rev().collect()] };
    let mut out = vec![];
    for order in orders {
        let mut opening_text = indent.clone();
        opening_text.extend(cs("{\n"));
        for &k in &order {
            let a = moved[k];
            opening_text.extend(&indent);
            opening_text.extend(cs("  "));
            let decl = slice(src, a.0, a.1);
            opening_text.extend(rstrip(super::pattern_repairs::lstrip(decl)));
            opening_text.push('\n');
        }
        let mut edits: Vec<Edit> = moved.iter().map(|a| (a.0, a.1, vec![])).collect();
        let p = if own_line { line } else { start };
        edits.push((p, p, opening_text));
        let q = if closing_own { close_line } else { end };
        let mut closer = indent.clone();
        closer.extend(cs("}\n"));
        edits.push((q, q, closer));
        out.push((cs("late_aggregate_scope"), edit(source, &edits)));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "late_aggregate_scope.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
