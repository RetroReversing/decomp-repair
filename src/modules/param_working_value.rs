//! param_working_value.py: the narrow parameter as the working value, and a constant minus a value staged in two statements.
//! Complete for every argument (the Python never raises).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::wave3_m_util::{fullmatch, sub};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY_PARAM: &str = "param_works";
const FAMILY_SPLIT: &str = "constant_minus_split";
const FAMILY_BOTH: &str = "param_works_split";
const NARROW: &str = r"(?:s16|u16|s8|u8|short|char|(?:un)?signed\s+(?:short|char))";
const CAST: &str = r"(?:\(\s*s(?:16|8)\s*\)\s*)?";

fn g(t: &[char]) -> String { t.iter().collect() }

/// `_narrow_parameters`.
fn narrow_parameters(clean: &[char], opening: usize, name: &[char]) -> Vec<Text> {
    let head = slice(clean, 0, opening);
    let found = finditer(&re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*$", g(&escape(name)))), head, 0, head.len());
    let Some(last) = found.last() else { return vec![] };
    let list = &head[last[2].unwrap()..last[3].unwrap()];
    let pat = cs(&format!(r"\s*(?:const\s+)?{NARROW}\s+(\w+)\s*"));
    list.split(|&c| c == ',').filter_map(|piece| fullmatch(&[&pat], 0, piece).map(|m| piece[m[2].unwrap()..m[3].unwrap()].to_vec())).collect()
}

/// `_renamed`.
fn renamed(text: &[char], old: &str, new: &[char]) -> Text {
    sub(&re(&format!(r"(?<![\w.>])\b{}\b", old)), new, text, 0)
}

/// `_drop_declaration`.
fn drop_declaration(head: &[char], local: &str) -> Text {
    sub(&re_m(&format!(r"^[ \t]*(?:s32|u32|int|s16|u16)\s+{local}\s*;[ \t]*\n")), &[], head, 0)
}

fn word(p: &str) -> crate::pyre::Regex { re(&format!(r"\b{p}\b")) }

/// `_copy_form`.
fn copy_form(body: &[char], param: &[char]) -> Option<Text> {
    let p = g(&escape(param));
    let pat = re(&format!(r"\b(\w+)\s*=\s*{p}\s*;(\s*if\s*\(\s*{CAST}{p}\s*<\s*0\s*\)\s*\{{\s*)\1\s*=\s*-\s*{CAST}{p}\s*;"));
    let m = pat.search(body, 0)?;
    let work = &body[m[2].unwrap()..m[3].unwrap()];
    if work == param { return None; }
    let rest = &body[m[1].unwrap()..];
    let outside: Text = [&body[..m[0].unwrap()], rest].concat();
    if word(&p).search(&outside, 0).is_some() || word(&g(&escape(work))).search(rest, 0).is_none() { return None; }
    let head = format!("{} = {};{}{} = -{};", g(work), g(param), g(&body[m[4].unwrap()..m[5].unwrap()]), g(param), g(work));
    Some([&body[..m[0].unwrap()], &cs(&head)[..], &renamed(rest, &g(work), param)[..]].concat())
}

/// `_read_form`.
fn read_form(body: &[char], param: &[char]) -> Option<Text> {
    let p = g(&escape(param));
    let pat = re(&format!(
        r"\b(\w+)\s*=\s*{CAST}{p}\s*;(\s*if\s*\(\s*\1\s*<\s*0\s*\)\s*\{{[^{{}}]*?)\b(\w+)\s*=\s*-\s*\1\s*;([^{{}}]*\}}\s*else\s*\{{[^{{}}]*?)\b\3\s*=\s*\1\s*;[ \t]*\n?"));
    let m = pat.search(body, 0)?;
    let t = |k: usize| &body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()];
    let (value, work) = (t(1), t(3));
    if param == value || param == work { return None; }
    let (before, rest) = (&body[..m[0].unwrap()], &body[m[1].unwrap()..]);
    let outside: Text = [before, rest].concat();
    if word(&p).search(&outside, 0).is_some() || word(&g(&escape(work))).search(rest, 0).is_none() { return None; }
    let v = g(value);
    let second = g(t(2)).replace(&format!("{v} < 0"), &format!("(s16) {} < 0", g(param)));
    let head = format!("{v} = {};{second}{} = -{v};{}", g(param), g(param), g(t(4)));
    Some([&drop_declaration(before, &g(work))[..], &cs(&head)[..], &renamed(rest, &g(work), param)[..]].concat())
}

/// `param_variants`.
fn param_variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let base = part.opening + 1;
    let body = slice(&part.clean, base, part.end - 1).to_vec();
    let mut result = vec![];
    for param in narrow_parameters(&part.clean, part.opening, name) {
        for form in [copy_form, read_form] {
            if let Some(new) = form(&body, &param) {
                result.push((cs(FAMILY_PARAM), edit(source, &[(base, part.end - 1, new)])));
            }
        }
    }
    result
}

/// `split_variants`.
fn split_variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let base = part.opening + 1;
    let region = slice(&part.clean, base, part.end - 1);
    let pat = re_m(r"^([ \t]*)(\w+)\s*=\s*(0x[0-9A-Fa-f]+|\d+)\s*-\s*(\w+)\s*;");
    let mut result = vec![];
    for m in finditer(&pat, region, 0, region.len()) {
        let t = |k: usize| g(&region[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]);
        let (indent, target, constant, value) = (t(1), t(2), t(3), t(4));
        if target == value { continue; }
        let text = format!("{indent}{target} = {constant};\n{indent}{target} -= {value};");
        result.push((cs(FAMILY_SPLIT), edit(source, &[(base + m[0].unwrap(), base + m[1].unwrap(), cs(&text))])));
    }
    result
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let swapped = param_variants(source, name);
    let split = split_variants(source, name);
    let mut out: Vec<(Text, Text)> = vec![];
    for (_, once) in &swapped {
        for (_, child) in split_variants(once, name) { out.push((cs(FAMILY_BOTH), child)); }
    }
    out.extend(swapped);
    out.extend(split);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_working_value.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
