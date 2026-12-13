//! evidence_repairs.py: bounded source hypotheses from reviewed repairs (table slot lifetime, unsigned assignment reuse,
//! guard as a forward jump). Complete for every argument. `header` is the extra context text of the Python signature.
use super::cs;
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::pattern_repairs::{close, close_paren, re, rstrip, slice, slice_from, Edit};

type Text = Vec<char>;
const LIMIT: usize = 12;

fn t(x: &[char]) -> String { x.iter().collect() }
fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn g<'a>(x: &'a [char], m: &[Option<usize>], n: usize) -> &'a [char] { &x[m[2 * n].unwrap()..m[2 * n + 1].unwrap()] }
fn has(pattern: &str, text: &[char]) -> bool { re(pattern).search(text, 0).is_some() }
fn blank_text(x: &[char]) -> bool { x.iter().all(|&c| crate::scan::py_isspace(c)) }

/// `text.rsplit(name, 1)[-1]`: the text after the last occurrence of `name` (all of it when absent).
fn after_last(text: &[char], name: &[char]) -> Text {
    let n = name.len();
    if n > 0 && text.len() >= n {
        let mut i = text.len() - n + 1;
        while i > 0 {
            i -= 1;
            if &text[i..i + n] == name { return text[i + n..].to_vec() }
        }
    }
    text.to_vec()
}

