//! selected_argument_call_split.py: a call argument picked by an `if` into a local, the call written once in each arm.
use super::csource::strip;
use super::guard_return_copy_hoist;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::escape;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "selected_argument_call_split";
const LIMIT: usize = 4;

fn pick() -> crate::pyre::Regex {
    re(&format!(
        r"(?P<v>{IDENT})\s*=\s*(?P<a>[^;{{}}=]+?)\s*;\s*if\s*\((?P<c>[^{{}};]+?)\)\s*\{{\s*(?P=v)\s*=\s*(?P<b>[^;{{}}=]+?)\s*;\s*\}}\s*(?P<mid>(?:{IDENT}\s*=(?!=)[^;{{}}()=]*;\s*)*)(?P<wrap>do\s*\{{\s*)?(?P<call>(?:{IDENT}\s*=\s*)?{IDENT}\s*\([^;{{}}]*\)\s*;)(?(wrap)\s*\}}\s*while\s*\(\s*0\s*\)\s*;)"
    ))
}

fn search_to(r: &crate::pyre::Regex, t: &[char], pos: usize, end: usize) -> Option<Vec<Option<usize>>> {
    r.search(&t[..end.min(t.len())], pos)
}

/// `_new_web`: whether V's next mention after the call is a plain assignment that every later read follows.
fn new_web(clean: &[char], after: usize, later: &[Option<usize>], name_re: &crate::pyre::Regex) -> bool {
    let rest = &clean[later[1].unwrap()..];
    let Some(st) = re(r"\s*=(?!=)([^;]*);").match_at(rest, 0) else { return false };
    if name_re.search(group(rest, &st, 1), 0).is_some() {
        return false;
    }
    let mut depth: i64 = 0;
    for &c in &clean[after..later[0].unwrap().max(after)] {
        depth += (c == '{') as i64 - (c == '}') as i64;
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

fn words(re_: &crate::pyre::Regex, t: &[char], k: usize) -> BTreeSet<Text> {
    re_.find_all(t).iter().map(|m| group(t, m, k).to_vec()).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut result: Vec<(String, Text)> = vec![];
    let ident = re(IDENT);
    let assign = re(&format!(r"({IDENT})\s*=(?!=)"));
    for hit in finditer(&pick(), clean, part.opening, part.end) {
        let local = group(clean, &hit, 1).to_vec();
        let esc: String = escape(&local).iter().collect();
        let name_pat = format!(r"(?<![\w.>]){esc}\b");
        let name_re = re(&name_pat);
        let call = group(clean, &hit, 7);
        let inside = name_re.find_all(call);
        let declared = re_m(&format!(r"(?m)^[ \t]*(?:{IDENT}[\s*]+)+{esc}\s*;")).find_all(&clean[part.opening..part.end.min(clean.len())]).len();
        let before = name_re.find_all(&clean[part.opening..hit[0].unwrap()]).len();
        let later = search_to(&name_re, clean, hit[1].unwrap(), part.end);
        if inside.len() != 1 || before != declared {
            continue;
        }
        if let Some(l) = &later {
            if !new_web(clean, hit[1].unwrap(), l, &name_re) {
                continue;
            }
        }
        let mid = group(clean, &hit, 5);
        if !mid.is_empty() {
            let reads = name_re.search(mid, 0).is_some();
            let changed = words(&assign, mid, 1);
            let mut joined = group(clean, &hit, 2).to_vec();
            joined.push(' ');
            joined.extend_from_slice(group(clean, &hit, 4));
            joined.push(' ');
            joined.extend_from_slice(group(clean, &hit, 3));
            let read = words(&ident, &joined, 0);
            if reads || changed.intersection(&read).next().is_some() {
                continue;
            }
        }
        let callsrc = &source[span(&hit, 7).0..span(&hit, 7).1];
        let line_start = source[..hit[0].unwrap()].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let last_line = &source[line_start..hit[0].unwrap()];
        let trail = last_line.iter().rev().take_while(|&&c| c == ' ' || c == '\t').count();
        let indent: Text = last_line[last_line.len() - trail..].to_vec();
        let cb = hit[1].unwrap();
        let offset = inside[0][0].unwrap();
        let sub = |k: usize| -> Text {
            let mut t = callsrc[..offset].to_vec();
            t.extend_from_slice(strip(&source[span(&hit, k).0..span(&hit, k).1]));
            t.extend_from_slice(&callsrc[offset + local.len()..]);
            t
        };
        let (text_then, text_else) = (sub(4), sub(2));
        let moved = strip(&source[span(&hit, 5).0..span(&hit, 5).1]).to_vec();
        let ind: String = indent.iter().collect();
        let mut rewrite: Text = vec![];
        if !moved.is_empty() {
            rewrite.extend_from_slice(&moved);
            rewrite.extend(format!("\n{ind}").chars());
        }
        rewrite.extend(format!("if (").chars());
        rewrite.extend_from_slice(strip(&source[span(&hit, 3).0..span(&hit, 3).1]));
        rewrite.extend(format!(")\n{ind}{{\n{ind}  ").chars());
        rewrite.extend_from_slice(&text_then);
        rewrite.extend(format!("\n{ind}}}\n{ind}else\n{ind}{{\n{ind}  ").chars());
        rewrite.extend_from_slice(&text_else);
        rewrite.extend(format!("\n{ind}}}").chars());
        let text = edit(source, &[(hit[0].unwrap(), cb, rewrite)]);
        result.push((FAMILY.to_string(), text.clone()));
        if later.is_some() {
            for hoisted in guard_return_copy_hoist::copies(&text, name, Some(&local)) {
                result.push((FAMILY.to_string(), hoisted));
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "selected_argument_call_split.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
