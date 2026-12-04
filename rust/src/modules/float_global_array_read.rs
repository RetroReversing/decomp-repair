//! float_global_array_read.py: a float global the target reads through a register of its own, declared as an unsized array
//! and read as `G[0]`. `variants(source, name, header, asm)` answers every case (no part left to Python).
use super::csource::{blank, splitlines, strip, rfind_char};
use super::float_literal_global::{declared_float, reads};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, lstrip, re, slice, slice_from, Edit};
use super::wave3_m_util::sub;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "float_global_array_read";
const MAX_GLOBALS: usize = 4;
const MAX_CHILDREN: usize = 24;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_register_loads`.
fn register_loads(symbol: &[char], asm: &[char]) -> bool {
    let mut through_register = false;
    let pattern = re(&format!(r"%(?:hi|lo|gp_rel)\(\s*{}\s*(?:[+-][^)]*)?\)", esc(symbol)));
    let comment = re(r"/\*.*?\*/");
    let high_re = re(r"lui\s+\$(\w+)\s*,\s*%hi\(");
    let base_re = re(r"\$(?:at|gp)\s*\)");
    for line in splitlines(asm) {
        if pattern.search(line, 0).is_none() {
            continue;
        }
        let code = strip(&sub(&comment, &cs(" "), line, 0)).to_vec();
        if let Some(high) = high_re.match_at(&code, 0) {
            if group(&code, &high, 1) == cs("at").as_slice() {
                return false;
            }
            through_register = true;
            continue;
        }
        if base_re.search(&code, 0).is_some() {
            return false;
        }
    }
    through_register
}

/// `_boundaries`: (start, stop) of each statement of the top block that ends at depth 0.
fn boundaries(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    let (mut depth, mut start) = (0i64, None::<usize>);
    let text = slice(clean, 0, end.saturating_sub(1));
    let tail = re(r"(?:else|while)\b");
    let tail_else = re(r"else\b");
    let mut at = opening + 1;
    while at < text.len() {
        let c = text[at];
        if start.is_none() && !py_isspace(c) {
            start = Some(at);
        }
        if "({[".contains(c) {
            depth += 1;
        } else if ")}]".contains(c) {
            depth -= 1;
            if c == '}' && depth == 0 && start.is_some() {
                let after = lstrip(slice_from(text, at + 1));
                if tail.match_at(after, 0).is_none() {
                    spans.push((start.unwrap(), at + 1));
                    start = None;
                }
            }
        } else if c == ';' && depth == 0 && start.is_some() {
            let after = lstrip(slice_from(text, at + 1));
            if tail_else.match_at(after, 0).is_none() {
                spans.push((start.unwrap(), at + 1));
                start = None;
            }
        }
        at += 1;
    }
    spans
}

fn is_declaration(statement: &[char]) -> bool {
    let decl = re(&format!(
        r"(?:(?:unsigned|signed|const|register|static)\s+)*(?:{IDENT})\s+\**\s*{IDENT}(?:\s*,\s*\**\s*{IDENT})*\s*(?:=[^;]*)?;\s*$"
    ));
    decl.match_at(statement, 0).is_some() && re(r"(?:return|goto|break|continue|else|do)\b").match_at(statement, 0).is_none()
}

/// `variants(source, name, header='', asm='')`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(String, Text)> {
    if asm.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let mut outside = blank(slice(source, 0, part.opening));
    outside.push(' ');
    outside.extend(blank(slice_from(source, part.end)));
    let body = slice(source, part.opening, part.end);
    let used: Vec<Text> = re(IDENT).find_all(body).iter().map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let mut out: Vec<(String, Text)> = vec![];
    let mut taken = 0;
    let declaration = re(&format!(r"(?m)^([ \t]*)extern[ \t]+(f32|float|f64|double)[ \t]+({IDENT})[ \t]*;"));
    for found in declaration.find_all(&outside) {
        let symbol = group(&outside, &found, 3).to_vec();
        if taken >= MAX_GLOBALS || out.len() >= MAX_CHILDREN {
            break;
        }
        if !used.contains(&symbol) || symbol == name || re(&format!(r"\b{}\b", esc(&symbol))).search(header, 0).is_some() {
            continue;
        }
        if !declared_float(&symbol, &[source]) || !register_loads(&symbol, asm) {
            continue;
        }
        let Some(spans) = reads(&part, &symbol) else { continue };
        let uses = re(&format!(r"(?<![\w.]){}\b", esc(&symbol))).find_all(&outside).len();
        let declared = re(&format!(r"\b{}\b[ \t]*;", esc(&symbol))).find_all(&outside).len();
        if uses > declared {
            continue;
        }
        let start = found[4].unwrap();
        if start >= part.opening {
            continue;
        }
        let kind = group(&outside, &found, 2).to_vec();
        let mut text = group(&outside, &found, 1).to_vec();
        text.extend(cs("extern "));
        text.extend_from_slice(&kind);
        text.push(' ');
        text.extend_from_slice(&symbol);
        text.extend(cs("[];"));
        let decl: Edit = (found[0].unwrap(), found[1].unwrap(), text);
        taken += 1;
        let mut edits = vec![decl.clone()];
        let element: Text = { let mut e = symbol.clone(); e.extend(cs("[0]")); e };
        edits.extend(spans.iter().map(|&(a, b)| (a, b, element.clone())));
        push_unique(&mut out, edit(source, &edits));
        let mut local = cs("held_");
        local.extend_from_slice(&symbol);
        if used.contains(&local) {
            continue;
        }
        let top = boundaries(&part.clean, part.opening, part.end);
        let Some(first) = top.iter().position(|&(a, b)| a <= spans[0].0 && spans[0].0 < b) else { continue };
        let line = rfind_char(source, '\n', top[first].0) + 1;
        let lead: Text = source[line as usize..top[first].0].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let indent: Text = if lead.is_empty() { cs("    ") } else { lead };
        let sym_use = re(&format!(r"(?<![\w.]){}\b", esc(&symbol)));
        for index in 0..=first {
            let statement = slice(source, top[index].0, top[index].1);
            if index < first && is_declaration(statement) {
                continue;
            }
            if index < first && sym_use.search(statement, 0).is_some() {
                continue;
            }
            let at = top[index].0;
            let mut declare = cs("\n");
            declare.extend_from_slice(&indent);
            declare.extend_from_slice(&kind);
            declare.push(' ');
            declare.extend_from_slice(&local);
            declare.push(';');
            let mut load = local.clone();
            load.extend(cs(" = "));
            load.extend_from_slice(&symbol);
            load.extend(cs("[0];\n"));
            load.extend_from_slice(&indent);
            let mut edits = vec![decl.clone(), (part.opening + 1, part.opening + 1, declare), (at, at, load)];
            edits.extend(spans.iter().map(|&(a, b)| (a, b, local.clone())));
            push_unique(&mut out, edit(source, &edits));
            if out.len() >= MAX_CHILDREN {
                break;
            }
        }
    }
    // `dict.fromkeys(out)`: duplicates removed, first occurrence kept
    let mut seen: Vec<(String, Text)> = vec![];
    for item in out {
        if !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen
}

fn push_unique(out: &mut Vec<(String, Text)>, child: Text) {
    // Python appends every child (including repeats) and dedups at the end: the count limit sees the repeats.
    out.push((FAMILY.to_string(), child));
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_global_array_read.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] }, &if a.len() > 3 { text(a[3]) } else { vec![] });
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
