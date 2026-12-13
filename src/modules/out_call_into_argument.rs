//! out_call_into_argument.py: calls that fill an outer call's by-value arguments, folded into its argument list as
//! comma expressions. Keep-Python domain: `variants` answers `Err` only if the Python's `text.index` would raise.
use super::call_site_prototype_repairs::split_args;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, re, slice, Edit};
use super::wave3_m_util::{find_sub, grp, lstrip, strip};
use super::{cs, escape};

type Text = Vec<char>;
type Span = (usize, usize);
type R<T> = Result<T, ()>;

const FOLDED: &str = "out_call_into_argument";
const LIMIT: usize = 8;
const KEYWORDS: [&str; 10] = ["sizeof", "if", "for", "while", "switch", "return", "do", "else", "case", "goto"];

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_split(text, opening)`: `(argument spans, index of the closing parenthesis)`; `Ok(None)` is Python's `(None, None)`.
fn split(text: &[char], opening: usize) -> R<Option<(Vec<Span>, usize)>> {
    let Some(past) = close_paren(text, opening) else { return Ok(None) };
    let stop = past - 1;
    let (mut spans, mut at) = (vec![], opening + 1);
    for argument in split_args(slice(text, opening + 1, stop)) {
        let begin = find_sub(text, &argument, at).ok_or(())?;
        spans.push((begin, begin + argument.len()));
        at = begin + argument.len();
    }
    Ok(Some((spans, stop)))
}

/// `_statements(clean, begin, end)`: runs of neighbouring simple statements.
fn statements(clean: &[char], begin: usize, end: usize) -> Vec<Vec<Span>> {
    let (mut out, mut run, mut start, mut depth): (Vec<Vec<Span>>, Vec<Span>, usize, i64) = (vec![], vec![], begin, 0);
    for at in begin..end.min(clean.len()) {
        let c = clean[at];
        if !"{};()[]".contains(c) {
            continue;
        }
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 {
            if c == ';' && !strip(slice(clean, start, at)).is_empty() {
                run.push((start, at));
            } else if !run.is_empty() {
                out.push(std::mem::take(&mut run));
            }
            start = at + 1;
        }
    }
    if !run.is_empty() {
        out.push(run);
    }
    out
}

fn is_keyword(t: &[char]) -> bool {
    KEYWORDS.iter().any(|k| cs(k) == t)
}

/// `_out_call(clean, span)`.
fn out_call(clean: &[char], span: Span) -> R<Option<Text>> {
    let text = slice(clean, span.0, span.1);
    let Some(h) = re(&format!(r"\s*({IDENT})\s*\(")).match_at(text, 0) else { return Ok(None) };
    if is_keyword(grp(text, &h, 1).unwrap()) {
        return Ok(None);
    }
    let Some((arguments, close)) = split(clean, span.0 + h[1].unwrap() - 1)? else { return Ok(None) };
    if arguments.is_empty() || !strip(slice(clean, close + 1, span.1)).is_empty() {
        return Ok(None);
    }
    let a = slice(clean, arguments[0].0, arguments[0].1);
    let first = super::wave3_m_util::fullmatch(&[&cs(&format!(r"\s*(?&)\s*({IDENT})\s*"))], 0, a);
    Ok(first.map(|f| grp(a, &f, 1).unwrap().to_vec()))
}

/// `_outer(clean, span)`.
fn outer(clean: &[char], span: Span) -> R<Option<Vec<Span>>> {
    let text = slice(clean, span.0, span.1);
    let p = re(&format!(r"\s*(?:{IDENT}(?:\s*(?:\.|->)\s*{IDENT}|\s*\[[^\]]*\])*\s*=\s*)?({IDENT})\s*\("));
    let Some(h) = p.match_at(text, 0) else { return Ok(None) };
    if is_keyword(grp(text, &h, 1).unwrap()) {
        return Ok(None);
    }
    let Some((arguments, close)) = split(clean, span.0 + h[1].unwrap() - 1)? else { return Ok(None) };
    if arguments.is_empty() || !strip(slice(clean, close + 1, span.1)).is_empty() {
        return Ok(None);
    }
    Ok(Some(arguments))
}

/// `_site(source, clean, run, at)`.
fn site(source: &[char], clean: &[char], run: &[Span], at: usize) -> R<Option<Vec<Edit>>> {
    let Some(arguments) = outer(clean, run[at])? else { return Ok(None) };
    let bare = cs(&format!(r"\s*({IDENT})\s*"));
    let mut names: Vec<Option<Text>> = vec![];
    for &(start, end) in &arguments {
        let a = slice(clean, start, end);
        names.push(super::wave3_m_util::fullmatch(&[&bare], 0, a).map(|b| grp(a, &b, 1).unwrap().to_vec()));
    }
    let (mut folded, mut back): (Vec<(usize, usize)>, isize) = (vec![], at as isize - 1);
    for index in (0..arguments.len()).rev() {
        if back >= 0 {
            if let Some(n) = &names[index] {
                if names.iter().filter(|x| x.as_ref() == Some(n)).count() == 1 && out_call(clean, run[back as usize])?.as_ref() == Some(n) {
                    folded.push((index, back as usize));
                    back -= 1;
                }
            }
        }
    }
    if folded.is_empty() {
        return Ok(None);
    }
    let mut helpers: Text = vec![];
    for (k, (_, i)) in folded.iter().enumerate() {
        if k > 0 {
            helpers.push(' ');
        }
        helpers.extend_from_slice(slice(clean, run[*i].0, run[*i].1));
    }
    let call_like = re(r"\b\w+\s*\(|\+\+|--|=");
    let word = re(&format!(r"\b{IDENT}\b"));
    for (index, &(start, end)) in arguments.iter().enumerate() {
        if folded.iter().any(|(i, _)| *i == index) {
            continue;
        }
        let a = slice(clean, start, end);
        if call_like.search(a, 0).is_some() {
            return Ok(None);
        }
        for w in word.find_all(a) {
            let w = &a[w[0].unwrap()..w[1].unwrap()];
            if re(&format!(r"\b{}\b", e(w))).search(&helpers, 0).is_some() {
                return Ok(None);
            }
        }
    }
    for (index, i) in &folded {
        for (j, _) in &folded {
            if j == index {
                continue;
            }
            let other = names[*j].as_ref().unwrap();
            if re(&format!(r"\b{}\b", e(other))).search(slice(clean, run[*i].0, run[*i].1), 0).is_some() {
                return Ok(None);
            }
        }
    }
    let mut edits: Vec<Edit> = vec![];
    for (index, i) in &folded {
        let (start, end) = run[*i];
        let call: String = strip(slice(source, start, end)).iter().collect();
        let (a, b) = arguments[*index];
        let seg = slice(source, a, b);
        let lead_len = seg.len() - lstrip(seg).len();
        let lead: String = seg[..lead_len].iter().collect();
        let name: String = names[*index].as_ref().unwrap().iter().collect();
        edits.push((a, b, cs(&format!("{lead}({call}, {name})"))));
        let mut cut = start;
        while cut > 0 && (source[cut - 1] == ' ' || source[cut - 1] == '\t') {
            cut -= 1;
        }
        if cut > 0 && source[cut - 1] == '\n' {
            cut -= 1;
        } else {
            cut = start;
        }
        edits.push((cut, end + 1, vec![]));
    }
    Ok(Some(edits))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let mut sites: Vec<Vec<Edit>> = vec![];
    for run in statements(&part.clean, part.opening + 1, part.end - 1) {
        for at in 1..run.len() {
            if let Some(found) = site(source, &part.clean, &run, at)? {
                sites.push(found);
            }
        }
    }
    sites.truncate(LIMIT);
    let mut results: Vec<(String, Text)> = vec![];
    if sites.len() > 1 {
        let all: Vec<Edit> = sites.iter().flatten().cloned().collect();
        results.push((FOLDED.to_string(), edit(source, &all)));
    }
    for s in &sites {
        results.push((FOLDED.to_string(), edit(source, s)));
    }
    Ok(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "out_call_into_argument.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}
