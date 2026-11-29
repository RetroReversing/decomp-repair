//! statement_tree_switch.py: a comparison tree over one variable in the middle of a function, written as the `switch` it came from.
//! Public Python-named function: `variants(source, name)`. `Err(())` is where Python raises something that is not its own
//! `Bail` (`int(text, 0)` on an octal-looking literal, an `IndexError`, recursion too deep); `dispatch` answers `ni`.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, slice, span};
use super::escape;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "statement_tree_switch";
const LIMIT: usize = 4;
const SPAN: i128 = 32;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?\s*(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

/// `Bail` (the module's own exception: no variants) or `Raise` (Python would raise: hand back).
#[derive(Debug)]
enum Fail {
    Bail,
    Raise,
}
type R<T> = Result<T, Fail>;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

type Test = (Text, String, i128);

/// `_number(text)`: `int(re.sub(r'[uUlL]+$', '', text.replace(' ', '')), 0)`.
fn number(text: &[char]) -> R<i128> {
    let mut t: Text = text.iter().filter(|&&c| c != ' ').cloned().collect();
    while matches!(t.last(), Some('u') | Some('U') | Some('l') | Some('L')) {
        t.pop();
    }
    let (neg, digits) = match t.first() {
        Some('-') => (true, &t[1..]),
        Some('+') => (false, &t[1..]),
        _ => (false, &t[..]),
    };
    let value = if digits.len() > 1 && (digits[1] == 'x' || digits[1] == 'X') && digits[0] == '0' {
        py_int(&digits[2..], 16)
    } else if digits.len() > 1 && digits[0] == '0' && digits.iter().any(|&d| d != '0') {
        None
    } else {
        py_int(digits, 10)
    };
    let value = value.ok_or(Fail::Raise)?;
    Ok(if neg { -value } else { value })
}

fn test(cond: &[char]) -> R<Option<Test>> {
    let forward = re(&format!(r"^\s*\(?\s*({IDENT})\s*(==|!=|<=|>=|<|>)\s*({NUMBER})\s*\)?\s*$"));
    if let Some(h) = forward.match_at(cond, 0) {
        return Ok(Some((group(cond, &h, 1).to_vec(), string(group(cond, &h, 2)), number(group(cond, &h, 3))?)));
    }
    let backward = re(&format!(r"^\s*\(?\s*({NUMBER})\s*(==|!=|<=|>=|<|>)\s*({IDENT})\s*\)?\s*$"));
    if let Some(h) = backward.match_at(cond, 0) {
        let flipped = match string(group(cond, &h, 2)).as_str() {
            "==" => "==",
            "!=" => "!=",
            "<" => ">",
            "<=" => ">=",
            ">" => "<",
            _ => "<=",
        };
        return Ok(Some((group(cond, &h, 3).to_vec(), flipped.to_string(), number(group(cond, &h, 1))?)));
    }
    Ok(None)
}

/// `_split(cond, token)`: `cond` cut at the top-level `token`.
fn split(cond: &[char], token: &str) -> Vec<Text> {
    let token = chars(token);
    let (mut parts, mut depth, mut last, mut at) = (vec![], 0i64, 0usize, 0usize);
    while at < cond.len() {
        let c = cond[at];
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth == 0 && cond[at..].starts_with(&token) {
            parts.push(cond[last..at].to_vec());
            at += token.len();
            last = at;
            continue;
        }
        at += 1;
    }
    parts.push(cond[last..].to_vec());
    parts
}

fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}

fn atoms(cond: &[char], depth: usize) -> R<Option<Vec<Test>>> {
    if depth > 200 {
        return Err(Fail::Raise);
    }
    let mut cond = strip(cond).to_vec();
    while cond.first() == Some(&'(') && cond.last() == Some(&')') && cond.len() >= 2 {
        let inner = &cond[1..cond.len() - 1];
        if count(inner, '(') != count(inner, ')') {
            break;
        }
        cond = strip(inner).to_vec();
    }
    let mut out = vec![];
    for or_part in split(&cond, "||") {
        for and_part in split(&or_part, "&&") {
            let and_part = strip(&and_part).to_vec();
            if and_part.first() == Some(&'(') && and_part.last() == Some(&')') && and_part.len() >= 2 {
                let inner = &and_part[1..and_part.len() - 1];
                if split(inner, "||").len() > 1 || split(inner, "&&").len() > 1 {
                    match atoms(&and_part, depth + 1)? {
                        Some(i) => out.extend(i),
                        None => return Ok(None),
                    }
                    continue;
                }
            }
            match test(&and_part)? {
                Some(t) => out.push(t),
                None => return Ok(None),
            }
        }
    }
    Ok(Some(out))
}

