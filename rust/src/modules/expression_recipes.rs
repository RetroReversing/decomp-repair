//! expression_recipes.py: `template` (learn a small expression edit) and `apply` (use it on other C).
//! `repair_tokens.tokens` (a regex findall) is inlined as `tokens`. The recipe dict travels as a list of [key, value] pairs.
//! `apply` answers `ni` (keep the Python) when the recipe is missing a key, holds a non-list/int, or has a negative or
//! out-of-range start/length (the Python raises IndexError or indexes from the end).
use super::difflib::Matcher;
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::HashMap;

type Tok = Vec<char>;

const TYPES: &[&str] = &["unsigned", "signed", "int", "short", "long", "char", "s8", "s16", "s32", "u8", "u16", "u32"];
const KW_EXTRA: &str = "return if else for while do switch case default break continue goto sizeof typedef struct union enum void float double const volatile static extern register auto inline restrict _Bool";
const OPERATORS: &[&str] = &["(", ")", "+", "-", "*", "/", "%", "&", "|", "^", "~", "!", "<<", ">>", "<", ">", "<=", ">=", "==", "!="];

fn is_type(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    TYPES.contains(&s.as_str())
}
fn is_keyword(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    TYPES.contains(&s.as_str()) || KW_EXTRA.split(' ').any(|k| k == s)
}
fn is_op(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    OPERATORS.contains(&s.as_str())
}
fn is_str(t: &[char], s: &str) -> bool {
    t.iter().copied().eq(s.chars())
}

fn ident() -> Regex {
    rx(&[&cs(r"[A-Za-z_]\w*")], 0)
}
fn fullmatch_ident(re: &Regex, t: &[char]) -> bool {
    matches!(re.match_at(t, 0), Some(c) if c[1] == Some(t.len()))
}

