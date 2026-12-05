//! typeof_goto_web_split.py: independent promoted-byte locals (`__typeof__(*table + 0) var;`) split across goto-connected blocks.
//! Public Python-named function: `variants(source, name, header='', flags=None)`; `Err(Ni)` where Python raises (answered `ni`).
use super::csource::blank;
use super::integer_repair_support::{view, Decl, IDENT};
use super::join_tail_arm_split_repairs::{web_split_with, Ni};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "typeof_goto_web_split";
pub const LIMIT: usize = 8;

pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Result<Vec<(&'static str, Text)>, Ni> {
    for f in flags {
        let s: String = f.iter().collect();
        if ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"].iter().any(|p| s.starts_with(p)) {
            return Ok(vec![]);
        }
    }
    let mut joined = source.to_vec();
    joined.push('\n');
    joined.extend_from_slice(header);
    let context = blank(&joined);
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\b(?:volatile|_Atomic|asm|__asm__|setjmp|longjmp|__LINE__|__COUNTER__|__builtin_\w*|class|namespace|template|operator)\b|::")
        .search(&context, 0)
        .is_some()
    {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let body = part.body();
    let macros: BTreeSet<Text> =
        re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    if re(IDENT).find_all(body).iter().any(|m| macros.contains(group(body, m, 0))) || re(&format!(r"&&\s*{IDENT}\b")).search(body, 0).is_some() {
        return Ok(vec![]);
    }
    let decl_re = re(&format!(r"(__typeof__\s*\(\s*\*\s*({IDENT})\s*\+\s*0\s*\))\s+({IDENT})\s*;"));
    let mut result: Vec<(&'static str, Text)> = vec![];
    for m in finditer(&decl_re, &part.clean, part.opening + 1, part.end) {
        let (var, table) = (group(&part.clean, &m, 3).to_vec(), group(&part.clean, &m, 2).to_vec());
        let prefix = slice(&part.clean, part.opening + 1, m[0].unwrap());
        let opens = prefix.iter().filter(|&&c| c == '{').count();
        let closes = prefix.iter().filter(|&&c| c == '}').count();
        let last = rstrip(prefix).last().copied();
        if opens != closes || !matches!(last, None | Some(';') | Some('}')) {
            continue;
        }
        let table_text: String = escape(&table).iter().collect();
        if re(&format!(r"\bextern\s+unsigned\s+char\s+{table_text}\s*\[\s*\]\s*;")).search(&context, 0).is_none() {
            continue;
        }
        let var_text: String = escape(&var).iter().collect();
        let possible = format!(
            r"(?:__typeof__\s*\([^;{{}}]*\)|{IDENT}(?:\s+{IDENT})*)(?:\s+\**\s*|\s*\*+\s*){var_text}\s*(?=[;=,\[])"
        );
        let shadows = re(&possible).find_all(body).len();
        if shadows != 1 || re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{var_text}\b")).search(body, 0).is_some() {
            continue;
        }
        let decl = Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: (m[2].unwrap(), m[3].unwrap()), name_span: (m[6].unwrap(), m[7].unwrap()) };
        if let Some((text, _)) = web_split_with(source, name, &[decl], Some(&var))? {
            result.push((FAMILY, text));
            if result.len() >= LIMIT {
                break;
            }
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if !(2..=4).contains(&a.len()) || a[..2].iter().any(|x| *x == "none") || a.get(2) == Some(&"none") {
        return Some("ni".into());
    }
    let header = a.get(2).map_or(vec![], |h| text(h));
    let flags: Vec<Text> = match a.get(3) {
        None | Some(&"none") => vec![],
        Some(f) => items(f).into_iter().map(text).collect(),
    };
    match name {
        "typeof_goto_web_split.variants" => Some(match variants(&text(a[0]), &text(a[1]), &header, &flags) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(_) => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
