//! integer_argument_early_local.py: an integer literal call argument held in a local set ahead of an unrelated statement.
//! `None` (ni) where Python raises (`int('007', 0)`, a `_insert_declaration` with no indented line) or reads an asm
//! literal in a spelling Rust does not parse (underscores, 0b/0o, non-ASCII).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span};
use super::store_run_order::insert_declaration;
use super::wave3_m_util::int0;
use super::cs;
use std::collections::HashSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "integer_argument_early_local";
const LIMIT: usize = 32;
const BACK: usize = 3;
const INT: &str = r"0[xX][0-9a-fA-F]+|\d+";
const NOT_STATEMENT: [&str; 9] = ["if", "while", "for", "switch", "return", "case", "else", "do", "goto"];

pub fn loaded(asm: &[char], value: u128) -> R<bool> {
    if asm.is_empty() { return Ok(true); }
    let forms = [value.to_string(), format!("0x{value:x}"), format!("0x{value:X}")];
    for hit in re(r"\b(?:li|addiu|ori)\s+\$\w+\s*,\s*(?:\$zero\s*,\s*)?(-?\w+)").find_all(asm) {
        let t: String = group(asm, &hit, 1).iter().collect();
        if forms.contains(&t) { return Ok(true); }
        let digits = t.strip_prefix('-').unwrap_or(&t);
        if !digits.is_ascii() || digits.contains('_') || digits.starts_with("0b") || digits.starts_with("0B") || digits.starts_with("0o") || digits.starts_with("0O") { return Err(()); }
        if t.starts_with('-') { continue; }
        // int(text, 0): a leading zero in a nonzero decimal raises ValueError, which Python skips.
        if let Ok(Some(v)) = int0(&cs(&t)) { if v == value { return Ok(true); } }
    }
    Ok(false)
}

pub fn declaration(text: &[char]) -> bool { !text.contains(&'(') && !text.contains(&'=') }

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
    let arg_re = re(&format!(r"(?:^|,)\s*({INT})\s*(?=,|$)"));
    // (statement index, call args start in statement, literal start in args, literal)
    let mut stack: Vec<(usize, usize, usize, Text)> = vec![];
    let mut register = vec![];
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
                if value == 0 || value == 1 || !loaded(asm, value)? { continue; }
                let k_at = span(&argument, 1).0;
                let index_of = args[..k_at].iter().filter(|&&c| c == ',').count();
                let item = (index, args_at, k_at, literal);
                if index_of >= 4 { stack.push(item) } else { register.push(item) }
            }
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    let mut done: HashSet<(usize, Text)> = HashSet::new();
    for (index, args_at, k_at, literal) in stack.into_iter().chain(register) {
        let lit: String = literal.iter().collect();
        let local = cs(&format!("k_{}", lit.to_uppercase().replace('X', "x")));
        if used.contains(&local) || done.contains(&(index, literal.clone())) { continue; }
        done.insert((index, literal.clone()));
        let hit = &statements[index];
        let at = span(hit, 2).0 + args_at + k_at;
        let mut spots = vec![index];
        for back in (index.saturating_sub(BACK)..index).rev() {
            let earlier = &statements[back];
            let between = slice(body, span(earlier, 0).1, span(&statements[back + 1], 1).0);
            let t = group(body, earlier, 2);
            let first = first_re.match_at(t, 0);
            let stop = between.contains(&'{') || between.contains(&'}') || match first {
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
            let child = edit(source, &[(at, at + literal.len(), local.clone()), (ts, ts, cs(&format!("{ls} = {lit};\n{indent}")))]);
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
        "integer_argument_early_local.variants" => {
            let asm = a.get(2).map_or(vec![], |x| text(x));
            Some(variants(&text(a[0]), &text(a[1]), &asm).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
