//! phantom_param_read.py: a parameter's spill slot read as an uninitialised local, written as the parameter, with its
//! rival's weight raised.
use super::csource::sub;
use super::identical_arm_collapse_repairs::variants as collapse;
use super::integer_repair_support::{edit, view, View, IDENT, INTEGER};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "phantom_param_read";
const LIMIT: usize = 40;
const CHOICES: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `re.sub(r'\s+', ' ', text).strip()`.
fn squeeze(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `_parameters(part)`: `(type, name)` of each parameter of the function's signature.
fn parameters(part: &View) -> Vec<(Text, Text)> {
    let head = &part.clean[..part.opening];
    let (open, close) = (head.iter().rposition(|&c| c == '('), head.iter().rposition(|&c| c == ')'));
    let signature: &[char] = match (open, close) {
        (Some(o), Some(c)) => slice(head, o + 1, c),
        _ => &[],
    };
    let piece_re = re(&format!(r"\s*(.+?[\s*])({IDENT})\s*\Z"));
    let mut found = vec![];
    for piece in signature.split(|&c| c == ',') {
        if let Some(m) = piece_re.match_at(piece, 0) {
            found.push((squeeze(group(piece, &m, 1)), group(piece, &m, 2).to_vec()));
        }
    }
    found
}

/// `_phantoms(part)`: `(type, name, declaration span)` of the integer locals nothing assigns that the body reads.
fn phantoms(part: &View) -> Vec<(Text, Text, (usize, usize))> {
    let mut out = vec![];
    let region = slice(&part.clean, part.opening, part.end);
    for m in re_m(&format!(r"^[ \t]*({INTEGER})[ \t]+({IDENT})[ \t]*;[ \t]*\n")).find_all(region) {
        let name = group(region, &m, 2);
        let n = st(name);
        let rest = slice(&part.clean, part.opening + m[1].unwrap(), part.end);
        let reads = re(&format!(r"(?<![\w.>]){n}\b")).search(rest, 0).is_some();
        let writes = re(&format!(
            r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?&)\s*{n}\b|(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)|\b{n}\s*\["
        ))
        .search(rest, 0)
        .is_some();
        if reads && !writes {
            out.push((group(region, &m, 1).to_vec(), name.to_vec(), (part.opening + m[0].unwrap(), part.opening + m[1].unwrap())));
        }
    }
    out
}

/// `_order(parameters, same, part)`.
fn order(parameters: &[(Text, Text)], same: &[Text], part: &View) -> Vec<Text> {
    let index_of = |n: &Text| parameters.iter().rposition(|(_, p)| p == n);
    let mut copied: Vec<usize> = re_m(&format!(r"^[ \t]*sp\w+\s*=\s*({IDENT})\s*;"))
        .find_all(&part.clean)
        .iter()
        .filter_map(|m| index_of(&group(&part.clean, m, 1).to_vec()))
        .collect();
    copied.sort();
    let mut same = same.to_vec();
    if copied.len() >= 2 {
        let (low, high) = (copied[0], copied[copied.len() - 1]);
        same.sort_by_key(|n| {
            let i = index_of(n).unwrap();
            (!(low < i && i < high), i)
        });
    }
    same
}

fn guards(text: &[char], parameter: &[char]) -> usize {
    re(&format!(r"\bif\s*\(\s*{}\s*\)", st(parameter))).find_all(text).len()
}

/// `_collapse(text, name, parameter)`.
fn collapse_guards(mut text: Text, name: &[char], parameter: &[char]) -> Text {
    for _ in 0..4 {
        let guard = guards(&text, parameter);
        match collapse(&text, name, true).into_iter().find(|(_, child)| guards(child, parameter) < guard) {
            Some((_, child)) => text = child,
            None => break,
        }
    }
    text
}

/// `_rivals(text, name, parameters, chosen)`: `None` when the Python raises (the function no longer has a plain view).
fn rivals(text: &[char], name: &[char], parameters: &[(Text, Text)], chosen: &[char]) -> Option<Vec<(Text, (usize, usize))>> {
    let part = view(text, name)?;
    let narrow = re(r"\b(?:u8|s8|u16|s16|unsigned\s+(?:char|short)|signed\s+(?:char|short)|char|short)\b");
    let statement = re(r"(?<=[;{}])([ \t\r\n]*)([^;{}]*;)");
    let reject = re(r"\s*(?:if|while|for|switch|return|do|else|case)\b");
    let mut out = vec![];
    for (kind, other) in parameters {
        if other == chosen || narrow.search(kind, 0).is_none() || kind.contains(&'*') {
            continue;
        }
        let word = re(&format!(r"(?<![\w.>]){}\b", st(other)));
        let reading: Vec<_> = finditer(&statement, &part.clean, part.opening + 1, part.end)
            .into_iter()
            .filter(|m| word.search(group(&part.clean, m, 2), 0).is_some())
            .collect();
        if reading.len() != 1 {
            continue;
        }
        let s = group(&part.clean, &reading[0], 2);
        if reject.match_at(s, 0).is_some() || !s.contains(&'=') {
            continue;
        }
        out.push((other.clone(), span(&reading[0], 2)));
    }
    Some(out)
}

/// `variants(source, name)`. `None`: the Python raises (a rival search on a function that lost its plain view).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re_m(r"\b(?:asm|__asm__)\b|^\s*#").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let params = parameters(&part);
    let mut found: Vec<Text> = vec![];
    for (kind, phantom, (lo, hi)) in phantoms(&part) {
        let same: Vec<Text> = params.iter().filter(|(t, _)| *t == kind).map(|(_, n)| n.clone()).collect();
        for chosen in order(&params, &same, &part).into_iter().take(CHOICES) {
            let mut text = edit(source, &[(lo, hi, vec![])]);
            text = sub(&re(&format!(r"(?<![\w.>]){}\b", st(&phantom))), &text, &chosen);
            text = collapse_guards(text, name, &chosen);
            found.push(text.clone());
            for (_other, (a, b)) in rivals(&text, name, &params, &chosen)? {
                let mut wrapped = cs("do { ");
                wrapped.extend_from_slice(slice(&text, a, b));
                wrapped.extend(cs(" } while (0);"));
                found.push(edit(&text, &[(a, b, wrapped)]));
            }
        }
    }
    let mut result: Vec<Text> = vec![];
    for text in found {
        if text != source && !result.contains(&text) {
            result.push(text);
        }
    }
    result.truncate(LIMIT);
    Some(result.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "phantom_param_read.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}
