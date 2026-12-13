//! Rust twin of `flag_web_narrow.py`: a flag local that m2c declared as a word, narrowed to the byte the game declared,
//! with the later reuse of its name split off. Complete for every argument.
use super::case_temporary_repairs::mentions;
use super::csource::{blank, find, strip};
use super::escape;
use super::local_web_split;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "flag_web_narrow";
const LIMIT: usize = 12;
const WORD_TYPES: [&str; 9] = ["s32", "int", "u32", "unsigned int", "signed int", "u16", "s16", "short", "unsigned short"];

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn decl_re() -> crate::pyre::Regex {
    re_m(r"^([ \t]*)((?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)([A-Za-z_]\w*)[ \t]*;[ \t]*\n")
}

fn balanced(clean: &[char], opening: usize, start: usize) -> bool {
    let x = slice(clean, opening + 1, start);
    x.iter().filter(|&&c| c == '{').count() == x.iter().filter(|&&c| c == '}').count()
}

/// `_flag_like(clean, var, opening, end, skip)`.
fn flag_like(clean: &[char], var: &[char], opening: usize, end: usize, skip: Option<(usize, usize)>) -> bool {
    let pattern = mentions(var);
    let mut seen = 0;
    for m in finditer(&pattern, clean, opening + 1, end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        if let Some((a, b)) = skip {
            if a <= ms && ms < b {
                continue;
            }
        }
        let before = &clean[ms.saturating_sub(12).max(opening)..ms];
        let after = &clean[me.min(clean.len())..(me + 24).min(clean.len())];
        if re(r"\s*=(?!=)").match_at(after, 0).is_some() {
            let Some(lit) = re(r"\s*=(?!=)\s*(\d{1,3})[uU]?\s*;").match_at(after, 0) else { return false };
            if s(group(after, &lit, 1)).parse::<u32>().unwrap() > 127 {
                return false;
            }
            seen += 1;
            continue;
        }
        if re(r"\s*(?:\+\+|--|[-+*/|&^%]=|<<=|>>=|\[|\.|->)").match_at(after, 0).is_some() || re(r"(?:\+\+|--|(?&))\s*$").search(before, 0).is_some() {
            return false;
        }
        let ok = re(r"!\s*$").search(before, 0).is_some()
            || (re(r"\bif\s*\(\s*$").search(before, 0).is_some() && re(r"\s*\)").match_at(after, 0).is_some())
            || re(r"(?:&&|\|\|)\s*$").search(before, 0).is_some()
            || re(r"\s*(?:==|!=)\s*[01]\b").match_at(after, 0).is_some()
            || re(r"\s*(?:&&|\|\|)").match_at(after, 0).is_some();
        if !ok {
            return false;
        }
        seen += 1;
    }
    seen >= 2
}

fn declaration(clean: &[char], var: &[char], opening: usize) -> Option<Caps> {
    finditer(&decl_re(), clean, opening + 1, clean.len())
        .into_iter()
        .find(|m| group(clean, m, 3) == var && balanced(clean, opening, m[0].unwrap()))
}

fn region(source: &[char], name: &[char]) -> Option<(Text, usize, usize)> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0)?;
    let end = close(&clean, opening, '{', '}').filter(|&e| e != 0)?;
    Some((clean, opening, end))
}

/// `_narrow(source, name, var)`.
fn narrow(source: &[char], name: &[char], var: &[char]) -> Option<Text> {
    let (clean, opening, end) = region(source, name)?;
    let decl = declaration(&clean, var, opening)?;
    let kind0 = group(&clean, &decl, 2);
    if s(kind0).contains("volatile") || kind0.contains(&'*') {
        return None;
    }
    let stripped = super::csource::sub(&re(r"\b(?:register|signed)\b"), kind0, &[]);
    let mut kind: Text = vec![];
    let mut prev = false;
    for &c in strip(&stripped) {
        if crate::scan::py_isspace(c) {
            if !prev {
                kind.push(' ');
            }
            prev = true;
        } else {
            kind.push(c);
            prev = false;
        }
    }
    let k = s(&kind);
    if !WORD_TYPES.contains(&k.as_str()) && k != "unsigned int" {
        return None;
    }
    let amp = re(&format!(r"(?&)\s*{}\b", s(&escape(var))));
    if amp.search(&clean[opening..end.min(clean.len())], 0).is_some() || !flag_like(&clean, var, opening, end, Some((decl[0].unwrap(), decl[1].unwrap()))) {
        return None;
    }
    let register = if re(r"\bregister\b").search(kind0, 0).is_some() { "register " } else { "" };
    let mut line = group(&clean, &decl, 1).to_vec();
    line.extend(t(register));
    line.extend(t("s8 "));
    line.extend_from_slice(var);
    line.extend(t(";\n"));
    let mut out = source[..decl[0].unwrap()].to_vec();
    out.extend(line);
    out.extend_from_slice(&source[decl[1].unwrap()..]);
    Some(out)
}

/// `_declared(clean, opening, end)`: names of the top-level declarations in order.
fn declared(clean: &[char], opening: usize, end: usize) -> Vec<Text> {
    let mut names: Vec<Text> = vec![];
    for m in finditer(&decl_re(), clean, opening + 1, end) {
        if balanced(clean, opening, m[0].unwrap()) {
            let n = group(clean, &m, 3).to_vec();
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    names
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((clean, opening, end)) = region(source, name) else { return vec![] };
    let mut out: Vec<(String, Text)> = vec![];
    let mut add = |text: Option<Text>, out: &mut Vec<(String, Text)>| {
        if let Some(text) = text {
            if !text.is_empty() && text != source && out.iter().all(|(_, x)| *x != text) && out.len() < LIMIT {
                out.push((FAMILY.to_string(), text));
            }
        }
    };
    for var in declared(&clean, opening, end) {
        add(narrow(source, name, &var), &mut out);
    }
    for (_, text) in local_web_split::variants(source, name) {
        let before = declared(&clean, opening, end);
        let Some((clean_after, open_after, end_after)) = region(&text, name) else { continue };
        for var in declared(&clean_after, open_after, end_after) {
            if before.contains(&var) && narrow(source, name, &var).is_some() {
                continue;
            }
            add(narrow(&text, name, &var), &mut out);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "flag_web_narrow.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[fs(&t(f)), fs(x)]))),
        _ => None,
    }
}
