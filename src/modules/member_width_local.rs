//! member_width_local.py: a word local that only ever holds a byte or halfword struct member (and small constants),
//! declared that narrow. `variants` answers `None` where Python raises (`int('08', 0)` on a constant written with a
//! leading zero, or one beyond 128 bits): keep the Python there.
//!
//! The declaration may set the local (`s32 id = e->id;`): its value is one of the assignments read. A GBA function
//! (old_agbcc -mthumb-interwork -O2) that kept a `u8` member that way: 560 -> 0.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, IDENT};
use super::wave3_m_util::{finditer, fullmatch, grp, int0, span};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;
const LIMIT: usize = 4;

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn string(t: &[char]) -> String {
    t.iter().collect()
}
fn spelling(t: &str) -> Option<&'static str> {
    Some(match t {
        "u8" | "unsigned char" => "u8",
        "s8" | "signed char" => "s8",
        "u16" | "unsigned short" => "u16",
        "s16" | "short" | "signed short" => "s16",
        _ => return None,
    })
}
fn range(kind: &str) -> (i128, i128) {
    match kind {
        "u8" => (0, 0xFF),
        "s8" => (-0x80, 0x7F),
        "u16" => (0, 0xFFFF),
        _ => (-0x8000, 0x7FFF),
    }
}

/// `member_types(text)`: member name -> the narrow type every struct or union in `text` declares it with (`None`: not
/// one narrow type), in the order the names were first seen.
pub fn member_types(text: &[char]) -> Vec<(Text, Option<&'static str>)> {
    let clean = blank(text);
    let mut found: Vec<(Text, Option<&'static str>)> = vec![];
    let aggregate = re(&format!(r"\b(?:struct|union)(?:\s+{IDENT})?\s*\{{"));
    let member = rx(&[&cs(&format!(r"(?<=[;{{}}])\s*([A-Za-z_][\w \t]*?)[ \t]+({IDENT})\s*(?=;)"))], 0);
    for a in aggregate.find_all(&clean) {
        let opening = a[1].unwrap() - 1;
        let closing = match close(&clean, opening, '{', '}') {
            Some(c) if c != 0 => c,
            _ => continue,
        };
        for m in finditer(&member, &clean, opening, closing) {
            let ty: Vec<String> = grp(&clean, &m, 1).unwrap().split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(string).collect();
            let kind = spelling(&ty.join(" "));
            let name = grp(&clean, &m, 2).unwrap().to_vec();
            match found.iter_mut().find(|(n, _)| *n == name) {
                Some(e) => {
                    if e.1 != kind {
                        e.1 = None;
                    }
                }
                None => found.push((name, kind)),
            }
        }
    }
    found
}

/// `_held(body, local, members)`: the one narrow type every assignment of `local` in `body` fits. `Err`: Python raises.
fn held(body: &[char], local: &[char], members: &[(Text, Option<&'static str>)]) -> Result<Option<&'static str>, ()> {
    let w = string(&escape(local));
    let word = format!(r"\b{w}\b");
    if re(&format!(r"(?:\+\+|--)\s*{word}|{word}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)=)|(?&)\s*{word}")).search(body, 0).is_some() {
        return Ok(None);
    }
    let values: Vec<Text> = re(&format!(r"(?<![\w.>]){w}\s*=(?!=)([^;]*);"))
        .find_all(body)
        .iter()
        .map(|h| strip(grp(body, h, 1).unwrap()).to_vec())
        .collect();
    let access = format!(r"{IDENT}(?:\s*\[[^\][;=]*\])?(?:\s*(?:\.|->)\s*{IDENT}(?:\s*\[[^\][;=]*\])?)*\s*(?:\.|->)\s*({IDENT})");
    let number = r"-?\s*(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";
    let mut kinds: Vec<Option<&'static str>> = vec![];
    let mut numbers: Vec<i128> = vec![];
    for value in &values {
        if let Some(a) = fullmatch(&[&cs(&access)], 0, value) {
            let member = grp(value, &a, 1).unwrap();
            let kind = members.iter().find(|(n, _)| n == member).and_then(|e| e.1);
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        } else if fullmatch(&[&cs(number)], 0, value).is_some() {
            let stripped: Text = value.iter().copied().filter(|&c| !(crate::scan::py_isspace(c) || c == 'u' || c == 'U')).collect();
            let (neg, digits) = match stripped.first() {
                Some('-') => (true, &stripped[1..]),
                _ => (false, &stripped[..]),
            };
            let v = int0(digits)?.ok_or(())? as i128;
            numbers.push(if neg { -v } else { v });
        } else {
            return Ok(None);
        }
    }
    if kinds.len() != 1 || kinds[0].is_none() {
        return Ok(None);
    }
    let kind = kinds[0].unwrap();
    let (low, high) = range(kind);
    Ok(if numbers.iter().all(|&n| low <= n && n <= high) { Some(kind) } else { None })
}

/// `variants(source, name, header)`: at most four proposals.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((s0, s1)) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[s0.min(clean.len())..].iter().position(|&c| c == '{').map(|p| p + s0) else { return Some(vec![]) };
    let mut joined = header.to_vec();
    joined.extend(cs("\n;"));
    joined.extend_from_slice(source);
    let members = member_types(&joined);
    let s1c = s1.min(clean.len());
    let body = &clean[opening..s1c];
    let word = rx(&[&cs(&format!(r"^([ \t]*)(s32|int|signed int)([ \t]+)({IDENT})[ \t]*(?:;|=(?!=))"))], MULTILINE);
    let mut out: Vec<(String, Text)> = vec![];
    for d in finditer(&word, &clean, opening, s1c) {
        let kind = held(body, grp(&clean, &d, 4).unwrap(), &members).ok()?;
        if let Some(kind) = kind {
            let (ts, te) = span(&d, 2);
            let mut t = source[..ts].to_vec();
            t.extend(cs(kind));
            t.extend_from_slice(&source[te..]);
            out.push(("member_width_local".to_string(), t));
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_width_local.member_types" => Some(list(&member_types(&text(a[0])), |(k, v)| {
            format!("[{},{}]", s(k), opt(*v, |x| s(&cs(x))))
        })),
        "member_width_local.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &[]).unwrap().iter().map(|(_, t)| string(t)).collect()
    }

    const HEAD: &str = "typedef struct { u8 pad0[2]; u8 id; s32 kind; } Ent;\n";

    #[test]
    fn a_local_set_in_its_declaration_takes_the_members_width() {
        let src = format!("{HEAD}void f(Ent *e) {{\n    s32 id = e->id;\n    s32 kind = e->kind;\n    if (id != 0xFF) {{\n        g(id, kind);\n    }}\n}}\n");
        assert_eq!(run(&src), vec![src.replace("s32 id =", "u8 id =")]);
    }

    #[test]
    fn a_wider_value_a_step_or_a_second_declarator_keeps_the_word() {
        for body in ["s32 id = e->id;\n    id = e->kind;", "s32 id = e->id;\n    id++;", "s32 id = e->id, n;", "s32 id = e->id + 1;", "s32 id = 0x1FF;\n    id = e->id;"] {
            assert!(run(&format!("{HEAD}void f(Ent *e) {{\n    {body}\n    g(id);\n}}\n")).is_empty(), "{body}");
        }
    }
}
