//! stored_symbol_value_argument_address.py: a global stored with a constant, then passed as `SYM + K`: the address plus K.
//! Complete for every argument.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "stored_symbol_value_argument_address";
const LIMIT: usize = 6;
const INT: &str = r"0[xX][0-9a-fA-F]+|\d+";
const NOT_STATEMENT: [&str; 9] = ["if", "while", "for", "switch", "return", "case", "else", "do", "goto"];

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = &part.clean;
    if re_m(r"\b(?:volatile|asm|__asm__)\b|^\s*#").search(slice(body, part.opening, part.end), 0).is_some() { return vec![]; }
    let mut scalars: Vec<Text> = vec![];
    let ext = re(&format!(r"\bextern\s+(?:const\s+)?[A-Za-z_][\w ]*?\s+({IDENT})\s*;"));
    for m in ext.find_all(slice(body, 0, part.opening)) {
        let t = group(body, &m, 1).to_vec();
        if !scalars.contains(&t) { scalars.push(t); }
    }
    let call_re = re(&format!(r"(?<![\w.>])({IDENT})\s*\(([^()]*)\)"));
    let arg_re = re(&format!(r"(?:^|,)\s*({IDENT})\s*[-+]\s*(?:{INT})\s*(?=,|$)"));
    let mut out: Vec<(String, Text)> = vec![];
    for call in finditer(&call_re, body, part.opening, part.end) {
        let callee: String = group(body, &call, 1).iter().collect();
        if NOT_STATEMENT.contains(&callee.as_str()) || callee == "sizeof" || callee.starts_with("M2C_") { continue; }
        let args = group(body, &call, 2);
        let args_start = span(&call, 2).0;
        for argument in arg_re.find_all(args) {
            let symbol = group(args, &argument, 1);
            if !scalars.iter().any(|s| s == symbol) { continue; }
            let before = slice(body, part.opening, span(&call, 0).0);
            let sym: String = symbol.iter().collect();
            let stored = re_m(&format!(r"^[ \t]*{sym}\s*=\s*(?:(?:{INT})|-\s*(?:{INT}))\s*;"));
            if stored.search(before, 0).is_none() { continue; }
            let at = args_start + span(&argument, 1).0;
            let item = (FAMILY.to_string(), edit(source, &[(at, at, cs("&"))]));
            if !out.contains(&item) { out.push(item); }
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_symbol_value_argument_address.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
