//! call_conversion_stage.py: a call's narrowing conversions evaluated before the statement that sets the call's
//! pointer argument. `_split` is the pure-Python loop (the typed kernel gives the same answers).
//! `None` ("keep the Python"): the narrow-type child, where Python's `re.match(r"[(](u16|s16|u8|s8)", arg)` has no
//! match because the conversion has a space after its `(` (Python raises).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close_paren, group, re, re_m, slice, slice_from, span};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "call_conversion_stage";

fn split(text: &[char]) -> Vec<Vec<char>> {
    let (mut parts, mut depth, mut last) = (vec![], 0i64, 0usize);
    for (at, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth == 0 && c == ',' {
            parts.push(text[last..at].to_vec());
            last = at + 1;
        }
    }
    parts.push(text[last..].to_vec());
    parts
}

fn contains_run(t: &[char], needle: &str) -> bool {
    super::pattern_repairs::contains(t, needle)
}

type Staged = Vec<(usize, Vec<char>)>;

/// `variants(source, name)`: `None` is a hand-back (see the module doc).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(span_) = find(source, name) else { return Some(vec![]) };
    if contains_run(source, "staged_arg0") {
        return Some(vec![]);
    }
    let clean = blank(source);
    let Some(opening) = (span_.0..span_.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let conversion = re(r"^\(\s*(u16|s16|u8|s8)\s*\)\s*\(\s*(?:u32|s32|int|unsigned(?:\s+int)?)\s*\)\s*\S");
    let call = re_m(r"^([ \t]*)(?:([A-Za-z_]\w*)\s*=\s*)?([A-Za-z_]\w*)\s*\(");
    let previous = re_m(r"^([ \t]*)([A-Za-z_]\w*)\s*=\s*([^;{}]+);[ \t]*\n\s*$");
    let end_limit = span_.1.min(clean.len());
    let mut found: Option<(usize, usize, usize, usize, Vec<Vec<char>>, Staged, Vec<char>)> = None;
    for hit in super::pattern_repairs::finditer(&call, &clean, opening, end_limit) {
        let word: String = group(&clean, &hit, 3).iter().collect();
        if ["if", "for", "while", "switch", "return", "sizeof"].contains(&word.as_str()) {
            continue;
        }
        let (hs, he) = span(&hit, 0);
        let open_at = he - 1;
        let Some(stop) = close_paren(&clean, open_at) else { continue };
        if stop == 0 || clean.get(stop) != Some(&';') {
            continue;
        }
        let args = split(slice(source, open_at + 1, stop - 1));
        let before = slice(&clean, opening, hs);
        let Some(last) = previous.search(before, 0) else { continue };
        if last[1] != Some(before.len()) {
            continue;
        }
        let (pointer, expr) = (group(before, &last, 2), group(before, &last, 3));
        let names: Vec<Vec<char>> = args.iter().map(|a| strip(a).to_vec()).collect();
        if !names.iter().any(|n| n == pointer) || re(r"\w\s*\(").search(expr, 0).is_some() {
            continue;
        }
        let pointer_word: String = super::escape(pointer).iter().collect();
        let own = re(&format!(r"(?<![\w.]){pointer_word}\b"));
        let staged: Staged = args
            .iter()
            .enumerate()
            .filter(|(_, part)| conversion.match_at(strip(part), 0).is_some() && own.search(part, 0).is_none())
            .map(|(i, part)| (i, strip(part).to_vec()))
            .collect();
        if staged.is_empty() {
            continue;
        }
        found = Some((opening + last[0].unwrap(), hs, open_at, stop, args, staged, group(before, &last, 1).to_vec()));
        break;
    }
    let Some((line_at, _call_at, open_at, stop, args, staged, indent)) = found else { return Some(vec![]) };
    let narrow_rx = re(r"[(](u16|s16|u8|s8)");
    let mut out = vec![];
    for narrow in [false, true] {
        let names: Vec<(usize, String)> = staged.iter().enumerate().map(|(n, (i, _))| (*i, format!("staged_arg{n}"))).collect();
        let lookup = |i: usize| names.iter().find(|(k, _)| *k == i).map(|(_, v)| v.clone());
        let mut new_args: Vec<Vec<char>> = vec![];
        for (i, part) in args.iter().enumerate() {
            new_args.push(match lookup(i) {
                Some(n) if part.first() == Some(&' ') => cs(&format!(" {n}")),
                Some(n) => cs(&n),
                None => part.clone(),
            });
        }
        let mut text = slice(source, 0, open_at + 1).to_vec();
        text.extend(new_args.join(&',')); // ',' joined
        text.extend_from_slice(slice_from(source, stop - 1));
        let mut lines = vec![];
        for (index, arg) in &staged {
            lines.extend(indent.iter().copied());
            lines.extend(cs(&lookup(*index).unwrap()));
            lines.extend(cs(" = "));
            lines.extend(arg.iter().copied());
            lines.extend(cs(";\n"));
        }
        let mut next = slice(&text, 0, line_at).to_vec();
        next.extend(lines);
        next.extend_from_slice(slice_from(&text, line_at));
        let mut text = next;
        let mut decl = vec![];
        for (index, arg) in &staged {
            let kind: Vec<char> = if narrow {
                let m = narrow_rx.match_at(arg, 0)?;
                group(arg, &m, 1).to_vec()
            } else {
                cs("s32")
            };
            decl.extend(cs("    "));
            decl.extend(kind);
            decl.push(' ');
            decl.extend(cs(&lookup(*index).unwrap()));
            decl.extend(cs(";\n"));
        }
        let nl = (opening..text.len()).find(|&i| text[i] == '\n').map_or(0, |i| i + 1);
        let mut done = text[..nl].to_vec();
        done.extend(decl);
        done.extend_from_slice(&text[nl..]);
        text = done;
        out.push((cs(FAMILY), text));
    }
    Some(out)
}

#[allow(dead_code)]
fn _unused() -> bool {
    py_isspace(' ')
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_conversion_stage.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
