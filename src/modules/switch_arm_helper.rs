//! switch_arm_helper.py: switch arms that differ only in their constants, written once as an inline helper.
//! Outside the domain (`dispatch` answers `ni`): a `case` label with no `:` after it (Python slices from the end), a constant
//! the port cannot hold, an unterminated declaration line, or a `None`/non-string argument.
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, group, lstrip, py_int, re, rstrip, slice, slice_from, span};
use super::{cs, escape};
use std::collections::BTreeMap;

type Text = Vec<char>;
const FAMILY: &str = "switch_arm_inline_helper";
const MINIMUM: usize = 3;
const KEYWORDS: &[&str] = &[
    "if", "else", "while", "do", "for", "switch", "return", "sizeof", "struct", "union", "enum", "const", "volatile", "register", "static", "unsigned",
    "signed", "char", "short", "int", "long", "float", "double", "void", "u8", "s8", "u16", "s16", "u32", "s32", "u64", "s64", "f32", "f64", "NULL",
];
const ASSIGN: &str = r"(?:[-+*/%&|^]|<<|>>)?=(?!=)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn is_keyword(t: &[char]) -> bool {
    let s = st(t);
    KEYWORDS.contains(&s.as_str())
}
fn is_ident(t: &[char]) -> bool {
    re(&format!(r"{IDENT}\Z")).match_at(t, 0).is_some()
}
fn is_number(t: &[char]) -> bool {
    re(&format!(r"{NUMBER}\Z")).match_at(t, 0).is_some()
}

/// `_value(token)`: `None` when the integer is beyond what the port holds.
fn value(token: &[char]) -> Option<i128> {
    let mut end = token.len();
    while end > 0 && matches!(token[end - 1], 'u' | 'U' | 'l' | 'L') {
        end -= 1;
    }
    let text = &token[..end];
    let hex = text.len() >= 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X');
    py_int(if hex { &text[2..] } else { text }, if hex { 16 } else { 10 })
}

struct Arm {
    start: usize,
    body: usize,
    core_end: usize,
    tail: Text,
    tokens: Vec<Text>,
    key: Text,
    private: Vec<Text>,
    shape: Vec<Text>,
}

/// `_arms(clean, opening, end)`: `None` entries are default arms. Outer `None`: a `case` without a colon.
pub fn arms_of(clean: &[char], opening: usize, end: usize) -> Option<Vec<Option<(usize, usize, usize)>>> {
    let mut labels: Vec<(bool, usize, usize)> = vec![];
    let mut depth = 0i32;
    let mut at = opening + 1;
    let default_re = re(r"default\s*:");
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    while at + 1 < end {
        let c = clean[at];
        if c == '{' || c == '(' {
            depth += 1;
        } else if c == '}' || c == ')' {
            depth -= 1;
        } else if depth == 0 && clean[at..].starts_with(&cs("case")) && !is_word(clean[at - 1]) && !clean.get(at + 4).is_some_and(|&c| is_word(c)) {
            // (a name that only starts with `case` took the next label's colon: an arm that ended before it began)
            let colon = clean[at..end].iter().position(|&x| matches!(x, ':' | ';' | '{' | '}')).filter(|&c| clean[at + c] == ':')?;
            labels.push((true, at, at + colon + 1));
        } else if depth == 0 && default_re.match_at(slice_from(clean, at), 0).is_some() && !is_word(clean[at - 1]) {
            let colon = clean[at..].iter().position(|&x| x == ':')?;
            labels.push((false, at, at + colon + 1));
        }
        at += 1;
    }
    let mut arms = vec![];
    for n in 0..labels.len() {
        let (case, start, body) = labels[n];
        let stop = if n + 1 < labels.len() { labels[n + 1].1 } else { end - 1 };
        arms.push(if case { Some((start, body, stop)) } else { None });
    }
    Some(arms)
}

fn squeeze(t: &[char]) -> Text {
    let mut out = vec![];
    let mut pending = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !pending {
                out.push(' ');
            }
            pending = true;
        } else {
            pending = false;
            out.push(c);
        }
    }
    out
}