/// `variants(source, name, header='')`: `[(family, new_source)]`, at most 12, first occurrence of each kept.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body().to_vec();
    if has(r"\b(?:volatile|asm|__asm__)\b", &part.clean) { return vec![] }
    let mut result: Vec<(Text, Text)> = vec![];
    let ident = IDENT;
    // table_slot_lifetime
    let first = re(&format!(r"\b({ident})\s*=\s*({ident})\s*\[\s*({ident})\s*\]\s*\+"));
    for hit in first.find_all(&body) {
        let (row, table, index) = (t(g(&body, &hit, 1)), t(g(&body, &hit, 2)), t(g(&body, &hit, 3)));
        let Some(decl) = re(&format!(r"\b((?:u8|s8|char|unsigned\s+char)\s*\*)\s*{row}\s*;")).search(&body, 0) else { continue };
        let hs = hit[0].unwrap();
        if has(&format!(r"\b{table}\s*\["), &body[..hs]) { continue }
        let start = part.opening + 1 + hs;
        let prefix = rstrip(slice(&part.clean, part.opening + 1, start)).to_vec();
        match prefix.last() { Some(c) if ";{}".contains(*c) => {} _ => continue }
        let fresh = "__repair_table_slot";
        if has(&format!(r"\b{fresh}\b"), &part.clean) { continue }
        let Some(load) = re(&format!(r"\b{table}\s*\[\s*{index}\s*\]")).search(slice_from(&part.clean, start), 0) else { continue };
        let mut positions = vec![start];
        let mut ctx = header.to_vec();
        ctx.push('\n');
        ctx.extend_from_slice(slice(source, 0, part.opening));
        let array = has(&format!(r"(?:^|;)\s*(?:extern\s+)?(?:u8|s8|char|unsigned\s+char)\s*\*\s*{table}\s*\[[^;]*\]\s*;"), &ctx);
        let local_index = has(&format!(r"\b{INTEGER}\s+{index}\s*;"), &prefix);
        let parameters = after_last(slice(&part.clean, 0, part.opening), name);
        let shadow = has(&format!(r"\b{table}\b"), &parameters) || has(&format!(r"\b{ident}\s+\*+\s*{table}\b"), &body);
        if array && local_index && !shadow && !has(&format!(r"(?&)\s*{index}\b"), &body)
            && !has(r"\b(?:goto|for|while|do|if|switch)\b", &prefix)
        {
            let writes = re(&format!(r"\b{index}\s*=(?!=)[^;{{}}]+;")).find_all(&prefix);
            if let Some(last) = writes.last() {
                let pos = part.opening + 1 + last[1].unwrap();
                let gap = slice(&part.clean, pos, start);
                if !has(&format!(r"\b{index}\s*(?:[+\-*/%&|^]?=|\+\+|--)|(?:\+\+|--)\s*{index}\b"), gap) {
                    positions.insert(0, pos);
                }
            }
        }
        let mut seen: Vec<usize> = vec![];
        for pos in positions {
            if seen.contains(&pos) { continue }
            seen.push(pos);
            let decl_text = g(&body, &decl, 1);
            let edits: Vec<Edit> = vec![
                (part.opening + 1, part.opening + 1, cat(&[&cs("\n"), decl_text, &cs("*"), &cs(fresh), &cs(";\n")])),
                (pos, pos, cs(&format!("\n{fresh} = &{table}[{index}];\n"))),
                (start + load[0].unwrap(), start + load[1].unwrap(), cs(&format!("(*{fresh})"))),
            ];
            result.push((cs("table_slot_lifetime"), edit(source, &edits)));
        }
        break;
    }
    // unsigned_assignment_reuse
    let decls = re(&format!(r"\b(s32|int)\s+({ident})\s*;")).find_all(&body);
    let exprs = re(&format!(r"\b({ident})\s*-\s*({ident})\s*;")).find_all(&body);
    for decl in &decls {
        let target = t(g(&body, decl, 2));
        if has(&format!(r"(?&)\s*{target}\b"), &body) { continue }
        for expression in &exprs {
            let operand = t(g(&body, expression, 1));
            let (es, ee) = (expression[0].unwrap(), expression[1].unwrap());
            if operand == target || !has(&format!(r"\bu32\s+{operand}\s*="), &body[..es]) { continue }
            let remaining = slice_from(&body, ee);
            let Some(following) = re(&format!(r"\b{target}\b")).search(remaining, 0) else { continue };
            if re(r"\s*=(?!=)").match_at(slice_from(remaining, following[1].unwrap()), 0).is_none() { continue }
            if has(&format!(r"\b{target}\b"), slice(&body, decl[1].unwrap(), es)) { continue }
            let off = part.opening + 1;
            let edits: Vec<Edit> = vec![
                (off + decl[2].unwrap(), off + decl[3].unwrap(), cs("u32")),
                (off + expression[2].unwrap(), off + expression[3].unwrap(), cs(&format!("({target} = {operand})"))),
            ];
            result.push((cs("unsigned_assignment_reuse"), edit(source, &edits)));
            break;
        }
    }
    // guard_forward_jump
    for hit in re(r"\bif\s*\(").find_all(&body) {
        let begin = part.opening + 1 + hit[0].unwrap();
        let Some(cond_end) = close_paren(&part.clean, part.opening + 1 + hit[1].unwrap() - 1).filter(|&c| c != 0) else { continue };
        let Some(arm) = re(r"\s*\{").match_at(slice_from(&part.clean, cond_end), 0) else { continue };
        let opening = cond_end + arm[1].unwrap() - 1;
        let Some(end) = close(&part.clean, opening, '{', '}').filter(|&c| c != 0) else { continue };
        let Some(tail) = re(r"\s*(return\s+[^;{}]+;)").match_at(slice_from(&part.clean, end), 0) else { continue };
        if !blank_text(slice(&part.clean, end + tail[1].unwrap(), part.end - 1)) { continue }
        let inner = slice(&part.clean, opening + 1, end - 1).to_vec();
        let Some(terminal) = re(r"\breturn\b[^;{}]*;\s*$").search(&inner, 0) else { continue };
        let before = rstrip(&inner[..terminal[0].unwrap()]).to_vec();
        if (!before.is_empty() && !";}".contains(*before.last().unwrap()))
            || before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count()
            || has(r"\b(?:goto|case|default)\b|(?<!:):(?!:)", &inner)
        { continue }
        let label = "__repair_guard_body";
        if has(&format!(r"\b{label}\b"), &part.clean) { continue }
        let guard = slice(source, begin, cond_end);
        let ret = slice(source, end + tail[2].unwrap(), end + tail[3].unwrap());
        let text = cat(&[guard, &cs(&format!(" {{ goto {label}; }}\n")), ret, &cs(&format!("\n{label}: ")), slice(source, opening, end)]);
        let edits: Vec<Edit> = vec![(begin, end + tail[1].unwrap(), text)];
        result.push((cs("guard_forward_jump"), edit(source, &edits)));
        break;
    }
    let mut uniq: Vec<(Text, Text)> = vec![];
    for r in result { if !uniq.contains(&r) { uniq.push(r) } }
    uniq.truncate(LIMIT);
    uniq
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "evidence_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, x)| tuple(&[s(f), s(x)]))),
        _ => None,
    }
}
