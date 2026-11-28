//! bank_store_helper.py: a two-table store written once as an inline helper and called where it was.
//! `variants(source, name)` is the only public function.
use super::csource::{find, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, rstrip, Edit};
use super::{cs, rx};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "bank_store_helper";
const HELPER: &str = "store_by_bank";
const MINIMUM: usize = 2;
const LITERAL: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_indexes(text)`: `name[a][b]` as `(name, ["a", "b"])`, or `None`.
fn indexes(text: &[char]) -> Option<(Text, Vec<Text>)> {
    let head = re(&format!(r"\s*({IDENT})\s*(?=\[)")).match_at(text, 0)?;
    let mut found = vec![];
    let mut at = head[1].unwrap();
    while at < text.len() && text[at] == '[' {
        let stop = close(text, at, '[', ']').filter(|&s| s != 0)?;
        found.push(strip(&text[at + 1..stop - 1]).to_vec());
        at = stop;
        while at < text.len() && py_isspace(text[at]) {
            at += 1;
        }
    }
    if at == text.len() && !found.is_empty() {
        Some((group(text, &head, 1).to_vec(), found))
    } else {
        None
    }
}

/// `_assignment(text)`: `(left, right)` of a plain `=`, `None` for `==`, `<=`, `+=`, ...
fn assignment(text: &[char]) -> Option<(Text, Text)> {
    let eq = text.iter().position(|&c| c == '=')?;
    let (left, right) = (&text[..eq], &text[eq + 1..]);
    if right.first() == Some(&'=') {
        return None;
    }
    match rstrip(left).last() {
        None => return None, // `'' in '...'` is true in Python
        Some(c) if "!<>=+-*/&|^%".contains(*c) => return None,
        _ => {}
    }
    Some((strip(left).to_vec(), strip(right).to_vec()))
}

struct Site {
    table: Text,
    fallback: Text,
    key: Text,
    bank: Text,
    rest: Vec<Text>,
    value: Text,
    banked_first: bool,
    span: (usize, usize),
}

fn site(clean: &[char], hit: &[Option<usize>]) -> Option<Site> {
    let arm = |a: usize, b: usize| -> Option<(Text, Text)> {
        let t = if hit[2 * a].is_some() { group(clean, hit, a) } else { group(clean, hit, b) };
        assignment(t)
    };
    let arms = [arm(4, 5)?, arm(6, 7)?];
    if arms[0].1 != arms[1].1 {
        return None;
    }
    let (mut banked, mut plain) = (indexes(&arms[0].0), indexes(&arms[1].0));
    let op = group(clean, hit, 2);
    if op == cs("==").as_slice() {
        std::mem::swap(&mut banked, &mut plain);
    }
    let ((table, with_bank), (fallback, rest)) = (banked?, plain?);
    let bank = group(clean, hit, 1).to_vec();
    if with_bank.is_empty() {
        return None;
    }
    let first_index: Text = with_bank[0].iter().copied().filter(|&c| c != ' ').collect();
    if first_index != bank || with_bank[1..] != rest[..] {
        return None;
    }
    Some(Site {
        table,
        fallback,
        key: group(clean, hit, 3).to_vec(),
        bank,
        rest,
        value: arms[0].1.clone(),
        banked_first: op == cs("!=").as_slice(),
        span: (hit[0].unwrap(), hit[1].unwrap()),
    })
}

/// `_strip(text)`: `text` without one pair of parentheses that spans all of it.
fn strip_group(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && close(&text, 0, '(', ')') == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

fn helper(first: &Site, mask: Option<&[char]>) -> Text {
    let count = first.rest.len();
    let mut names: Vec<String> = if count == 2 { vec!["i".into(), "r".into()] } else { (0..count).map(|n| format!("i{n}")).collect() };
    names.reverse();
    let value = match mask {
        Some(m) if !m.is_empty() => format!("v & {}", st(m)),
        _ => "v".to_string(),
    };
    let rev: String = names.iter().rev().map(|x| format!("[{x}]")).collect();
    let banked = format!("{}[b]{rev}", st(&first.table));
    let plain = format!("{}{rev}", st(&first.fallback));
    let mut arms = vec![format!("{banked} = {value};"), format!("{plain} = {value};")];
    if !first.banked_first {
        arms.reverse();
    }
    let test = format!("b {} {}", if first.banked_first { "!=" } else { "==" }, st(&first.key));
    let mut params: Vec<String> = names.iter().map(|x| format!("u8 {x}")).collect();
    params.push("u8 b".into());
    params.push("u8 v".into());
    cs(&format!(
        "inline static void {HELPER}({})\n{{\n  if ({test})\n  {{\n    {}\n  }}\n  else\n  {{\n    {}\n  }}\n}}\n\n",
        params.join(", "),
        arms[0],
        arms[1]
    ))
}

/// `variants(source, name)`: the helper before the function and a call for each statement, in up to three mask treatments.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(&format!(r"\b{HELPER}\b")).search(source, 0).is_some() {
        return vec![];
    }
    let statement = re(&format!(
        r"\bif\s*\(\s*({IDENT})\s*(!=|==)\s*({LITERAL})\s*\)\s*(?:\{{\s*([^{{}};]+?)\s*;\s*\}}|([^{{}};]+?)\s*;)\s*else\s*(?:\{{\s*([^{{}};]+?)\s*;\s*\}}|([^{{}};]+?)\s*;)"
    ));
    let clean = &part.clean;
    let mut sites: Vec<Site> = finditer(&statement, clean, part.opening, part.end).iter().filter_map(|h| site(clean, h)).collect();
    if !sites.is_empty() {
        let key = |s: &Site| (s.table.clone(), s.fallback.clone(), s.key.clone(), s.banked_first, s.rest.len());
        let k0 = key(&sites[0]);
        sites.retain(|s| key(s) == k0);
    }
    if sites.len() < MINIMUM {
        return vec![];
    }
    let masked = rx(&[&cs(&format!(r"^(.+?)\s*&\s*({LITERAL})$"))], DOTALL);
    // (value, mask) per site, `None` where MASKED does not match
    let masks: Vec<Option<(Text, Text)>> = sites
        .iter()
        .map(|s| masked.match_at(&s.value, 0).map(|m| (group(&s.value, &m, 1).to_vec(), group(&s.value, &m, 2).to_vec())))
        .collect();
    let common = masks.iter().all(|m| m.is_some()) && {
        let mut set: Vec<&Text> = masks.iter().map(|m| &m.as_ref().unwrap().1).collect();
        set.sort();
        set.dedup();
        set.len() == 1
    };
    let Some(span_) = find(source, name) else { return vec![] };
    let modes: &[&str] = if common { &["plain", "masked", "shifted"] } else { &["plain"] };
    let mut results: Vec<(Text, Text)> = vec![];
    for mode in modes {
        let mask0 = if *mode != "plain" { Some(masks[0].as_ref().unwrap().1.as_slice()) } else { None };
        let mut edits: Vec<Edit> = vec![(span_.0, span_.0, helper(&sites[0], mask0))];
        for (s, mask) in sites.iter().zip(&masks) {
            let mut value = s.value.clone();
            if *mode == "masked" || (*mode == "shifted" && mask.as_ref().unwrap().0.windows(2).any(|w| w == ['>', '>'])) {
                value = strip_group(&mask.as_ref().unwrap().0);
            }
            let mut args: Vec<String> = s.rest.iter().rev().map(|r| st(r)).collect();
            args.push(st(&s.bank));
            args.push(st(&value));
            edits.push((s.span.0, s.span.1, cs(&format!("{HELPER}({});", args.join(", ")))));
        }
        let text = edit(source, &edits);
        if results.iter().all(|(_, o)| *o != text) {
            results.push((cs(FAMILY), text));
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "bank_store_helper.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
