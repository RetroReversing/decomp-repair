//! repeated_stack_literal_local.py: one integer literal that several calls repeat, held in a local set early.
//! `variants(source, name, asm='')` answers `None` (ni) where Python raises (`int('007', 0)`, a literal past 128 bits,
//! an asm literal spelling Rust does not parse, `_insert_declaration` finding no indented line).
use super::cs;
use super::integer_argument_early_local::{declaration, loaded};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span};
use super::store_run_order::insert_declaration;
use super::wave3_m_util::int0;
use std::collections::HashSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "repeated_stack_literal_local";
const LIMIT: usize = 16;
const BACK: usize = 12;
const INT: &str = r"0[xX][0-9a-fA-F]+|\d+";
const NOT_STATEMENT: [&str; 9] = ["if", "while", "for", "switch", "return", "case", "else", "do", "goto"];

fn is_upper(s: &str) -> bool { s.chars().any(|c| c.is_uppercase()) && !s.chars().any(|c| c.is_lowercase()) }

fn run(source: &[char], name: &[char], asm: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let body = &part.clean;
    if re_m(r"\b(?:volatile|asm|__asm__)\b|^\s*#").search(slice(body, part.opening, part.end), 0).is_some() { return Ok(vec![]); }
    let used: HashSet<Text> = re(IDENT).find_all(slice(body, part.opening, part.end)).iter().map(|m| body[part.opening + m[0].unwrap()..part.opening + m[1].unwrap()].to_vec()).collect();
    let statement = re_m(r"^([ \t]*)([^\n{};]*;)[ \t]*$");
    let statements: Vec<Vec<Option<usize>>> = finditer(&statement, body, part.opening + 1, part.end)
        .into_iter()
        .filter(|hit| matches!(rstrip(slice(body, 0, span(hit, 1).0)).last(), None | Some(';') | Some('{') | Some('}')))
        .collect();
    let first_re = re(r"\s*(\w+)");
    let call_re = re(&format!(r"(?<![\w.>])({IDENT})\s*\(([^()]*)\)"));
    let arg_re = re(&format!(r"(?:^|,)\s*({INT})(?=\s*(?:&\s*(?:{INT})\s*)?(?:,|$))"));
    // value -> [(statement index, absolute start of the literal, literal)], in first-seen order
    let mut sites: Vec<(u128, Vec<(usize, usize, Text)>)> = vec![];
    for (index, hit) in statements.iter().enumerate() {
        let text = group(body, hit, 2);
        let Some(first) = first_re.match_at(text, 0) else { continue };
        let f: String = group(text, &first, 1).iter().collect();
        if NOT_STATEMENT.contains(&f.as_str()) || declaration(text) { continue; }
        for call in call_re.find_all(text) {
            let callee: String = group(text, &call, 1).iter().collect();
            if NOT_STATEMENT.contains(&callee.as_str()) || callee == "sizeof" || callee.starts_with("M2C_") || is_upper(&callee) { continue; }
            let args = group(text, &call, 2);
            let args_at = span(&call, 2).0;
            for argument in arg_re.find_all(args) {
                let literal = group(args, &argument, 1).to_vec();
                let Ok(Some(value)) = int0(&literal) else { return Err(()) };
                let k_at = span(&argument, 1).0;
                if value == 0 || value == 1 || args[..k_at].iter().filter(|&&c| c == ',').count() < 4 { continue; }
                let at = span(hit, 2).0 + args_at + k_at;
                match sites.iter_mut().find(|(v, _)| *v == value) {
                    Some((_, found)) => found.push((index, at, literal)),
                    None => sites.push((value, vec![(index, at, literal)])),
                }
            }
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (value, found) in sites {
        let with: Vec<usize> = found.iter().map(|f| f.0).collect();
        let distinct: HashSet<usize> = with.iter().copied().collect();
        if distinct.len() < 2 || with.len() != distinct.len() || !loaded(asm, value)? { continue; }
        let lit: String = found[0].2.iter().collect();
        let local = cs(&format!("k_{}", lit.to_uppercase().replace('X', "x")));
        if used.contains(&local) { continue; }
        let first = *with.iter().min().unwrap();
        let mut spots = vec![first];
        for back in (first.saturating_sub(BACK)..first).rev() {
            let earlier = &statements[back];
            let between = slice(body, span(earlier, 0).1, span(&statements[back + 1], 1).0);
            let t = group(body, earlier, 2);
            let stop = between.contains(&'{') || between.contains(&'}') || match first_re.match_at(t, 0) {
                None => true,
                Some(f) => NOT_STATEMENT.contains(&group(t, &f, 1).iter().collect::<String>().as_str()),
            } || declaration(t);
            if stop { break; }
            spots.push(back);
        }
        let ls: String = local.iter().collect();
        for spot in spots {
            let target = &statements[spot];
            let ts = span(target, 2).0;
            let indent: String = group(body, target, 1).iter().collect();
            let mut edits: Vec<(usize, usize, Text)> = found.iter().map(|(_, at, literal)| (*at, *at + literal.len(), local.clone())).collect();
            edits.push((ts, ts, cs(&format!("{ls} = {lit};\n{indent}"))));
            let child = edit(source, &edits);
            if let Some(moved) = view(&child, name) {
                out.push((FAMILY.to_string(), insert_declaration(&child, &moved, &format!("s32 {ls};"))?));
            }
        }
    }
    let mut unique: Vec<(String, Text)> = vec![];
    for item in out { if !unique.contains(&item) { unique.push(item); } }
    unique.truncate(LIMIT);
    Ok(unique)
}

/// `variants(source, name, asm='')`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> { run(source, name, asm).ok() }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_stack_literal_local.variants" => {
            let asm = a.get(2).map_or(vec![], |x| text(x));
            Some(variants(&text(a[0]), &text(a[1]), &asm).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
