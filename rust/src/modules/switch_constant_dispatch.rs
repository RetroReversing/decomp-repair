//! switch_constant_dispatch.py: one bounded switch graph with real constant operands staged at loop entry.
//!
//! Only the guards that make the Python answer `[]` are ported (language, int width, size, the `view` of the function, the
//! reserved prefix, directives other than `#define`, unsupported keywords, macros that shadow a name). Everything that gets
//! past them is parsed by pycparser (a full C parser, an optional Python dependency): the Rust answers `None` ("keep the
//! Python") there. Without pycparser installed the Python answers `[]` for those too, which the caller keeps as well.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;
use std::collections::BTreeSet;

const PREFIX: &str = "__repair_switch_";

fn has(t: &[char], pat: &str, flags: u32) -> bool { rx(&[&cs(pat)], flags).search(t, 0).is_some() }

/// `integer_repair_support._view`: (clean, opening, end) of the function, or None.
fn view(source: &[char], name: &[char]) -> Option<(Vec<char>, usize, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let def = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\([^{};]*\)\s*\{")], 0).search(&clean[span.0..span.1], 0);
    let opening = def.map(|d| span.0 + d[1].unwrap() - 1)?;
    if clean[opening..span.1.max(opening)].contains(&'#') || has(&clean, r"::|\b(?:class|template|namespace)\b", 0) { return None; }
    Some((clean, opening, span.1))
}

/// `variants(source, name, header='', *, language=None, int_bits=None)`. `None`: past the guards, pycparser decides.
pub fn variants(source: &[char], name: &[char], header: &[char], language: Option<&[char]>, int_bits: Option<i128>) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    if language != Some(&cs("c")[..]) || int_bits != Some(32) || source.len() + header.len() > 256000 { return Some(vec![]); }
    let Some((clean, opening, end)) = view(source, name) else { return Some(vec![]) };
    let both = join(&[source, &cs("\n"), header]);
    let body = &clean[opening + 1..end.saturating_sub(1).max(opening + 1)];
    // `part.body` is clean[opening+1:end-1]; Python slicing yields '' when end-1 < opening+1
    if find_sub(&both, &cs(PREFIX), 0).is_some() || has(body, r"\(\s*\{", 0) { return Some(vec![]); }
    let context = blank(&join(&[header, &cs("\n"), source]));
    let kw = r"\b(?:asm|__asm|__asm__|setjmp|longjmp|__builtin_\w+|__attribute__|__declspec|typeof|__typeof__|__auto_type|_Generic|_Pragma|__LINE__|__COUNTER__|__FILE__)\b";
    let directives = rx(&[&cs(r"^\s*#\s*(\w+)")], MULTILINE);
    if has(&both, r"\\(?:\r\n?|\n)|\?\?|%:", 0) || has(&context, kw, 0)
        || directives.find_all(&context).iter().any(|m| grp(&context, m, 1).unwrap() != &cs("define")[..]) {
        return Some(vec![]);
    }
    let defines = rx(&[&cs(r"^\s*#\s*define\s+([A-Za-z_]\w*)")], MULTILINE);
    let macros: BTreeSet<Vec<char>> = defines.find_all(&context).iter().map(|m| grp(&context, m, 1).unwrap().to_vec()).collect();
    let idents = rx(&[&cs(r"[A-Za-z_]\w*")], 0);
    let mut names: BTreeSet<Vec<char>> = idents.find_all(&clean).iter().map(|m| clean[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    for w in ["unsigned", "int", "if", "goto"] { names.insert(cs(w)); }
    if macros.intersection(&names).next().is_some() { return Some(vec![]); }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_constant_dispatch.variants" => {
            let language = if a[3] == "none" { None } else { Some(text(a[3])) };
            let bits = if a[4] == "none" { None } else { Some(a[4].parse::<i128>().unwrap()) };
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), language.as_deref(), bits).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