/// `repair_tokens.TOKEN`.
pub fn token_re() -> Regex {
    rx(
        &[&cs(r#"/\*.*?\*/|//[^\n]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[A-Za-z_]\w*|0[xX][0-9a-fA-F]+[uUlL]*|\d+[uUlL]*|>>=|<<=|->|\+\+|--|&&|\|\||==|!=|<=|>=|<<|>>|\s+|."#)],
        DOTALL,
    )
}

pub fn tokens(source: &[char]) -> Vec<Tok> {
    let re = token_re();
    re.find_all(source).iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn significant(source: &[char]) -> Vec<Tok> {
    tokens(source)
        .into_iter()
        .filter(|t| !t.iter().all(|&c| py_isspace(c)) && !t.starts_with(&['/', '*']) && !t.starts_with(&['/', '/']))
        .collect()
}

fn has_word(text: &[char], words: &str) -> bool {
    rx(&[&cs(r"\b(?:"), &cs(words), &cs(r")\b")], 0).search(text, 0).is_some()
}

fn calls_in(id: &Regex, seq: &[Tok]) -> HashMap<Tok, usize> {
    let mut m = HashMap::new();
    for w in seq.windows(2) {
        if fullmatch_ident(id, &w[0]) && !is_type(&w[0]) && is_str(&w[1], "(") {
            *m.entry(w[0].clone()).or_insert(0) += 1;
        }
    }
    m
}

pub struct Recipe {
    pub pattern: Vec<Tok>,
    pub replacement: Vec<Tok>,
    pub start: usize,
    pub length: usize,
}

pub fn template(before: &[char], after: &[char]) -> Option<Recipe> {
    let both: Vec<char> = before.iter().chain(after.iter()).copied().collect();
    if both.contains(&'#') || has_word(&both, "asm|__asm__") {
        return None;
    }
    let (left, right) = (significant(before), significant(after));
    let id = ident();
    let (cl, cr) = (calls_in(&id, &left), calls_in(&id, &right));
    if cr.iter().any(|(k, v)| *v > *cl.get(k).unwrap_or(&0)) {
        return None;
    }
    let m = Matcher::new(&left, &right);
    let edits: Vec<_> = m.opcodes().into_iter().filter(|o| o.0 != "equal").collect();
    if edits.is_empty() {
        return None;
    }
    let (a, c) = (edits[0].1, edits[0].3);
    let (b, d) = (edits[edits.len() - 1].2, edits[edits.len() - 1].4);
    if (b - a).max(d - c) > 8 || a < 2 || left.len() - b < 2 {
        return None;
    }
    let (old, new) = (&left[a..b], &right[c..d]);
    for seq in [old, new] {
        if seq.windows(2).any(|w| fullmatch_ident(&id, &w[0]) && !is_type(&w[0]) && is_str(&w[1], "(")) {
            return None;
        }
    }
    if new.iter().any(|t| !old.contains(t) && !is_type(t) && !is_op(t)) {
        return None;
    }
    const BAD: &[&str] = &["{", "}", ";", ",", "=", "++", "--", "->", "[", "]"];
    if old.iter().chain(new.iter()).any(|t| {
        let s: String = t.iter().collect();
        BAD.contains(&s.as_str()) || t.first() == Some(&'"') || t.first() == Some(&'\'')
    }) {
        return None;
    }
    let mut names: HashMap<Tok, Tok> = HashMap::new();
    let mut encode = |seq: &[Tok]| -> Vec<Tok> {
        seq.iter()
            .map(|t| {
                if fullmatch_ident(&id, t) && !is_keyword(t) {
                    let n = names.len();
                    names.entry(t.clone()).or_insert_with(|| cs(&format!("${n}"))).clone()
                } else {
                    t.clone()
                }
            })
            .collect()
    };
    let context = a.min(8);
    let hi = (b + 8).min(left.len());
    let pattern = encode(&left[a - context..hi]);
    let replacement = encode(new);
    Some(Recipe { pattern, replacement, start: context, length: b - a })
}

/// `Some(None)`: Python None; outer `None`: left to the Python (see the module doc).
pub fn apply(source: &[char], r: &Recipe) -> Option<Option<Vec<char>>> {
    let parts = tokens(source);
    let positions: Vec<usize> = (0..parts.len())
        .filter(|&i| {
            let t = &parts[i];
            !t.iter().all(|&c| py_isspace(c)) && !t.starts_with(&['/', '*']) && !t.starts_with(&['/', '/'])
        })
        .collect();
    let id = ident();
    let pat = &r.pattern;
    let mut hits: Vec<(usize, HashMap<Tok, Tok>)> = vec![];
    if positions.len() >= pat.len() {
        for start in 0..=(positions.len() - pat.len()) {
            let mut bindings: HashMap<Tok, Tok> = HashMap::new();
            let mut valid = true;
            for (offset, wanted) in pat.iter().enumerate() {
                let actual = &parts[positions[start + offset]];
                if wanted.first() == Some(&'$') {
                    if !fullmatch_ident(&id, actual) || is_keyword(actual) {
                        valid = false;
                        break;
                    }
                    let bound = bindings.entry(wanted.clone()).or_insert_with(|| actual.clone());
                    if bound != actual {
                        valid = false;
                        break;
                    }
                } else if wanted != actual {
                    valid = false;
                    break;
                }
            }
            if valid {
                let mut vals: Vec<&Tok> = bindings.values().collect();
                vals.sort();
                vals.dedup();
                if vals.len() == bindings.len() {
                    hits.push((start, bindings));
                }
            }
        }
    }
    if hits.len() != 1 {
        return Some(None);
    }
    let (start, bindings) = &hits[0];
    let at = start + r.start;
    if at >= positions.len() || (r.length > 0 && at + r.length - 1 >= positions.len()) {
        return None;
    }
    let begin = positions[at];
    let end = if r.length > 0 { positions[at + r.length - 1] + 1 } else { begin };
    let rep: Vec<Vec<char>> = r.replacement.iter().map(|t| bindings.get(t).unwrap_or(t).clone()).collect();
    let mut out: Vec<char> = parts[..begin].iter().flatten().copied().collect();
    for (i, t) in rep.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.extend_from_slice(t);
    }
    out.extend(parts[end..].iter().flatten().copied());
    Some(Some(out))
}

fn strs(v: &[Tok]) -> String {
    format!("[{}]", v.iter().map(|t| super::fmt::s(t)).collect::<Vec<_>>().join(","))
}

fn parse_recipe(a: &str) -> Option<Recipe> {
    use super::fmt::*;
    let mut pattern = None;
    let mut replacement = None;
    let (mut start, mut length) = (None, None);
    for pair in items(a) {
        let kv = items(pair);
        let key: String = text(kv[0]).iter().collect();
        match key.as_str() {
            "pattern" => pattern = Some(items(kv[1]).into_iter().map(text).collect::<Vec<_>>()),
            "replacement" => replacement = Some(items(kv[1]).into_iter().map(text).collect::<Vec<_>>()),
            "start" => start = kv[1].parse::<usize>().ok(),
            "length" => length = kv[1].parse::<usize>().ok(),
            _ => {}
        }
    }
    Some(Recipe { pattern: pattern?, replacement: replacement?, start: start?, length: length? })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "expression_recipes.template" => Some(match template(&text(a[0]), &text(a[1])) {
            None => "none".into(),
            Some(r) => format!(
                "[[{},{}],[{},{}],[{},{}],[{},{}]]",
                s(&cs("pattern")), strs(&r.pattern), s(&cs("replacement")), strs(&r.replacement),
                s(&cs("start")), r.start, s(&cs("length")), r.length
            ),
        }),
        "expression_recipes.apply" => Some(match parse_recipe(a[1]) {
            None => "ni".into(),
            Some(r) => apply(&text(a[0]), &r).map_or("ni".into(), |x| opt(x, |v| s(&v))),
        }),
        _ => None,
    }
}
