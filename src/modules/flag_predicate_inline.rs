//! flag_predicate_inline.py: a 0/1 flag that a block of tests computes, written as an inline predicate that returns early.
//! `variants` answers `None` (`"ni"`) where Python raises (`TypeError` passing the `None` of an unclosed `if (` to
//! `re.match`).
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, re, re_m, slice, slice_from};
use super::wave3_m_util::{lstrip, rstrip, strip};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
const FAMILY: &str = "flag_predicate_inline";
const KEYWORDS: &[&str] = &[
    "if", "else", "while", "do", "for", "switch", "return", "sizeof", "struct", "union", "const", "volatile", "register", "static", "unsigned",
    "signed", "char", "short", "int", "long", "float", "double", "void", "u8", "s8", "u16", "s16", "u32", "s32", "u64", "s64", "f32", "f64", "NULL",
    "goto", "break", "continue",
];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
/// A pattern with `$ID` and `$F` (an escaped name) filled.
fn pf(p: &str, f: &[char]) -> Regex {
    re(&p.replace("$ID", IDENT).replace("$F", &esc(f)))
}
fn pf_m(p: &str, f: &[char]) -> Regex {
    re_m(&p.replace("$ID", IDENT).replace("$F", &esc(f)))
}
/// `pattern.match(text, pos)`'s end (pos clipped as Python clips it).
fn match_end(r: &Regex, clean: &[char], at: usize) -> Option<usize> {
    r.match_at(clean, at.min(clean.len())).map(|m| m[1].unwrap())
}
fn fullmatch(p: &str, flag: &[char], text: &[char]) -> bool {
    re(&format!("(?:{})\\Z", p.replace("$F", &esc(flag)))).match_at(text, 0).is_some()
}

/// `_statement_end(clean, at, limit)`: end of the statement starting at `at`.
fn statement_end(clean: &[char], at: usize, limit: usize) -> Option<usize> {
    let if_re = re(r"\s*if\s*\(");
    if let Some(e) = match_end(&if_re, clean, at) {
        let after = close(clean, e - 1, '(', ')')?;
        let end = statement_end(clean, after, limit)?;
        return match match_end(&re(r"\s*else\b"), clean, end) {
            Some(o) => statement_end(clean, o, limit),
            None => Some(end),
        };
    }
    if let Some(e) = match_end(&re(r"\s*\{"), clean, at) {
        return close(clean, e - 1, '{', '}');
    }
    let from = at.min(clean.len());
    let to = limit.min(clean.len());
    if from >= to {
        return None;
    }
    clean[from..to].iter().position(|&c| c == ';').map(|p| from + p + 1)
}

/// `_statements(clean, start, stop)`.
fn statements(clean: &[char], start: usize, stop: usize) -> Option<Vec<(usize, usize)>> {
    let ws = re(r"\s*");
    let mut found = vec![];
    let mut at = start;
    loop {
        let skip = match_end(&ws, clean, at)?;
        if skip >= stop {
            return Some(found);
        }
        let end = statement_end(clean, skip, stop)?;
        if end > stop {
            return None;
        }
        found.push((skip, end));
        at = end;
    }
}

const ZERO: &str = r"\s*$F\s*=\s*0\s*;\s*";

fn zero_guaranteed(clean: &[char], start: usize, stop: usize, flag: &[char]) -> Result<bool, ()> {
    let Some(list) = statements(clean, start, stop) else { return Ok(false) };
    for &(s, e) in &list {
        if fullmatch(ZERO, flag, slice(clean, s, e)) {
            return Ok(true);
        }
    }
    let Some(&(ls, le)) = list.last() else { return Ok(false) };
    if_both_zero(clean, ls, le, flag)
}

fn if_both_zero(clean: &[char], start: usize, end: usize, flag: &[char]) -> Result<bool, ()> {
    let Some(h) = match_end(&re(r"\s*if\s*\("), clean, start) else { return Ok(false) };
    let after = close(clean, h - 1, '(', ')').ok_or(())?;
    let Some(then_end) = statement_end(clean, after, end) else { return Ok(false) };
    let Some(other) = match_end(&re(r"\s*else\b"), clean, then_end) else { return Ok(false) };
    Ok(arm_zero(clean, after, then_end, flag)? && arm_zero(clean, other, end, flag)?)
}