/// `_split(text)`: the arm's statements and its closing `goto L;` / `break;`.
fn split_arm(text: &[char]) -> Option<(Text, Text)> {
    let stripped = rstrip(text);
    let tail = re(&format!(r"(?:\bgoto\s+{IDENT}|\bbreak)\s*;$")).search(stripped, 0)?;
    let core = &stripped[..tail[0].unwrap()];
    let label = re(&format!(r"(?<![\w?:])(?:case\b[^:]*|default\s*|{IDENT}\s*):(?!:)"));
    if strip(core).is_empty()
        || label.search(core, 0).is_some()
        || re(r"\b(?:break|continue|goto|return|case|default|switch)\b").search(core, 0).is_some()
        || core.iter().filter(|&&c| c == '{').count() != core.iter().filter(|&&c| c == '}').count()
    {
        return None;
    }
    Some((core.to_vec(), squeeze(slice(stripped, tail[0].unwrap(), tail[1].unwrap()))))
}

/// `_declarations(clean, opening, end)`: name -> (type text, declaration span).
fn declarations_of(clean: &[char], opening: usize, end: usize) -> BTreeMap<Text, (Text, (usize, usize))> {
    let mut found = BTreeMap::new();
    let mut depth = 0;
    let region = slice(clean, opening, end);
    let pat = re(&format!(
        r"[{{}}]|(?<=[;{{}}])\s*(?P<decl>(?:register\s+)?(?:(?:unsigned|signed|struct|union)\s+)?{IDENT}(?:\s+{IDENT})??[\s*]+(?<![\w])(?P<name>{IDENT})\s*;)"
    ));
    for hit in pat.find_all(region) {
        let whole = slice(region, hit[0].unwrap(), hit[1].unwrap());
        if whole == ['{'] {
            depth += 1;
            continue;
        }
        if whole == ['}'] {
            depth -= 1;
            continue;
        }
        if depth != 1 || hit[2].is_none() {
            continue;
        }
        let decl = group(region, &hit, 1);
        let name = group(region, &hit, 2);
        let cut = (0..=decl.len().saturating_sub(name.len())).rev().find(|&i| decl[i..].starts_with(name)).unwrap_or(0);
        let kind = strip(&decl[..cut]);
        if re(r"(?:return|goto|break|continue)\b").match_at(kind, 0).is_some() || kind.is_empty() {
            continue;
        }
        let kind_text = re(r"^register\s+").match_at(kind, 0).map_or(kind.to_vec(), |m| kind[m[1].unwrap()..].to_vec());
        let (ds, de) = span(&hit, 1);
        found.insert(name.to_vec(), (kind_text, (opening + ds, opening + de)));
    }
    found
}

/// `_parameters(clean, start, opening, name)`.
fn parameters_of(clean: &[char], start: usize, opening: usize, name: &[char]) -> BTreeMap<Text, Text> {
    let head = slice(clean, start, opening);
    let mut params = BTreeMap::new();
    let Some(found) = re(&format!(r"\b{}\s*\((?P<list>[^)]*)\)\s*$", esc(name))).search(head, 0) else { return params };
    let list = group(head, &found, 1);
    for piece in list.split(|&c| c == ',') {
        let piece = strip(piece);
        let Some(hit) = re(&format!(r"({IDENT})\s*$")).search(piece, 0) else { continue };
        let word = group(piece, &hit, 1);
        if piece == cs("void").as_slice() || word == piece {
            continue;
        }
        params.insert(word.to_vec(), strip(&piece[..hit[0].unwrap()]).to_vec());
    }
    params
}

fn helper_name(name: &[char], key: &[char], source: &[char]) -> Text {
    let base = format!("{}_arm_{}", st(name), st(key));
    let mut text = base.clone();
    let mut n = 2;
    while re(&format!(r"\b{}\b", esc(&cs(&text)))).search(source, 0).is_some() {
        text = format!("{base}_{n}");
        n += 1;
    }
    cs(&text)
}

