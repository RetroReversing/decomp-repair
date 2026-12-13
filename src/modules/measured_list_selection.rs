//! measured_list_selection.py: join a free-list return and a fallback walk around one saved result.
//! `variants(source, name, header, rows)` is the only public function. `None` from `variants` means the Python must answer:
//! `mips::normalized_integer_lines` refused a row (a non-ASCII hexadecimal digit).
use super::csource::sub;
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "measured_list_selection";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}

/// `variants(source, name, header, rows)`: `rows` are the `(index, target line, draft line)` triples of the register rows.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(Text, Text)>> {
    let part = view(source, name);
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let Some(part) = part else { return Some(vec![]) };
    let body = part.body();
    if has(r"\b(?:volatile|goto|asm|__asm__|setjmp|longjmp)\b", &part.clean)
        || has(r"\b(?:static|extern|_Thread_local)\b", body)
        || has(&format!(r"\b(?:void|s32|u32|int|char)\s+\**\s*{IDENT}\s*\([^;{{}}]*\)\s*\{{"), body)
        || has(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bs32\s*;", header)
    {
        return Some(vec![]);
    }
    let mut lines: Vec<(Text, Text)> = vec![];
    for (_, a, b) in rows {
        let n = normalized_integer_lines(&[a.clone(), b.clone()])?;
        lines.push((n[0].clone(), n[1].clone()));
    }
    let prior: BTreeSet<&Text> = lines.iter().map(|(_, b)| b).filter(|b| !b.is_empty()).collect();
    let mut saved: Vec<Text> = vec![];
    for (a, _) in &lines {
        if prior.contains(a) {
            continue;
        }
        if let Some(m) = full(r"sw (\$s[0-7]), \d+\(\$sp\)", a) {
            saved.push(group(a, &m, 1).to_vec());
        }
    }
    if saved.len() != 1 {
        return Some(vec![]);
    }
    let flag_reg = st(&saved[0]);
    let pair = |x: String, y: &str| lines.iter().any(|(a, b)| *a == cs(&x) && *b == cs(y));
    if !pair(format!("move {flag_reg}, $zero"), "move $a3, $zero") {
        return Some(vec![]);
    }
    if !pair(format!("move $v0, {flag_reg}"), "move $v0, $zero") {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let start_pattern = re(&format!(
        r"({IDENT})\s*=\s*M2C_FIELD\(\s*({IDENT})\s*,\s*void\s*\*\*\s*,\s*{NUMBER}\s*\)\s*;\s*({IDENT})\s*=\s*0\s*;\s*if\s*\("
    ));
    let early_re = re(r"\breturn\s+0\s*;\s*$");
    let brace = re(r"\s*\{");
    let mut starts: Vec<Vec<Option<usize>>> = vec![];
    for candidate in finditer(&start_pattern, clean, part.opening + 1, part.end) {
        let finish = close_paren(clean, candidate[1].unwrap() - 1).filter(|&f| f != 0);
        let arm_start: isize = match finish.and_then(|f| brace.match_at(slice_from(clean, f), 0).map(|b| f + b[1].unwrap() - 1)) {
            Some(v) => v as isize,
            None => -1,
        };
        let arm_end = if arm_start >= 0 { close(clean, arm_start as usize, '{', '}').filter(|&e| e != 0) } else { None };
        if let Some(arm_end) = arm_end {
            if early_re.search(slice(clean, arm_start as usize + 1, arm_end - 1), 0).is_some() {
                starts.push(candidate);
            }
        }
    }
    if starts.len() != 1 {
        return Some(vec![]);
    }
    let start = &starts[0];
    let (start_begin, start_end) = (start[0].unwrap(), start[1].unwrap());
    let cond_end = close_paren(clean, start_end - 1).filter(|&c| c != 0);
    let arm = cond_end.and_then(|c| brace.match_at(slice_from(clean, c), 0).map(|b| c + b[1].unwrap() - 1));
    let Some(opening) = arm else { return Some(vec![]) };
    let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { return Some(vec![]) };
    let first = group(clean, start, 1).to_vec();
    let base = group(clean, start, 2).to_vec();
    let flag = group(clean, start, 3).to_vec();
    let arm_body = slice(clean, opening + 1, end - 1);
    let Some(early) = early_re.search(arm_body, 0) else { return Some(vec![]) };
    let (early_start, early_end) = (early[0].unwrap(), early[1].unwrap());
    if has(r"\b(?:return|break|continue)\b|[{}]", slice(arm_body, 0, early_start))
        || has(&format!(r"\b{}\b", esc(&flag)), slice(clean, start_end, end))
    {
        return Some(vec![]);
    }
    let after = slice_from(clean, end);
    let fallback_re = re(&format!(
        r"\s*({IDENT})\s*=\s*M2C_FIELD\(\s*{}\s*,\s*void\s*\*\*\s*,\s*{NUMBER}\s*\)\s*;\s*({IDENT})\s*=\s*0\s*;\s*if\s*\(\s*\1\s*!=\s*NULL\s*\)\s*\{{\s*do\s*\{{",
        esc(&base)
    ));
    let Some(fallback) = fallback_re.match_at(after, 0) else { return Some(vec![]) };
    let cursor = group(after, &fallback, 1).to_vec();
    let result = group(after, &fallback, 2).to_vec();
    let distinct: BTreeSet<&Text> = [&first, &flag, &cursor, &result, &base].into_iter().collect();
    if distinct.len() != 5 {
        return Some(vec![]);
    }
    let do_open = end + fallback[1].unwrap() - 1;
    let do_end = close(clean, do_open, '{', '}').filter(|&e| e != 0);
    let tail = do_end.and_then(|d| {
        re(&format!(
            r"\s*while\s*\(\s*{}\s*!=\s*NULL\s*\)\s*;\s*\}}\s*(return\s+{}\s*;)",
            esc(&cursor),
            esc(&result)
        ))
        .match_at(slice_from(clean, d), 0)
    });
    let (Some(do_end), Some(tail)) = (do_end, tail) else { return Some(vec![]) };
    let looped = slice(clean, do_open + 1, do_end - 1);
    let copy = re(&format!(r"\b{}\s*=\s*{}\s*;\s*$", esc(&result), esc(&flag))).search(looped, 0);
    let Some(copy) = copy else { return Some(vec![]) };
    if has(r"\b(?:return|break|continue|case|default)\b", looped)
        || re(&format!(r"\b{}\b", esc(&result))).find_all(body).len() != 4
        || has(&format!(r"\b{}\b", esc(&first)), slice(clean, end, part.end))
        || [&first, &flag, &cursor, &result].iter().any(|n| has(&format!(r"(?&)\s*{}\b", esc(n)), body))
    {
        return Some(vec![]);
    }
    let mut decls: Vec<(Text, Text)> = vec![];
    for d in locals_for(&part) {
        decls.push((d.name(&part).to_vec(), d.type_(&part).to_vec()));
    }
    let decl = |n: &Text| decls.iter().rev().find(|(k, _)| k == n).map(|(_, t)| t.clone());
    if decl(&flag) != Some(cs("s32"))
        || decl(&result) != Some(cs("s32"))
        || [&first, &cursor].iter().any(|n| re(&format!(r"\bvoid\s*\*\s*{}\s*;", esc(n))).find_all(body).len() != 1)
        || [&first, &cursor].iter().any(|n| has(&format!(r"\bconst\s+void\s*\*\s*{}\b", esc(n)), body))
    {
        return Some(vec![]);
    }
    let macros: Vec<Text> =
        re_m(r"^\s*#\s*define[^\n]*").find_all(&context).iter().map(|m| group(&context, m, 0).to_vec()).collect();
    for n in [&first, &flag, &cursor, &result, &base] {
        let word = re(&format!(r"\b{}\b", esc(n)));
        if macros.iter().any(|line| word.search(line, 0).is_some()) {
            return Some(vec![]);
        }
    }
    let definitions: Vec<Text> =
        re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b[^\n]*").find_all(&context).iter().map(|m| group(&context, m, 0).to_vec()).collect();
    let mut checked = slice(source, opening + 1, end - 1).to_vec();
    checked.extend_from_slice(slice(source, end, do_end + tail[1].unwrap()));
    if definitions.len() != 1
        || full(
            r"\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)\s*",
            &definitions[0],
        )
        .is_none()
        || has(r"/[*/]|#", &checked)
    {
        return Some(vec![]);
    }
    let earlier = rstrip(slice(clean, part.opening + 1, start_begin));
    if let Some(&last) = earlier.last() {
        if !";{}".contains(last) {
            return Some(vec![]);
        }
    }
    let first_return = opening + 1 + early_start;
    let loop_copy_start = do_open + 1 + copy[0].unwrap();
    let loop_copy_end = do_open + 1 + copy[1].unwrap();
    let fallback_end = do_end + tail[1].unwrap();
    let mut section = slice(source, end, fallback_end).to_vec();
    let (rs, re_) = span(&tail, 1);
    let result_start = end + span(&fallback, 2).0;
    let semicolon = clean[result_start.min(clean.len())..].iter().position(|&c| c == ';').map(|p| result_start + p);
    let result_end = match semicolon {
        Some(p) => p + 1,
        None => 0,
    };
    let mut replacements: Vec<Edit> = vec![
        (result_start.wrapping_sub(end), result_end.wrapping_sub(end), vec![]),
        (loop_copy_start - end, loop_copy_end - end, vec![]),
        (do_end + rs - end, do_end + re_ - end, cs(&format!("return {};", st(&flag)))),
    ];
    if result_end < end || result_start < end {
        return None; // a negative offset (Python slices from the end)
    }
    replacements.sort();
    replacements.reverse();
    for (a, b, text) in &replacements {
        let mut next = slice(&section, 0, *a).to_vec();
        next.extend_from_slice(text);
        next.extend_from_slice(slice_from(&section, *b));
        section = next;
    }
    section = sub_with_word(&cursor, &first, &section);
    let needle = cs(&format!("return {};", st(&flag)));
    let Some(return_at) = rfind(&section, &needle) else { return Some(vec![]) };
    let mut joined = cs(" else {");
    joined.extend_from_slice(&section[..return_at]);
    joined.extend(cs("}\n    "));
    joined.extend_from_slice(&section[return_at..]);
    Some(vec![(cs(FAMILY), edit(source, &[(first_return, opening + 1 + early_end, vec![]), (end, fallback_end, joined)]))])
}

fn rfind(t: &[char], needle: &[char]) -> Option<usize> {
    if t.len() < needle.len() {
        return None;
    }
    (0..=t.len() - needle.len()).rev().find(|&i| t[i..i + needle.len()] == needle[..])
}

/// `re.sub(rf'\b{word}\b', replacement, text)`.
fn sub_with_word(word: &[char], replacement: &[char], text: &[char]) -> Text {
    sub(&re(&format!(r"\b{}\b", esc(word))), text, replacement)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, list, s, text, tuple};
    match name {
        "measured_list_selection.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (vec![], text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
