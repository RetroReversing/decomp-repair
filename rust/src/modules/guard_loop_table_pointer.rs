//! guard_loop_table_pointer.py: a global table read in a guarded `for`/`while` loop's body, read through a pointer the guard's
//! block sets. Complete.
use super::guard_symbol_pointer::{after_declarations, close_at, fresh, if_blocks};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "guard_loop_table_pointer";
const LIMIT: usize = 8;
const KEYWORDS: [&str; 10] = ["return", "sizeof", "if", "else", "while", "for", "do", "switch", "case", "goto"];

fn tables(text: &[char]) -> Vec<(Text, Text)> {
    let found = re_m(&format!(r"^[ \t]*extern\s+((?:struct\s+)?{IDENT})\s+({IDENT})\s*\[[^\]]*\]\s*;"));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in found.find_all(text) {
        let ty = text[m[2].unwrap()..m[3].unwrap()].to_vec();
        let nm = text[m[4].unwrap()..m[5].unwrap()].to_vec();
        if KEYWORDS.iter().any(|k| ty == cs(k)) {
            continue;
        }
        match out.iter_mut().find(|(k, _)| *k == nm) {
            Some(e) => e.1 = ty,
            None => out.push((nm, ty)),
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, lo, hi) = (&part.clean, part.opening + 1, part.end - 1);
    if re(r"\bvolatile\b").search(slice(clean, lo, hi), 0).is_some() {
        return vec![];
    }
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    let tables = tables(&both);
    if tables.is_empty() {
        return vec![];
    }
    let (mut out, mut seen): (Vec<(String, Text)>, Vec<Text>) = (vec![], vec![]);
    let (loop_re, read_re, brace) = (re(r"\b(?:for|while)\s*\("), re(&format!(r"(?<![\w.>])({IDENT})\s*\[")), re(r"\s*\{"));
    for (opening, closing) in if_blocks(clean, lo, hi) {
        for lp in finditer(&loop_re, clean, opening + 1, closing) {
            let head_open = lp[1].unwrap() - 1;
            let head_close = close_at(clean, head_open, '(', ')');
            let body = head_close.and_then(|h| brace.match_at(clean, h + 1));
            let Some(body) = body else { continue };
            let body_open = body[1].unwrap() - 1;
            let body_close = close_at(clean, body_open, '{', '}');
            let Some(body_close) = body_close.filter(|&b| b <= closing) else { continue };
            let mut reads: Vec<(Text, Vec<usize>)> = vec![];
            for read in read_re.find_all(slice(clean, body_open, body_close)) {
                let table = clean[body_open + read[2].unwrap()..body_open + read[3].unwrap()].to_vec();
                if tables.iter().any(|(n, _)| *n == table) {
                    let at = body_open + read[2].unwrap();
                    match reads.iter_mut().find(|(k, _)| *k == table) {
                        Some(e) => e.1.push(at),
                        None => reads.push((table, vec![at])),
                    }
                }
            }
            for (table, starts) in &reads {
                let Some(stem) = fresh(clean, "tp") else { continue };
                let first = (opening..clean.len()).find(|&i| clean[i] == '\n').map_or(0, |i| i + 1);
                let indent: Text = clean[first.min(clean.len())..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
                let after = after_declarations(clean, opening, closing);
                let uses: Vec<(usize, usize, Text)> = starts.iter().map(|&at| (at, at + table.len(), cs(&stem))).collect();
                let ty = &tables.iter().find(|(n, _)| n == table).unwrap().1;
                let mut spots = vec![after];
                if first != after {
                    spots.push(first);
                }
                for at in spots {
                    let mut decl = indent.clone();
                    decl.extend_from_slice(ty);
                    decl.extend(cs(" *"));
                    decl.extend(cs(&stem));
                    decl.extend(cs(" = "));
                    decl.extend_from_slice(table);
                    decl.extend(cs(";\n"));
                    let mut edits = vec![(at, at, decl)];
                    edits.extend(uses.iter().cloned());
                    let text = edit(source, &edits);
                    if text != source && !seen.contains(&text) {
                        seen.push(text.clone());
                        out.push((FAMILY.to_string(), text));
                    }
                }
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_loop_table_pointer.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