/// `_reindent(text)`.
fn reindent(text: &[char]) -> Text {
    let trimmed: &[char] = {
        let mut a = 0;
        let mut b = text.len();
        while a < b && text[a] == '\n' {
            a += 1;
        }
        while b > a && text[b - 1] == '\n' {
            b -= 1;
        }
        &text[a..b]
    };
    let mut lines: Vec<&[char]> = trimmed.split(|&c| c == '\n').collect();
    while !lines.is_empty() && strip(lines[0]).is_empty() {
        lines.remove(0);
    }
    let indent = lines.iter().filter(|l| !strip(l).is_empty()).map(|l| l.len() - lstrip(l).len()).min().unwrap_or(0);
    let mut out = vec![];
    for (k, line) in lines.iter().enumerate() {
        if k > 0 {
            out.push('\n');
        }
        if !strip(line).is_empty() {
            out.push(' ');
            out.push(' ');
            out.extend_from_slice(slice_from(line, indent));
        }
    }
    out
}

fn contains_text(set: &[Text], t: &[char]) -> bool {
    set.iter().any(|x| x == t)
}

/// `_apply(...)`: outer `None`: outside the domain.
fn apply(
    source: &[char],
    name: &[char],
    run: &[Arm],
    declarations: &BTreeMap<Text, (Text, (usize, usize))>,
    parameters: &BTreeMap<Text, Text>,
    sp: (usize, usize),
) -> Option<Vec<Text>> {
    let first = &run[0];
    let tokens = &first.tokens;
    let mut private: Vec<Text> = vec![];
    for t in tokens {
        if contains_text(&first.private, t) && !contains_text(&private, t) {
            private.push(t.clone());
        }
    }
    let mut shared: Vec<Text> = vec![];
    for t in tokens {
        if is_keyword(t) || contains_text(&first.private, t) || !is_ident(t) {
            continue;
        }
        if (parameters.contains_key(t) || declarations.contains_key(t)) && !contains_text(&shared, t) {
            shared.push(t.clone());
        }
    }
    let core = slice(source, first.body, first.core_end);
    for variable in &shared {
        let v = esc(variable);
        let masked: Text = {
            let mut c = core.to_vec();
            let mut i = 0;
            while i + 1 < c.len() {
                if c[i] == '&' && c[i + 1] == '&' {
                    c[i] = ' ';
                    c[i + 1] = ' ';
                    i += 2;
                } else {
                    i += 1;
                }
            }
            c
        };
        if re(&format!(r"(?<![\w.>]){v}\s*{ASSIGN}")).search(core, 0).is_some()
            || re(&format!(r"(?:\+\+|--)\s*{v}\b|\b{v}\s*(?:\+\+|--)")).search(core, 0).is_some()
            || re(&format!(r"(?&)\s*{v}\b(?!\s*[\[.])")).search(&masked, 0).is_some()
        {
            return Some(vec![]);
        }
    }
    for arm in run {
        if arm.private.iter().any(|p| !declarations.contains_key(p)) {
            return Some(vec![]);
        }
    }
    let mut both = source[..sp.0].to_vec();
    both.extend_from_slice(&source[sp.1..]);
    let outside = blank(&both);
    let mut unique: Vec<&Text> = vec![];
    for t in tokens {
        if !unique.contains(&t) {
            unique.push(t);
        }
    }
    for token in unique {
        if is_keyword(token)
            || contains_text(&first.private, token)
            || contains_text(&shared, token)
            || !is_ident(token)
            || re(&format!(r"\b{}\b", esc(token))).search(&outside, 0).is_some()
        {
            continue;
        }
        if re(&format!(r"\w[\s*]+{}\s*[;=\[]", esc(token))).search(core, 0).is_none() {
            return Some(vec![]);
        }
    }
    if tokens.is_empty() {
        return Some(vec![]);
    }
    let positions: Vec<usize> = (0..tokens.len()).filter(|&n| is_number(&tokens[n])).collect();
    let mut vectors: Vec<Vec<i128>> = vec![];
    for &n in &positions {
        let mut v = vec![];
        for arm in run {
            v.push(value(&arm.tokens[n])?);
        }
        vectors.push(v);
    }
    let distinct = |v: &Vec<i128>| {
        let mut u = v.clone();
        u.sort();
        u.dedup();
        u.len()
    };
    let mut varying: Vec<Vec<i128>> = vec![];
    for v in &vectors {
        if distinct(v) > 1 && !varying.contains(v) {
            varying.push(v.clone());
        }
    }
    if varying.is_empty() {
        return Some(vec![]);
    }
    let key_lower: Text = first.key.iter().flat_map(|c| c.to_lowercase()).collect();
    let key_final: Text = if key_lower.is_empty() { cs("case") } else { key_lower };
    let helper = helper_name(name, &key_final, source);
    let mut results = vec![];
    let mut reversed = varying.clone();
    reversed.reverse();
    let number_split = re(r"(\b0[xX][0-9a-fA-F]+[uUlL]*\b|\b\d+[uUlL]*\b)");
    let piece_number = re(r"(?:0[xX][0-9a-fA-F]+[uUlL]*|\d+[uUlL]*)\Z");
    for order in [varying.clone(), reversed] {
        let names: Vec<(Vec<i128>, Text)> = order.iter().enumerate().map(|(n, v)| (v.clone(), cs(&format!("k{n}")))).collect();
        let lookup = |v: &Vec<i128>| names.iter().find(|(k, _)| k == v).map(|x| x.1.clone());
        let mut pieces: Vec<Text> = vec![];
        let mut last = 0;
        for m in number_split.find_all(core) {
            pieces.push(core[last..m[0].unwrap()].to_vec());
            pieces.push(core[m[0].unwrap()..m[1].unwrap()].to_vec());
            last = m[1].unwrap();
        }
        pieces.push(core[last..].to_vec());
        let mut literal = 0;
        let mut template: Text = vec![];
        for piece in &pieces {
            if !piece.is_empty() && piece_number.match_at(piece, 0).is_some() {
                let vector = vectors.get(literal);
                literal += 1;
                if let Some(v) = vector {
                    if let Some(nm) = lookup(v) {
                        if distinct(v) > 1 {
                            template.extend(nm);
                            continue;
                        }
                    }
                }
            }
            template.extend_from_slice(piece);
        }
        if literal != positions.len() {
            return Some(vec![]);
        }
        let mut params: Vec<String> = vec![];
        for v in &shared {
            let ty = match parameters.get(v) {
                Some(p) if !p.is_empty() => p.clone(),
                _ => declarations.get(v)?.0.clone(),
            };
            params.push(format!("{} {}", st(&ty), st(v)));
        }
        for v in &order {
            params.push(format!("int {}", st(&lookup(v).unwrap())));
        }
        let mut locals = String::new();
        for v in &private {
            locals.push_str(&format!("  {} {};\n", st(&declarations[v].0), st(v)));
        }
        let param_text = if params.is_empty() { "void".to_string() } else { params.join(", ") };
        let definition = format!(
            "static inline void {}({})\n{{\n{}{}\n}}\n\n",
            st(&helper),
            param_text,
            locals,
            st(rstrip(&reindent(&template)))
        );
        let mut edits: Vec<(usize, usize, Text)> = vec![(sp.0, sp.0, cs(&definition))];
        for (ai, arm) in run.iter().enumerate() {
            let mut arguments: Vec<String> = shared.iter().map(|s| st(s)).collect();
            for v in &order {
                // `values[names[vector]]`: the arm's token at the last position carrying this vector (a later one overwrites)
                let n = positions.iter().zip(&vectors).filter(|(_, vec)| *vec == v).map(|(n, _)| *n).last().unwrap();
                arguments.push(st(&arm.tokens[n]));
            }
            let _ = ai;
            edits.push((arm.body, arm.core_end, cs(&format!("\n        {}({});\n        ", st(&helper), arguments.join(", ")))));
        }
        let mut removed: Vec<(usize, usize)> = vec![];
        for arm in run {
            for variable in &arm.private {
                let (start, stop) = declarations[variable].1;
                if removed.contains(&(start, stop)) {
                    continue;
                }
                removed.push((start, stop));
                let line_start = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let line_end = source[stop..].iter().position(|&c| c == '\n').map(|p| stop + p)?;
                if strip(slice(source, line_start, start)).is_empty() && strip(slice(source, stop, line_end)).is_empty() {
                    edits.push((line_start, line_end + 1, vec![]));
                } else {
                    edits.push((start, stop, vec![]));
                }
            }
        }
        results.push(edit(source, &edits));
    }
    Some(results)
}