fn holds(cond: &[char], value: i128, depth: usize) -> R<Option<bool>> {
    if depth > 200 {
        return Err(Fail::Raise);
    }
    let cond = strip(cond).to_vec();
    if cond.first() == Some(&'(') && cond.last() == Some(&')') && cond.len() >= 2 {
        let inner = &cond[1..cond.len() - 1];
        if count(inner, '(') == count(inner, ')') {
            return holds(inner, value, depth + 1);
        }
    }
    for (token, any) in [("||", true), ("&&", false)] {
        let parts = split(&cond, token);
        if parts.len() > 1 {
            let mut results = vec![];
            for p in &parts {
                results.push(holds(p, value, depth + 1)?);
            }
            if results.iter().any(|r| r.is_none()) {
                return Ok(None);
            }
            return Ok(Some(if any { results.iter().any(|r| *r == Some(true)) } else { results.iter().all(|r| *r == Some(true)) }));
        }
    }
    Ok(test(&cond)?.map(|(_, op, k)| match op.as_str() {
        "==" => value == k,
        "!=" => value != k,
        "<" => value < k,
        "<=" => value <= k,
        ">" => value > k,
        _ => value >= k,
    }))
}

fn skip(clean: &[char], mut at: usize, end: usize) -> usize {
    while at < end && matches!(clean[at], ' ' | '\t' | '\n') {
        at += 1;
    }
    at
}

fn find_from(clean: &[char], c: char, from: usize) -> Option<usize> {
    clean.get(from..)?.iter().position(|&x| x == c).map(|p| p + from)
}

/// `_statement_end(clean, at, end)`: end of the `if` statement (its `else` blocks included) that starts at `at`.
fn statement_end(clean: &[char], at: usize, end: usize) -> Option<usize> {
    let head = re(r"if\s*\(").match_at(slice(clean, at, end), 0)?;
    let cond_close = close(clean, at + head[1].unwrap() - 1, '(', ')').filter(|&c| c != 0)?;
    let then_open = find_from(clean, '{', cond_close)?;
    if !strip(slice(clean, cond_close, then_open)).is_empty() {
        return None;
    }
    let stop = close(clean, then_open, '{', '}').filter(|&c| c != 0)?;
    let after = skip(clean, stop, end);
    if re(r"else\b").match_at(slice(clean, after, end), 0).is_some() {
        let k = skip(clean, after + 4, end);
        if clean.get(k) == Some(&'{') {
            return close(clean, k, '{', '}');
        }
        return statement_end(clean, k, end);
    }
    Some(stop)
}

#[derive(Clone)]
enum Item {
    If(Text, Vec<Item>, Option<Vec<Item>>, Text),
    Plain(Text),
}

