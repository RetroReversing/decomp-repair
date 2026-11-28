//! float_comparisons_shared_arm.py: offer two direct float branches to an existing else arm.
//! Texts are `&[char]`, every index a code-point offset.
use super::csource::{find, rfind_char, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice};
use super::{cs, escape};

const FAMILY: &str = "float_comparisons_shared_arm";
const LIMIT: usize = 8;
const FLOAT: &str = r"-?(?:[0-9]+\.[0-9]*|[0-9]*\.[0-9]+)[fF]";

type Text = Vec<char>;

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `evidence(asm)`: two MIPS floating comparisons of one register branch to the same target.
pub fn evidence(asm: &[char]) -> bool {
    let text = sub(&re(r"/\*[^\n]*?\*/"), asm, &[]);
    let pattern = re_m(r"^[ \t]*c\.eq\.s[ \t]+\$(\w+)\s*,\s*\$\w+\s*\n(?:[ \t]*nop[ \t]*\n){0,4}[ \t]*bc1t(?:l)?[ \t]+(\.L\w+)\b");
    let mut counts: Vec<((Text, Text), usize)> = vec![];
    for m in pattern.find_all(&text) {
        let key = (group(&text, &m, 1).to_vec(), group(&text, &m, 2).to_vec());
        match counts.iter_mut().find(|(k, _)| *k == key) {
            Some((_, c)) => *c += 1,
            None => counts.push((key, 1)),
        }
    }
    counts.iter().any(|(_, c)| *c >= 2)
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(String, Text)> {
    if !evidence(asm) { return vec![]; }
    let (Some(part), Some(span)) = (view(source, name), find(source, name)) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&part.clean, span.0, part.end), 0).is_some() { return vec![]; }
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;").search(&macros, 0).is_some()
        || re_m(r"^\s*#\s*(?:define|undef)\s+f32\b").search(&macros, 0).is_some() { return vec![]; }
    let clean = &part.clean;
    let cond_re = re(&format!(r"\s*\(\s*({IDENT})\s*!=\s*({FLOAT})\s*\)\s*&&\s*\(\s*\1\s*!=\s*({FLOAT})\s*\)\s*\Z"));
    let mut out = vec![];
    for head in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let (hs, he) = (head[0].unwrap(), head[1].unwrap());
        let Some(cond_end) = close_paren(clean, he - 1) else { continue };
        let cond_text = slice(clean, he, cond_end - 1);
        let Some(condition) = cond_re.match_at(cond_text, 0) else { continue };
        let (var, a, b) = (group(cond_text, &condition, 1).to_vec(), group(cond_text, &condition, 2).to_vec(), group(cond_text, &condition, 3).to_vec());
        let v = esc(&var);
        let decl = re(&format!(r"\bf32\s+{v}\s*;")).find_all(slice(clean, part.opening, part.end)).len();
        if decl != 1 || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{v}\b")).search(&macros, 0).is_some() { continue; }
        let Some(opening) = re(r"\s*\{").match_at(slice(clean, cond_end, part.end), 0) else { continue };
        let first_open = cond_end + opening[1].unwrap() - 1;
        let Some(first_end) = close(clean, first_open, '{', '}') else { continue };
        let Some(other) = re(r"\s*else\s*\{").match_at(slice(clean, first_end, part.end), 0) else { continue };
        let second_open = first_end + other[1].unwrap() - 1;
        let Some(second_end) = close(clean, second_open, '{', '}') else { continue };
        let arms = slice(clean, first_open, second_end);
        if re(&format!(r"\b(?:case|default|goto|break|continue|return|static)\b|\b{IDENT}\s*:(?!:)")).search(arms, 0).is_some()
            || re(r"/[*/]|#").search(slice(source, hs, second_end), 0).is_some() { continue; }
        let mut index = 0;
        while re(&format!(r"\bbranch_(?:else|done)_{index}\b")).search(&macros, 0).is_some() { index += 1; }
        let other_label = cs(&format!("branch_else_{index}"));
        let done_label = cs(&format!("branch_done_{index}"));
        let line_start = (rfind_char(source, '\n', hs) + 1) as usize;
        let indent: Text = slice(source, line_start, hs).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let first = slice(source, first_open, first_end);
        let second = slice(source, second_open, second_end);
        let mut rep: Text = vec![];
        let mut push = |t: &[char]| rep.extend_from_slice(t);
        for lit in [&a, &b] {
            push(&cs("if ("));
            push(&var);
            push(&cs(" == "));
            push(lit);
            push(&cs(") goto "));
            push(&other_label);
            push(&cs(";\n"));
            push(&indent);
        }
        push(first);
        push(&cs("\n"));
        push(&indent);
        push(&cs("goto "));
        push(&done_label);
        push(&cs(";\n"));
        push(&other_label);
        push(&cs(":\n"));
        push(&indent);
        push(second);
        push(&cs("\n"));
        push(&done_label);
        push(&cs(":;"));
        out.push((FAMILY.to_string(), edit(source, &[(hs, second_end, rep)])));
        if out.len() >= LIMIT { break; }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_comparisons_shared_arm.variants" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "float_comparisons_shared_arm.evidence" => Some(b(evidence(&text(a[0])))),
        _ => None,
    }
}