/// `variants(source, name)`. `None`: outside the domain.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let part = view(source, name);
    let sp = find(source, name);
    let (Some(part), Some(sp)) = (part, sp) else { return Some(vec![]) };
    let clean = &part.clean;
    let declarations = declarations_of(clean, part.opening, part.end);
    let parameters = parameters_of(clean, sp.0, part.opening, name);
    let body = slice(clean, part.opening + 1, part.end - 1);
    let mut counts: BTreeMap<Text, usize> = BTreeMap::new();
    for m in re(IDENT).find_all(body) {
        *counts.entry(group(body, &m, 0).to_vec()).or_insert(0) += 1;
    }
    let token_re = re(r"0[xX][0-9a-fA-F]+[uUlL]*|\d+[uUlL]*|[A-Za-z_]\w*|->|<<=|>>=|[-+*/%&|^!=<>]=|&&|\|\||\+\+|--|<<|>>|\S");
    let mut results: Vec<Text> = vec![];
    let region = slice(clean, part.opening, part.end);
    for sw in re(r"\bswitch\s*\(").find_all(region) {
        let paren = part.opening + sw[1].unwrap() - 1;
        let Some(after) = close(clean, paren, '(', ')').filter(|&a| a != 0) else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice_from(clean, after), 0) else { continue };
        let opening = after + brace[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        let mut arms: Vec<Option<Arm>> = vec![];
        for arm in arms_of(clean, opening, end)? {
            let Some((start, body_start, stop)) = arm else {
                arms.push(None);
                continue;
            };
            let Some((core, tail)) = split_arm(slice(clean, body_start, stop)) else {
                arms.push(None);
                continue;
            };
            let tokens: Vec<Text> = token_re.find_all(&core).iter().map(|m| group(&core, m, 0).to_vec()).collect();
            let key_src = slice(clean, start + 4, body_start.saturating_sub(1));
            let key: Text = key_src.iter().copied().filter(|&c| c.is_alphanumeric() || c == '_').collect();
            arms.push(Some(Arm { start, body: body_start, core_end: body_start + core.len(), tail, tokens, key, private: vec![], shape: vec![] }));
        }
        // `_groups`
        let mut runs: Vec<Vec<Arm>> = vec![];
        let mut current: Vec<Arm> = vec![];
        arms.push(None);
        for arm in arms {
            let mut arm = arm;
            if let Some(a) = arm.as_mut() {
                let mut private: Vec<Text> = vec![];
                for t in &a.tokens {
                    let n = a.tokens.iter().filter(|x| *x == t).count();
                    if declarations.contains_key(t) && counts.get(t).copied().unwrap_or(0) == n + 1 && !private.contains(t) {
                        private.push(t.clone());
                    }
                }
                a.private = private;
                let mut names: Vec<Text> = vec![];
                let mut shape: Vec<Text> = vec![];
                for t in &a.tokens {
                    if is_number(t) {
                        shape.push(cs("#"));
                    } else if a.private.contains(t) {
                        let idx = match names.iter().position(|x| x == t) {
                            Some(i) => i,
                            None => {
                                names.push(t.clone());
                                names.len() - 1
                            }
                        };
                        shape.push(cs(&format!("@{idx}")));
                    } else {
                        shape.push(t.clone());
                    }
                }
                shape.push(a.tail.clone());
                a.shape = shape;
            }
            if let Some(a) = &arm {
                if !current.is_empty() && a.shape == current[0].shape {
                    current.push(arm.take().unwrap());
                    continue;
                }
            }
            if current.len() >= MINIMUM {
                runs.push(std::mem::take(&mut current));
            }
            current = match arm {
                Some(a) => vec![a],
                None => vec![],
            };
        }
        for run in &runs {
            for text in apply(source, name, run, &declarations, &parameters, sp)? {
                results.push(text);
            }
        }
        let _ = (arms_unused as fn(), 0);
    }
    let mut unique: Vec<Text> = vec![];
    for t in results {
        if !unique.contains(&t) {
            unique.push(t);
        }
    }
    Some(unique.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

fn arms_unused() {}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "switch_arm_helper.variants" => {
            let ffi = is_ffi(a);
            if a.len() != 2 {
                return Some("ni".into());
            }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            Some(match variants(&source, &fname) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