fn statements(source: &[char], clean: &[char], start: usize, end: usize) -> R<Vec<Item>> {
    let mut items = vec![];
    let mut i = start;
    let keyword = re(&format!(r"(?:for|while|do|switch|goto|case|default|break|continue|return)\b|{IDENT}\s*:(?!:)"));
    let if_re = re(r"if\s*\(");
    while i < end {
        i = skip(clean, i, end);
        if i >= end {
            break;
        }
        if if_re.match_at(slice(clean, i, end), 0).is_some() {
            let stop = statement_end(clean, i, end).ok_or(Fail::Bail)?;
            let cond_open = find_from(clean, '(', i).ok_or(Fail::Raise)?;
            let cond_close = close(clean, cond_open, '(', ')').ok_or(Fail::Raise)?;
            let then_open = find_from(clean, '{', cond_close).ok_or(Fail::Raise)?;
            let then_close = close(clean, then_open, '{', '}').ok_or(Fail::Raise)?;
            let mut other = None;
            if stop != then_close {
                let else_at = skip(clean, skip(clean, then_close, end) + 4, end);
                let c = *clean.get(else_at).ok_or(Fail::Raise)?;
                other = Some(if c == '{' { statements(source, clean, else_at + 1, stop - 1)? } else { statements(source, clean, else_at, stop)? });
            }
            let then = statements(source, clean, then_open + 1, then_close - 1)?;
            items.push(Item::If(slice(clean, cond_open + 1, cond_close - 1).to_vec(), then, other, strip(slice(source, i, stop)).to_vec()));
            i = stop;
            continue;
        }
        if keyword.match_at(slice(clean, i, end), 0).is_some() || clean[i] == '{' {
            return Err(Fail::Bail);
        }
        let (mut stop, mut depth) = (i, 0i64);
        while stop < end {
            let c = clean[stop];
            depth += (c == '(' || c == '[') as i64 - (c == ')' || c == ']') as i64;
            if c == '{' || c == '}' {
                return Err(Fail::Bail);
            }
            if c == ';' && depth == 0 {
                break;
            }
            stop += 1;
        }
        if stop >= end {
            return Err(Fail::Bail);
        }
        items.push(Item::Plain(strip(slice(source, i, stop + 1)).to_vec()));
        i = stop + 1;
    }
    Ok(items)
}

fn changes(var: &[char], text: &[char]) -> bool {
    let v = string(&escape(var));
    re(&format!(
        r"(?<![\w.]){v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{v}\b|\b{v}\s*(?:\+\+|--)"
    ))
    .search(text, 0)
    .is_some()
}

fn atoms_vars(a: &[Test]) -> BTreeSet<Text> {
    a.iter().map(|t| t.0.clone()).collect()
}

fn constants(items: &[Item], var: &[char], found: &mut BTreeSet<i128>) -> R<()> {
    for item in items {
        match item {
            Item::If(cond, then, other, text) => {
                let a = atoms(cond, 0)?;
                let single: BTreeSet<Text> = BTreeSet::from([var.to_vec()]);
                match a {
                    Some(a) if !a.is_empty() && atoms_vars(&a) == single => {
                        found.extend(a.iter().map(|t| t.2));
                        constants(then, var, found)?;
                        constants(other.as_deref().unwrap_or(&[]), var, found)?;
                    }
                    _ => {
                        if re(&format!(r"(?<![\w.]){}\b", string(&escape(var)))).search(text, 0).is_some() {
                            return Err(Fail::Bail);
                        }
                    }
                }
            }
            Item::Plain(text) => {
                if changes(var, text) {
                    return Err(Fail::Bail);
                }
            }
        }
    }
    Ok(())
}

fn walk(items: &[Item], value: i128, var: &[char], out: &mut Vec<Text>) -> R<()> {
    for item in items {
        match item {
            Item::Plain(text) => out.push(text.clone()),
            Item::If(cond, then, other, text) => {
                let a = atoms(cond, 0)?;
                let single: BTreeSet<Text> = BTreeSet::from([var.to_vec()]);
                match a {
                    Some(a) if !a.is_empty() && atoms_vars(&a) == single => {
                        if holds(cond, value, 0)? == Some(true) {
                            walk(then, value, var, out)?;
                        } else {
                            walk(other.as_deref().unwrap_or(&[]), value, var, out)?;
                        }
                    }
                    _ => out.push(text.clone()),
                }
            }
        }
    }
    Ok(())
}

fn reindent(text: &[char], indent: &str) -> String {
    let lines: Vec<&[char]> = text.split(|&c| c == '\n').collect();
    if lines.len() == 1 {
        return string(text);
    }
    let lead = |l: &[char]| l.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
    let base = lines[1..].iter().filter(|l| !strip(l).is_empty()).map(|l| lead(l)).min().unwrap_or(0);
    let mut out = string(lines[0]);
    for l in &lines[1..] {
        if !strip(l).is_empty() {
            out += &format!("\n{indent}{}", string(&l[base.min(l.len())..]));
        } else {
            out.push('\n');
        }
    }
    out
}

