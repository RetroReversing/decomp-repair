//! stepped_cursor_index.py: a table's cursor and byte offset that step with a counter, as reads through the counter.
//! A `_line` that finds no newline after its position (Python gets `end + 1 == 0`, a negative slice index later) answers
//! `None` from `variants` (keep the Python).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::cs;

type Text = Vec<char>;

/// `_line(clean, at)`: the `(start, end)` of the line holding `at`; `None` when no newline follows (see the module doc).
fn line(clean: &[char], at: usize) -> Option<(usize, usize)> {
    let start = clean[..at.min(clean.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let end = clean.get(at..)?.iter().position(|&c| c == '\n')? + at;
    Some((start, end + 1))
}

fn words(w: &str) -> String { w.to_string() }

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let whole = slice(clean, lo, hi);
    if re(r"\bvolatile\b").search(whole, 0).is_some() { return Some(vec![]); }
    let mut out = vec![];
    let steps_re = re_m(&format!(r"^[ \t]*({IDENT})\s*\+=\s*([24])\s*;\s*\n[ \t]*({IDENT})\s*\+\+\s*;\s*\n[ \t]*({IDENT})\s*\+\+\s*;"));
    for steps in finditer(&steps_re, whole, 0, whole.len()) {
        let g = |k: usize| group(whole, &steps, k).iter().collect::<String>();
        let (off, size, cursor, counter) = (g(1), g(2), g(3), g(4));
        let at = lo + steps[0].unwrap();
        let before = slice(clean, lo, at);
        let init_off = finditer(&re_m(&format!(r"^[ \t]*(?:u32\s+|s32\s+)?{off}\s*=\s*0\s*;[ \t]*\n")), before, 0, before.len()).pop();
        let init_cursor = finditer(&re_m(&format!(r"^[ \t]*{cursor}\s*=\s*({IDENT})\s*;[ \t]*\n")), before, 0, before.len()).pop();
        let (Some(init_off), Some(init_cursor)) = (init_off, init_cursor) else { continue };
        let table: Text = group(before, &init_cursor, 1).to_vec();
        let table_s: String = table.iter().collect();
        let first = lo + init_off[0].unwrap().min(init_cursor[0].unwrap());
        let head = slice(clean, lo, first);
        let zero = finditer(&re_m(&format!(r"^[ \t]*{counter}\s*=\s*0\s*;")), head, 0, head.len()).pop();
        let Some(zero) = zero else { continue };
        let between = slice(clean, lo + zero[1].unwrap(), first);
        let assigned = re(&format!(r"(?<![\w.>]){counter}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|\+\+\s*{counter}|{counter}\s*\+\+"));
        if assigned.search(between, 0).is_some() { continue; }
        // the block the inits are in
        let (mut depth, mut opening) = (0i32, None);
        let mut i = first as isize - 1;
        while i >= lo as isize {
            let c = clean[i as usize];
            depth += (c == '}') as i32 - (c == '{') as i32;
            if depth < 0 { opening = Some(i as usize); break; }
            i -= 1;
        }
        let Some(opening) = opening else { continue };
        let (mut depth, mut scope_end) = (0i32, None);
        for i in opening..hi {
            let c = clean[i];
            depth += (c == '{') as i32 - (c == '}') as i32;
            if depth == 0 { scope_end = Some(i); break; }
        }
        let Some(scope_end) = scope_end else { continue };
        if scope_end < at { continue; }
        let body = slice(clean, first, scope_end);
        let sets = re(&format!(r"(?<![\w.>])(?:{cursor}|{off})\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?:{cursor}|{off})\s*(?:\+\+|--)")).find_all(body);
        if sets.len() != 4 { continue; }
        let mut reads_cursor = finditer(&re(&format!(r"\*\s*{cursor}\b(?!\s*\+\+)")), body, 0, body.len());
        let reads_off = finditer(
            &re(&format!(r"\*\s*\(\s*(\w+)\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*{table_s}\s*\+\s*{off}\s*\)")),
            body, 0, body.len());
        if reads_cursor.is_empty() && reads_off.is_empty() { continue; }
        let shift = if size == "4" { 2 } else { 1 };
        let init_len = |m: &Vec<Option<usize>>| m[1].unwrap() - m[0].unwrap();
        let (Some(cur_line), Some(off_line), Some(cur_init), Some(off_init)) = (
            line(clean, lo + steps[6].unwrap()),
            line(clean, lo + steps[2].unwrap()),
            line(clean, (lo + init_cursor[0].unwrap() + init_len(&init_cursor)).wrapping_sub(2)),
            line(clean, (lo + init_off[0].unwrap() + init_len(&init_off)).wrapping_sub(2)),
        ) else { return None };
        let mut cursor_edits: Vec<Edit> = vec![(cur_line.0, cur_line.1, vec![]), (cur_init.0, cur_init.1, vec![])];
        for m in &reads_cursor {
            let (a, b) = span(m, 0);
            cursor_edits.push((first + a, first + b, cs(&format!("{table_s}[{counter}]"))));
        }
        let mut off_edits: Vec<Edit> = vec![(off_line.0, off_line.1, vec![]), (off_init.0, off_init.1, vec![])];
        for m in &reads_off {
            let (a, b) = span(m, 0);
            let ty = group(body, m, 1).iter().collect::<String>();
            off_edits.push((first + a, first + b, cs(&format!("*({ty} *)((char *){table_s} + ({counter} << {shift}))"))));
        }
        let mut rest: Text = body.to_vec();
        let mut sorted = cursor_edits.clone();
        sorted.sort();
        for (start, end, _) in sorted.iter().rev() {
            if *start < first || *end < first { return None; }
            let mut next = slice(&rest, 0, start - first).to_vec();
            next.extend_from_slice(&rest[(end - first).min(rest.len())..]);
            rest = next;
        }
        if re(&format!(r"\b{cursor}\b")).search(&rest, 0).is_some() {
            cursor_edits = vec![];
            reads_cursor = vec![];
        }
        let _ = words;
        let join = |a: &Vec<Edit>, b: &Vec<Edit>| { let mut v = a.clone(); v.extend(b.iter().cloned()); v };
        if !reads_cursor.is_empty() && !reads_off.is_empty() {
            out.push((cs("stepped_cursor_index"), edit(source, &join(&cursor_edits, &off_edits))));
        }
        if !reads_cursor.is_empty() {
            out.push((cs("stepped_cursor_index"), edit(source, &cursor_edits)));
        }
        if !reads_off.is_empty() {
            out.push((cs("stepped_cursor_index"), edit(source, &off_edits)));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stepped_cursor_index.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
