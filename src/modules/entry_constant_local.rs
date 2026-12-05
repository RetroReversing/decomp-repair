//! entry_constant_local.py: a byte constant compared in a loop, written as a local set among the entry assignments.
//! Complete for every argument.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{grp, span, strip};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "entry_constant_local";
const LIMIT: usize = 8;

/// `_value(text)`: `int(text, 16 or 10)`, capped (only the 0x80..=0xFFFF range is asked about).
fn value(text: &[char]) -> u64 {
    let hex = text.len() > 1 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X');
    let (digits, base) = if hex { (&text[2..], 16) } else { (text, 10) };
    let mut v: u64 = 0;
    for c in digits {
        v = (v * base + c.to_digit(16).unwrap() as u64).min(1 << 40);
    }
    v
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|volatile)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let base = part.opening + 1;
    let Some(loop_) = re(r"(?<![\w.>])(?:do\s*\{|for\s*\(|while\s*\()").search(slice(clean, 0, part.end), base) else { return vec![] };
    let loop_start = loop_[0].unwrap();
    let compare = re(r"(!=|==)\s*(0[xX][0-9A-Fa-f]{2,}|[0-9]{3,})[uU]?\b");
    let mut counts: Vec<(Text, Vec<Vec<Option<usize>>>)> = vec![];
    for hit in finditer(&compare, clean, loop_start, part.end) {
        let lit = grp(clean, &hit, 2).unwrap().to_vec();
        let v = value(&lit);
        if (0x80..=0xFFFF).contains(&v) {
            match counts.iter_mut().find(|(l, _)| *l == lit) {
                Some((_, hits)) => hits.push(hit),
                None => counts.push((lit, vec![hit])),
            }
        }
    }
    let literals: Vec<&(Text, Vec<Vec<Option<usize>>>)> = counts.iter().filter(|(_, hits)| hits.len() >= 2).collect();
    if literals.is_empty() {
        return vec![];
    }
    let before = slice(clean, base, loop_start);
    let lines = re_m(r"(?m)^([ \t]*)[A-Za-z_]\w*\s*=\s*(?:0[xX][0-9A-Fa-f]+|-?[0-9]+)\s*;[ \t]*\n").find_all(before);
    let mut end = before.len();
    let mut run: Vec<&Vec<Option<usize>>> = vec![];
    for hit in lines.iter().rev() {
        if !strip(slice(before, hit[1].unwrap(), end)).is_empty() {
            break;
        }
        run.insert(0, hit);
        end = hit[0].unwrap();
    }
    if run.is_empty() {
        return vec![];
    }
    let mut found = vec![];
    for (literal, hits) in literals.iter().take(2) {
        let lower: String = literal.iter().map(|c| c.to_ascii_lowercase()).collect();
        let local = format!("const_{lower}");
        if re(&format!(r"(?<![\w.>]){local}\b")).search(clean, 0).is_some() {
            continue;
        }
        let replace: Vec<Edit> = hits.iter().map(|h| { let (a, b) = span(h, 2); (a, b, cs(&local)) }).collect();
        let lit: String = literal.iter().collect();
        let indent: String = grp(before, run[0], 1).unwrap().iter().collect();
        let declaration: Edit = (base, base, cs(&format!("\n    s32 {local};")));
        for place in 0..=run.len() {
            let at = base + if place < run.len() { run[place][0].unwrap() } else { run[run.len() - 1][1].unwrap() };
            let mut edits = vec![declaration.clone(), (at, at, cs(&format!("{indent}{local} = {lit};\n")))];
            edits.extend(replace.iter().cloned());
            found.push((cs(FAMILY), edit(source, &edits)));
            if found.len() >= LIMIT {
                return found;
            }
        }
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_constant_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