fn switch(source: &[char], clean: &[char], start: usize, stop: usize) -> R<Vec<String>> {
    let items = match statements(source, clean, start, stop) {
        Ok(i) => i,
        Err(Fail::Bail) => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let inner_fn = || -> R<Option<(Text, std::collections::BTreeMap<i128, Vec<Text>>)>> {
        let Some(Item::If(cond, _, _, _)) = items.first().filter(|_| items.len() == 1) else { return Ok(None) };
        let Some(a) = atoms(cond, 0)? else { return Ok(None) };
        if a.is_empty() || atoms_vars(&a).len() != 1 {
            return Ok(None);
        }
        let var = a[0].0.clone();
        let mut found = BTreeSet::new();
        constants(&items, &var, &mut found)?;
        if found.len() < 2 || found.iter().max().unwrap() - found.iter().min().unwrap() > SPAN {
            return Ok(None);
        }
        let mut paths = std::collections::BTreeMap::new();
        for value in found.iter().min().unwrap() - 1..found.iter().max().unwrap() + 2 {
            let mut out = vec![];
            walk(&items, value, &var, &mut out)?;
            paths.insert(value, out);
        }
        Ok(Some((var, paths)))
    };
    let (var, paths) = match inner_fn() {
        Ok(Some(x)) => x,
        Ok(None) | Err(Fail::Bail) => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let (low, high) = (*paths.keys().next().unwrap(), *paths.keys().last().unwrap());
    if paths[&low] != paths[&high] {
        return Ok(vec![]);
    }
    let default = paths[&low].clone();
    let cases: Vec<i128> = paths.keys().filter(|&&v| v != low && v != high && paths[&v] != default).cloned().collect();
    if cases.is_empty() {
        return Ok(vec![]);
    }
    let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent: String = source[line..start].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
    let inner = format!("{indent}    ");
    let arm = |stmts: &[Text]| -> String {
        let mut s: String = stmts.iter().map(|t| format!("{inner}    {}\n", reindent(t, &format!("{inner}    ")))).collect();
        s += &format!("{inner}    break;\n");
        s
    };
    let mut groups: Vec<Vec<i128>> = vec![];
    for &value in &cases {
        match groups.iter_mut().find(|g| paths[&g[0]] == paths[&value]) {
            Some(g) => g.push(value),
            None => groups.push(vec![value]),
        }
    }
    let mut labels = String::new();
    for g in &groups {
        for &v in g {
            let shown = if v.abs() > 9 { if v < 0 { format!("-0x{:x}", -v) } else { format!("0x{v:x}") } } else { v.to_string() };
            labels += &format!("{inner}case {shown}:\n");
        }
        labels += &arm(&paths[&g[0]]);
    }
    let tail = if default.is_empty() { String::new() } else { format!("{inner}default:\n{}", arm(&default)) };
    let head = format!("{indent}switch ({}) {{\n", string(&var));
    let mut out = vec![format!("{head}{labels}{tail}{indent}}}")];
    if !default.is_empty() {
        out.push(format!("{head}{tail}{labels}{indent}}}"));
    }
    Ok(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean.get(sp.0..sp.1.min(clean.len())).and_then(|r| r.iter().position(|&c| c == '{')).map(|p| p + sp.0) else {
        return Ok(vec![]);
    };
    let mut result: Vec<(String, Text)> = vec![];
    let mut covered = 0usize;
    let region = slice(&clean, opening, sp.1);
    for hit in finditer(&re_m(r"^[ \t]*(if\s*\()"), region, 0, region.len()) {
        let start = opening + span(&hit, 1).0;
        if start < covered {
            continue;
        }
        let Some(stop) = statement_end(&clean, start, sp.1) else { continue };
        for text in switch(source, &clean, start, stop).map_err(|_| ())? {
            let lead = start - source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let mut t = source[..start - lead].to_vec();
            t.extend(chars(&text));
            t.extend_from_slice(&source[stop..]);
            let item = (FAMILY.to_string(), t);
            if !result.contains(&item) {
                result.push(item);
            }
        }
        if !result.is_empty() {
            covered = stop;
        }
    }
    result.truncate(LIMIT);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "statement_tree_switch.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}