fn arm_zero(clean: &[char], start: usize, end: usize, flag: &[char]) -> Result<bool, ()> {
    if let Some(b) = match_end(&re(r"\s*\{"), clean, start) {
        return zero_guaranteed(clean, b, end.saturating_sub(1), flag);
    }
    if match_end(&re(r"\s*if\b"), clean, start).is_some() {
        return if_both_zero(clean, start, end, flag);
    }
    Ok(fullmatch(ZERO, flag, slice(clean, start, end)))
}

/// `_terminal(clean, at, s_start, s_end)`.
fn terminal(clean: &[char], mut at: usize, s_end: usize) -> bool {
    let ws = re(r"\s*");
    let else_re = re(r"else\b");
    while at < s_end {
        let rest = match_end(&ws, clean, at).unwrap();
        if rest >= s_end {
            return true;
        }
        if clean[rest] == '}' {
            at = rest + 1;
            continue;
        }
        if let Some(o) = match_end(&else_re, clean, rest) {
            match statement_end(clean, o, s_end) {
                Some(end) => {
                    at = end;
                    continue;
                }
                None => return false,
            }
        }
        return false;
    }
    true
}

fn count(p: &str, t: &[char]) -> usize {
    re(p).find_all(t).len()
}

fn run(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let part = view(source, name);
    let span = find(source, name);
    let (Some(part), Some(span)) = (part, span) else { return Ok(vec![]) };
    let clean = &part.clean;
    let body: &[char] = slice(clean, part.opening + 1, part.end.saturating_sub(1));
    let decl_re = re_m(&format!(
        r"^\s*((?:register\s+)?(?:(?:unsigned|signed)\s+)?{IDENT}(?:\s+{IDENT})??[\s*]+)({IDENT})\s*;"
    ));
    let mut declared: Vec<(Text, (Text, usize, usize))> = vec![];
    for hit in decl_re.find_all(body) {
        let k = strip(&body[hit[2].unwrap()..hit[3].unwrap()]).to_vec();
        let kind = re(r"^register\s+").search(&k, 0).map_or(k.clone(), |m| k[m[1].unwrap()..].to_vec());
        let first = kind.split(|&c| crate::scan::py_isspace(c)).find(|w| !w.is_empty()).map(st).unwrap_or_default();
        if !["return", "goto", "break", "continue"].contains(&first.as_str()) {
            let nm = body[hit[4].unwrap()..hit[5].unwrap()].to_vec();
            if !declared.iter().any(|(k, _)| *k == nm) {
                declared.push((nm, (kind, part.opening + 1 + hit[0].unwrap(), part.opening + 1 + hit[1].unwrap())));
            }
        }
    }
    let decl_of = |n: &[char]| declared.iter().find(|(k, _)| k == n).map(|(_, v)| v);
    let mut params: Vec<(Text, Text)> = vec![];
    let head_text = slice(clean, span.0, part.opening);
    let head = pf(r"\b$F\s*\(([^)]*)\)\s*$", name).search(head_text, 0);
    if let Some(h) = head {
        let inside = &head_text[h[2].unwrap()..h[3].unwrap()];
        let tail = re(&format!(r"({IDENT})\s*$"));
        for piece in inside.split(|&c| c == ',') {
            let piece = strip(piece);
            if let Some(m) = tail.search(piece, 0) {
                let g = &piece[m[2].unwrap()..m[3].unwrap()];
                if st(piece) != "void" && g != piece {
                    let kind = strip(&piece[..m[0].unwrap()]).to_vec();
                    match params.iter_mut().find(|(k, _)| k == g) {
                        Some(s) => s.1 = kind,
                        None => params.push((g.to_vec(), kind)),
                    }
                }
            }
        }
    }
    let mut outside_src = source[..span.0].to_vec();
    outside_src.extend_from_slice(&source[span.1.min(source.len())..]);
    let outside = blank(&outside_src);
    let mut results: Vec<(String, Text)> = vec![];
    let if_test = re(&format!(r"\bif\s*\(\s*({IDENT})\b"));
    let if_cand = re(r"\bif\s*\(");
    let opening_to_end = slice(clean, part.opening, part.end);
    'tests: for test in if_test.find_all(opening_to_end) {
        let flag = opening_to_end[test[2].unwrap()..test[3].unwrap()].to_vec();
        if decl_of(&flag).is_none() {
            continue;
        }
        let test_at = part.opening + test[0].unwrap();
        let candidates: Vec<usize> = if_cand.find_all(slice(clean, part.opening, test_at)).iter().map(|m| m[0].unwrap()).collect();
        let mut statement = None;
        for &c in candidates.iter().rev() {
            let start = c + part.opening;
            if let Some(end) = statement_end(clean, start, test_at) {
                if strip(slice(clean, end, test_at)).is_empty() {
                    statement = Some((start, end));
                    break;
                }
            }
        }
        let Some((s_start, s_end)) = statement else { continue };
        let text = slice(clean, s_start, s_end);
        let writes = pf(r"\b$F\s*=(?!=)\s*([^;]*);", &flag).find_all(text);
        let wval = |w: &Vec<Option<usize>>| strip(&text[w[2].unwrap()..w[3].unwrap()]).to_vec();
        if writes.is_empty() || writes.iter().any(|w| ![cs("0"), cs("1")].contains(&wval(w))) || !writes.iter().any(|w| wval(w) == cs("1")) {
            continue;
        }
        let assign = re(r"\s*=(?!=)");
        let reads = pf(r"\b$F\b", &flag).find_all(text).iter().any(|m| assign.match_at(slice_from(text, m[1].unwrap()), 0).is_none());
        if reads
            || re(r"\b(?:return|goto|break|continue)\b").search(text, 0).is_some()
            || re_m(&format!(r"^\s*{IDENT}\s*:(?!:)")).search(text, 0).is_some()
        {
            continue;
        }
        if !writes.iter().filter(|w| wval(w) == cs("1")).all(|w| terminal(clean, s_start + w[1].unwrap(), s_end)) {
            continue;
        }
        let h = match_end(&re(r"\s*if\s*\("), clean, s_start).ok_or(())?;
        let after = close(clean, h - 1, '(', ')').ok_or(())?;
        let then_end = statement_end(clean, after, s_end).ok_or(())?;
        let other = match_end(&re(r"\s*else\b"), clean, then_end);
        let before = rstrip(slice(clean, part.opening + 1, s_start)).to_vec();
        let zero_re = pf(r"\b$F\s*=\s*0\s*;$", &flag);
        let arms = match other {
            Some(o) => arm_zero(clean, after, then_end, &flag)? && arm_zero(clean, o, s_end, &flag)?,
            None => false,
        };
        if other.is_none() || !arms {
            if other.is_some() || zero_re.search(&before, 0).is_none() {
                continue;
            }
        }
        let mut names: Vec<Text> = vec![];
        for m in re(&format!(r"(?<![\w]){IDENT}")).find_all(text) {
            let token = text[m[0].unwrap()..m[1].unwrap()].to_vec();
            if !names.contains(&token) && !KEYWORDS.contains(&st(&token).as_str()) && token != flag {
                names.push(token);
            }
        }
        let (mut private, mut shared): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
        let mut ok = true;
        for token in &names {
            let word = format!(r"\b{}\b", esc(token));
            if decl_of(token).is_some() {
                let uses = count(&word, body);
                let inside = count(&word, text);
                if uses == inside + 1 {
                    private.push(token.clone());
                    continue;
                }
                shared.push(token.clone());
            } else if params.iter().any(|(k, _)| k == token) {
                shared.push(token.clone());
            } else if re(&word).search(&outside, 0).is_some() {
                continue;
            } else if re(&format!(r"\w[\s*]+{}\s*[;=\[]", esc(token))).search(text, 0).is_some()
                || re(&format!(r"\(\s*\*\s*{}\s*\)", esc(token))).search(text, 0).is_some()
            {
                continue;
            } else {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        let squashed: Text = {
            // `text.replace('&&', '  ')`: left to right, never overlapping
            let mut out = vec![];
            let mut i = 0;
            while i < text.len() {
                if i + 1 < text.len() && text[i] == '&' && text[i + 1] == '&' {
                    out.extend([' ', ' ']);
                    i += 2;
                } else {
                    out.push(text[i]);
                    i += 1;
                }
            }
            out
        };
        for v in &shared {
            let e = esc(v);
            let p = format!(
                r"(?<![\w.>]){e}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{e}\b|\b{e}\s*(?:\+\+|--)|(?&)\s*{e}\b(?!\s*[\[.])"
            );
            if re(&p).search(&squashed, 0).is_some() {
                continue 'tests;
            }
        }
        let mut helper = format!("{}_flag", st(name));
        let mut n = 2;
        while re(&format!(r"\b{}\b", helper.chars().map(|c| esc(&[c])).collect::<String>())).search(source, 0).is_some() {
            helper = format!("{}_flag{n}", st(name));
            n += 1;
        }
        let original = slice(source, s_start, s_end);
        let sub = |r: &Regex, t: &[char], repl: &str| super::csource::sub(r, t, &cs(repl));
        let mut converted = sub(&pf(r"\b$F\s*=\s*1\s*;", &flag), original, "return 1;");
        converted = sub(&pf_m(r"^[ \t]*$F\s*=\s*0\s*;[ \t]*\n", &flag), &converted, "");
        converted = sub(&pf(r"\b$F\s*=\s*0\s*;", &flag), &converted, ";");
        let mut signature_parts: Vec<String> = vec![];
        for v in &shared {
            let p = params.iter().find(|(k, _)| k == v).map(|(_, k)| k.clone()).filter(|k| !k.is_empty());
            let kind = match p {
                Some(k) => k,
                None => decl_of(v).ok_or(())?.0.clone(),
            };
            signature_parts.push(format!("{} {}", st(&kind), st(v)));
        }
        let signature = if signature_parts.is_empty() { "void".to_string() } else { signature_parts.join(", ") };
        let kind = st(&decl_of(&flag).unwrap().0);
        let locals_: String = private.iter().map(|v| format!("  {} {};\n", st(&decl_of(v).unwrap().0), st(v))).collect();
        let indent: Text = if original.contains(&'\n') {
            let last = original.split(|&c| c == '\n').last().unwrap();
            last.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
        } else {
            vec![]
        };
        let lines: Vec<&[char]> = converted.split(|&c| c == '\n').collect();
        let lead = |l: &[char]| l.len() - lstrip(l).len();
        let mut width = lines[1..].iter().filter(|l| !strip(l).is_empty()).map(|l| lead(l)).min().unwrap_or(indent.len());
        width = width.min(indent.len());
        let mut body_text = format!("  {}", st(lines[0]));
        for l in &lines[1..] {
            if !strip(l).is_empty() {
                body_text.push_str(&format!("\n  {}", st(slice_from(l, width))));
            } else {
                body_text.push('\n');
            }
        }
        let definition = format!("static inline {kind} {helper}({signature})\n{{\n{locals_}{body_text}\n  return 0;\n}}\n\n");
        let call = format!("{} = {helper}({});", st(&flag), shared.iter().map(|s| st(s)).collect::<Vec<_>>().join(", "));
        let mut edits: Vec<(usize, usize, Text)> = vec![(span.0, span.0, cs(&definition)), (s_start, s_end, cs(&call))];
        let zero = zero_re.search(&before, 0);
        if let (Some(z), None) = (&zero, other) {
            edits.push((part.opening + 1 + z[0].unwrap(), part.opening + 1 + z[1].unwrap(), vec![]));
        }
        for v in &private {
            let d = decl_of(v).unwrap();
            edits.push((d.1, d.2, vec![]));
        }
        results.push((FAMILY.to_string(), edit(source, &edits)));
    }
    Ok(results)
}

/// `variants(source, name)`; `None` where Python raises (see the module doc).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flag_predicate_inline.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
