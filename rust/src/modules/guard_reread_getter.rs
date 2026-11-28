//! guard_reread_getter.py: a field guarded, read again into a local and guarded again: the second read through an inline getter.
//! `None` (ni): the Python raises (the function's name is not found in its own head).
use super::integer_repair_support::{edit, view, View, INTEGER};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "guard_reread_getter";
const MAX_CHILDREN: usize = 3;
const IDENT: &str = r"[A-Za-z_]\w*";
const CONSTANT: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uU]?|-1|NULL";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn read_pattern() -> String {
    format!(
        r"(?:M2C_FIELD\(\s*{IDENT}\s*,\s*[\w ]+[\s*]*\*\s*,\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)\s*\)|\(\s*\(\s*{IDENT}\s*\*\s*\)\s*{IDENT}\s*\)->{IDENT}|{IDENT}->{IDENT}(?:\.{IDENT})*|\*\s*\(\s*[\w ]+\*\s*\)\s*\(\s*\(\s*(?:char|[su]8)\s*\*\s*\)\s*{IDENT}\s*\+\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)\s*\))"
    )
}

/// `_base(read)`: the match (captures) of the pointer's name in a field read.
fn base(read: &[char]) -> Option<Vec<Option<usize>>> {
    for p in [
        format!(r"M2C_FIELD\(\s*({IDENT})"),
        format!(r"\*\s*\)\s*({IDENT})\s*\)->"),
        format!(r"(?<![\w)])({IDENT})->"),
        format!(r"\*\s*\)\s*({IDENT})\s*\+"),
    ] {
        if let Some(h) = re(&p).search(read, 0) {
            return Some(h);
        }
    }
    None
}

fn pointer_type(part: &View, name: &[char], base_name: &[char]) -> Option<Text> {
    let head = slice(&part.clean, 0, part.opening);
    let from = match head.windows(name.len().max(1)).rposition(|w| w == name) {
        Some(i) if !name.is_empty() => i,
        _ => head.len().saturating_sub(1), // Python's `head[-1:]` for a rfind of -1
    };
    let mut text: Text = head[from..].to_vec();
    text.extend_from_slice(part.body());
    let b: String = base_name.iter().collect();
    let pat = format!(
        r"(?:^|(?<=[(,;{{}}]))\s*((?:(?:struct|union|unsigned|signed|const)\s+)*{IDENT})\s*(\*+)\s*{b}\s*(?=[,);=])"
    );
    let hit = re(&pat).search(&text, 0)?;
    let mut out: Text = group(&text, &hit, 1).to_vec();
    out.push(' ');
    out.extend_from_slice(group(&text, &hit, 2));
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    let body = part.body();
    let shift = part.opening + 1;
    let mut result: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<(Text, Text)> = vec![];
    let guard_re = re(&format!(r"\bif\s*\(\s*({})\s*!=\s*({CONSTANT})\s*\)\s*\{{", read_pattern()));
    for guard in finditer(&guard_re, body, 0, body.len()) {
        let read = group(body, &guard, 1).to_vec();
        let constant = group(body, &guard, 2).to_vec();
        let copy_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*{}\s*;", esc(&read)));
        let Some(copy) = copy_re.search(body, guard[1].unwrap()) else { continue };
        let local = group(body, &copy, 1).to_vec();
        if seen.contains(&(read.clone(), local.clone())) {
            continue;
        }
        seen.push((read.clone(), local.clone()));
        let l = esc(&local);
        if re(&format!(r"\b{INTEGER}\s+{l}\s*;")).search(body, 0).is_none() {
            continue;
        }
        let again = re(&format!(r"\bif\s*\(\s*{l}\s*[!=]=\s*{}\s*\)", esc(&constant))).search(body, copy[1].unwrap());
        let b = base(&read);
        let (Some(_), Some(b)) = (again, b) else { continue };
        let base_name = group(&read, &b, 1).to_vec();
        let Some(pointer) = pointer_type(&part, name, &base_name) else { continue };
        let local_s: String = local.iter().collect();
        let mut getter = format!("__repair_{local_s}_or_none");
        while re(&format!(r"\b{getter}\b")).search(&part.clean, 0).is_some() {
            getter.push('_');
        }
        let (b0, b1) = span(&b, 1);
        let mut inner: Text = read[..b0].to_vec();
        inner.push('p');
        inner.extend_from_slice(&read[b1..]);
        let (pointer_s, inner_s, constant_s): (String, String, String) =
            (pointer.iter().collect(), inner.iter().collect(), constant.iter().collect());
        let helper = format!(
            "static inline int {getter}({pointer_s}p) {{\n    if ({inner_s} != {constant_s}) {{\n        return {inner_s};\n    }}\n    return {constant_s};\n}}\n"
        );
        let name_s: String = name.iter().collect();
        let head = slice(&part.clean, 0, part.opening);
        let at = re(&format!(r"\b{name_s}\s*\(")).find_all(head).iter().map(|m| m[0].unwrap()).max()?;
        let at = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let start = shift + copy[0].unwrap();
        let base_s: String = base_name.iter().collect();
        let edits = vec![
            (at, at, cs(&helper)),
            (start, shift + copy[1].unwrap(), cs(&format!("{local_s} = {getter}({base_s});"))),
        ];
        result.push((cs(FAMILY), edit(source, &edits)));
        if result.len() >= MAX_CHILDREN {
            break;
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_reread_getter.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
