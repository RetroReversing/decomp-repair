//! callee_contracts.py: bounded simple C prototype discrepancies, advisory rather than inferred original signatures.
use super::{cs, escape, rx};
use crate::modules::csource;
use crate::pyre::MULTILINE;
use crate::scan::py_isspace;

type Text = Vec<char>;

const IDENT: &str = r"[A-Za-z_]\w*";
const TYPE: &str = r"(?:[A-Za-z_]\w*\s+)*[A-Za-z_]\w*(?:\s*\*)*";

const ALIASES: [(&str, &str); 22] = [
    ("void", "void"), ("int", "s32"), ("signed int", "s32"), ("signed", "s32"), ("s32", "s32"),
    ("unsigned", "u32"), ("unsigned int", "u32"), ("u32", "u32"),
    ("signed char", "s8"), ("s8", "s8"), ("unsigned char", "u8"), ("u8", "u8"),
    ("short", "s16"), ("short int", "s16"), ("signed short", "s16"), ("s16", "s16"),
    ("unsigned short", "u16"), ("unsigned short int", "u16"), ("u16", "u16"),
    ("float", "f32"), ("f32", "f32"), ("double", "f64"),
];

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

fn squeeze(t: &[char]) -> Text {
    let mut out = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn full(pattern: &str, t: &[char], flags: u32) -> Option<Vec<Option<usize>>> {
    rx(&[&cs(&format!(r"(?:{pattern})\Z"))], flags).match_at(t, 0)
}

fn alias(base: &str) -> Option<&'static str> {
    ALIASES.iter().find(|(k, _)| *k == base).map(|(_, v)| *v)
        .or(if base == "f64" { Some("f64") } else { None })
}

/// `type_name(text)`.
pub fn type_name(text: &[char]) -> Option<String> {
    let text = squeeze(strip(text));
    full(r"[\w\s]+(?:\s*\*)*", &text, 0)?;
    let end = text.iter().rposition(|&c| c != '*').map_or(0, |p| p + 1);
    let base: String = strip(&text[..end]).iter().collect();
    let a = alias(&base)?;
    Some(format!("{a}{}", "*".repeat(text.iter().filter(|&&c| c == '*').count())))
}

/// `partial_type_name(text)`.
pub fn partial_type_name(text: &[char]) -> Option<String> {
    if let Some(n) = type_name(text) {
        return Some(n);
    }
    let t = strip(text);
    if full(&format!(r"{IDENT}(?:\s*\*)*"), t, 0).is_some() {
        let end = t.iter().rposition(|&c| c != '*').map_or(0, |p| p + 1);
        let base: String = strip(&t[..end]).iter().collect();
        if !["const", "volatile", "restrict", "struct", "union", "enum"].contains(&base.as_str()) {
            return Some("?".into());
        }
    }
    None
}

pub type Signature = (String, Vec<String>);

/// `signature(result, parameters, *, named)`.
pub fn signature(result: &[char], parameters: &[char], named: bool) -> Option<Signature> {
    let result = partial_type_name(result)?;
    if strip(parameters).is_empty() {
        return None;
    }
    if strip(parameters) == cs("void").as_slice() {
        return Some((result, vec![]));
    }
    let parts: Vec<&[char]> = parameters.split(|&c| c == ',').collect();
    if parts.len() > 8 {
        return None;
    }
    let mut types = vec![];
    for part in parts {
        let mut normalized = partial_type_name(part);
        if normalized.is_none() || named {
            let st = strip(part);
            normalized = full(&format!(r"(.+?[\s*])({IDENT})\s*"), st, 0).and_then(|m| partial_type_name(grp(st, &m, 1)));
        }
        match normalized {
            None => return None,
            Some(n) if n == "void" => return None,
            Some(n) => types.push(n),
        }
    }
    Some((result, types))
}

/// `mismatch(caller, selected, name)`.
pub fn mismatch(caller: &[char], selected: &[char], name: &[char]) -> Text {
    if full(IDENT, name, 0).is_none() || caller.len().max(selected.len()) > 64000 {
        return vec![];
    }
    let (caller, selected) = (csource::blank(caller), csource::blank(selected));
    let macro_re = rx(&[&cs(r"^\s*#\s*define\s+"), &escape(name), &cs(r"\b")], MULTILINE);
    if macro_re.search(&caller, 0).is_some() || macro_re.search(&selected, 0).is_some() {
        return vec![];
    }
    let Some(span) = csource::find(&selected, name) else { return vec![] };
    let pattern = format!(
        r"\b(?!return\b)(?:(?:extern|static|inline)\s+)*({TYPE})\s*\b{}\s*\(([^()]*)\)\s*",
        escape(name).iter().collect::<String>()
    );
    let body = strip(&selected[span.0..span.1]);
    let Some(definition) = full(&format!(r"{pattern}\{{[\s\S]*\}}\s*"), body, 0) else { return vec![] };
    let decl_re = rx(&[&cs(&format!("{pattern};"))], 0);
    let declarations = decl_re.find_all(&caller);
    if declarations.len() != 1 {
        return vec![];
    }
    let d = &declarations[0];
    let Some(actual) = signature(grp(body, &definition, 1), grp(body, &definition, 2), true) else { return vec![] };
    let Some(declared) = signature(grp(&caller, d, 1), grp(&caller, d, 2), false) else { return vec![] };
    let mut known = actual.0 != "?" && declared.0 != "?" && actual.0 != declared.0;
    if actual.1.len() == declared.1.len() {
        known |= actual.1.iter().zip(&declared.1).any(|(a, b)| a != "?" && b != "?" && a != b);
    } else if !actual.1.iter().chain(&declared.1).any(|t| t == "?") {
        known = true;
    }
    if !known {
        return vec![];
    }
    let render = |s: &Signature| -> String {
        let p = s.1.join(",");
        format!("{}({})", s.0, if p.is_empty() { "void" } else { &p })
    };
    let n: String = name.iter().collect();
    let mut hint = format!("{n}: caller {}, selected definition {}", render(&declared), render(&actual));
    if actual.1.iter().chain(&declared.1).chain([&actual.0, &declared.0]).any(|t| t == "?") {
        hint.push_str(" (? = unresolved typedef, not compared)");
    }
    cs(&hint)
}

/// `message(leads)`.
pub fn message(leads: &[Text]) -> Text {
    if leads.is_empty() {
        return vec![];
    }
    let joined: String = leads.iter().map(|l| l.iter().collect::<String>()).collect::<Vec<_>>().join("; ");
    cs(&format!(
        "Prototype review (advisory): {joined}. Explicit caller declarations disagree with selected matched definitions. Neither source alone proves the original interface. Inspect actual arguments, return uses and all callers; validate compatible corrections jointly before allocation searches. No type or signature was changed."
    ))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt_s = |o: Option<String>| opt(o, |x| s(&cs(&x)));
    match name {
        "callee_contracts.type_name" => Some(opt_s(type_name(&text(a[0])))),
        "callee_contracts.partial_type_name" => Some(opt_s(partial_type_name(&text(a[0])))),
        "callee_contracts.signature" => Some(opt(signature(&text(a[0]), &text(a[1]), boolean(a[2])), |(r, p)| {
            tuple(&[s(&cs(&r)), tuple(&p.iter().map(|x| s(&cs(x))).collect::<Vec<_>>())])
        })),
        "callee_contracts.mismatch" => Some(s(&mismatch(&text(a[0]), &text(a[1]), &text(a[2])))),
        "callee_contracts.message" => Some(s(&message(&items(a[0]).iter().map(|x| text(x)).collect::<Vec<_>>()))),
        _ => None,
    }
}
