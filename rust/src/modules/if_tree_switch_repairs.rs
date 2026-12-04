//! if_tree_switch_repairs.py: m2c's nested `if` tree over one variable, written as the `switch` it came from.
//!
//! `None` / `ni` (keep the Python): a constant Python's `int(text, 0)` rejects or that is 2^100 or more (Python raises
//! `ValueError` / has unbounded integers there), and nesting deeper than 200 `if`s (Python's recursion limit).
use super::csource::{blank, find, strip};
use super::escape;
use super::pattern_repairs::{close, close_paren, finditer, group, lstrip, re, re_m, span};
use super::wave6m_util::*;
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

const FAMILY: &str = "if_tree_switch";
const IDENT: &str = r"[A-Za-z_]\w*";
const LIMIT: i128 = 1 << 100;

pub enum Fail {
    Bail,
    Ni,
}
pub type R<T> = Result<T, Fail>;

#[derive(Clone)]
pub enum Item {
    If { cond: Text, then: Vec<Item>, other: Option<Vec<Item>>, src: Text },
    Plain(Text),
}

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn test_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"^\s*({IDENT})\s*(==|!=|<=|>=|<|>)\s*(-?\s*(?:0[xX][0-9a-fA-F]+|\d+))[uUlL]*\s*$")))
}

/// `TEST.match(text)`: (variable, operator, constant text).
pub fn test(text: &[char]) -> Option<(Text, Text, Text)> {
    let m = test_re().match_at(text, 0)?;
    Some((group(text, &m, 1).to_vec(), group(text, &m, 2).to_vec(), group(text, &m, 3).to_vec()))
}

/// `int(text.replace(' ', ''), 0)`.
pub fn number(text: &[char]) -> R<i128> {
    let t: Text = text.iter().copied().filter(|&c| c != ' ').collect();
    if t.iter().any(|c| !c.is_ascii()) {
        return Err(Fail::Ni);
    }
    let (neg, rest) = match t.first() {
        Some('-') => (true, &t[1..]),
        _ => (false, &t[..]),
    };
    let rest: String = rest.iter().collect();
    let hex = rest.len() >= 2 && (rest.starts_with("0x") || rest.starts_with("0X"));
    let digits = if hex { &rest[2..] } else { &rest[..] };
    if digits.is_empty() || !digits.chars().all(|c| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }) {
        return Err(Fail::Ni);
    }
    if !hex && digits.len() > 1 && digits.starts_with('0') && digits.chars().any(|c| c != '0') {
        return Err(Fail::Ni);
    }
    let v = i128::from_str_radix(digits, if hex { 16 } else { 10 }).map_err(|_| Fail::Ni)?;
    if v >= LIMIT {
        return Err(Fail::Ni);
    }
    Ok(if neg { -v } else { v })
}

fn ws(c: char) -> bool {
    c == ' ' || c == '\t' || c == '\n'
}

pub fn statements(source: &[char], clean: &[char], start: usize, end: usize, depth: usize) -> R<Vec<Item>> {
    if depth > 200 {
        return Err(Fail::Ni);
    }
    let mut items = vec![];
    let mut i = start;
    let tail = |a: usize| &clean[a.min(clean.len())..end.min(clean.len()).max(a.min(clean.len()))];
    while i < end {
        while i < end && ws(clean[i]) {
            i += 1;
        }
        if i >= end {
            break;
        }
        if let Some(head) = re(r"if\s*\(").match_at(tail(i), 0) {
            let cond_open = i + head[1].unwrap() - 1;
            let cond_close = close_paren(clean, cond_open).ok_or(Fail::Bail)?;
            let then_open = clean[cond_close.min(clean.len())..].iter().position(|&c| c == '{').map(|p| p + cond_close).ok_or(Fail::Bail)?;
            if !strip(&clean[cond_close..then_open]).is_empty() {
                return Err(Fail::Bail);
            }
            let then_close = close(clean, then_open, '{', '}').ok_or(Fail::Bail)?;
            let mut j = then_close;
            while j < end && ws(clean[j]) {
                j += 1;
            }
            let mut other = None;
            if re(r"else\b").match_at(tail(j), 0).is_some() {
                let mut k = j + 4;
                while k < end && ws(clean[k]) {
                    k += 1;
                }
                if clean.get(k) != Some(&'{') {
                    return Err(Fail::Bail);
                }
                let else_close = close(clean, k, '{', '}').ok_or(Fail::Bail)?;
                other = Some(statements(source, clean, k + 1, else_close - 1, depth + 1)?);
                j = else_close;
            }
            let then = statements(source, clean, then_open + 1, then_close - 1, depth + 1)?;
            items.push(Item::If { cond: clean[cond_open + 1..cond_close - 1].to_vec(), then, other, src: strip(&source[i..j]).to_vec() });
            i = j;
            continue;
        }
        let pat = format!(r"(?:for|while|do|switch|goto|case|default)\b|{IDENT}\s*:(?!:)");
        if re(&pat).match_at(tail(i), 0).is_some() || clean[i] == '{' {
            return Err(Fail::Bail);
        }
        let mut stop = i;
        let mut level: i64 = 0;
        while stop < end {
            let ch = clean[stop];
            level += (ch == '(' || ch == '[') as i64 - (ch == ')' || ch == ']') as i64;
            if ch == '{' || ch == '}' {
                return Err(Fail::Bail);
            }
            if ch == ';' && level == 0 {
                break;
            }
            stop += 1;
        }
        if stop >= end {
            return Err(Fail::Bail);
        }
        items.push(Item::Plain(strip(&source[i..stop + 1]).to_vec()));
        i = stop + 1;
    }
    Ok(items)
}

fn compare(op: &[char], a: i128, b: i128) -> bool {
    match s(op).as_str() {
        "==" => a == b,
        "!=" => a != b,
        "<" => a < b,
        "<=" => a <= b,
        ">" => a > b,
        _ => a >= b,
    }
}

type Path = (Vec<Text>, bool);

/// `_walk(items, value, var, out)`.
pub fn walk(items: &[Item], value: i128, var: &[char], out: &mut Vec<Text>) -> R<bool> {
    for item in items {
        match item {
            Item::Plain(text) => {
                out.push(text.clone());
                if re(r"return\b").match_at(text, 0).is_some() {
                    return Ok(true);
                }
            }
            Item::If { cond, then, other, src } => {
                let t = test(cond).filter(|t| t.0 == var);
                let Some(t) = t else {
                    let name = s(&escape(var));
                    let changes = format!(
                        r"\b{name}\b\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--)|(?<![&\w])&\s*{name}\b"
                    );
                    if re(&changes).search(src, 0).is_some() || re(r"\breturn\b").search(src, 0).is_some() {
                        return Err(Fail::Bail);
                    }
                    out.push(src.clone());
                    continue;
                };
                let k = number(&t.2)?;
                let empty = vec![];
                let branch: &[Item] = if compare(&t.1, value, k) { then } else { other.as_ref().unwrap_or(&empty) };
                if walk(branch, value, var, out)? {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// `_constants(items, var, found)`.
fn constants(items: &[Item], var: &[char], found: &mut BTreeSet<i128>) -> R<()> {
    for item in items {
        match item {
            Item::If { cond, then, other, .. } => {
                let Some(t) = test(cond).filter(|t| t.0 == var) else { continue };
                found.insert(number(&t.2)?);
                constants(then, var, found)?;
                constants(other.as_deref().unwrap_or(&[]), var, found)?;
            }
            Item::Plain(text) => {
                let name = s(&escape(var));
                if re(&format!(r"\b{name}\b\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(text, 0).is_some() {
                    return Err(Fail::Bail);
                }
            }
        }
    }
    Ok(())
}

/// `_reindent(text, indent)`.
pub fn reindent(text: &[char], indent: &[char]) -> Text {
    let lines: Vec<&[char]> = text.split(|&c| c == '\n').collect();
    if lines.len() == 1 {
        return text.to_vec();
    }
    let base = lines[1..].iter().filter(|l| !strip(l).is_empty()).map(|l| l.len() - lstrip(l).len()).min().unwrap_or(0);
    let mut out = lines[0].to_vec();
    for line in &lines[1..] {
        out.push('\n');
        if !strip(line).is_empty() {
            out.extend_from_slice(indent);
            out.extend_from_slice(&line[base.min(line.len())..]);
        }
    }
    out
}

fn variants_inner(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|i| i + sp.0) else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(vec![]) };
    let body = &clean[opening + 1..end - 1];
    let Some(tree_at) = re_m(r"^[ \t]*if\s*\(").search(body, 0) else { return Ok(vec![]) };
    let start = opening + 1 + span(&tree_at, 0).0;
    let items = match statements(source, &clean, start, end - 1, 0) {
        Ok(i) => i,
        Err(Fail::Bail) => return Ok(vec![]),
        Err(Fail::Ni) => return Err(Fail::Ni),
    };
    let Some(Item::If { cond, .. }) = items.first() else { return Ok(vec![]) };
    let Some(first) = test(cond) else { return Ok(vec![]) };
    let var = first.0;
    let computed: R<(Vec<i128>, Vec<i128>, Vec<(i128, Path)>)> = (|| {
        let mut found = BTreeSet::new();
        constants(&items, &var, &mut found)?;
        if !(2..=8).contains(&found.len()) {
            return Ok((vec![], vec![], vec![]));
        }
        let points: Vec<i128> = found.into_iter().collect();
        let mut ranges = vec![points[0] - 1, points[points.len() - 1] + 1];
        for w in points.windows(2) {
            if w[1] - w[0] > 1 {
                ranges.push(w[0] + 1);
            }
        }
        let mut paths = vec![];
        for &value in points.iter().chain(&ranges) {
            let mut out = vec![];
            let ended = walk(&items, value, &var, &mut out)?;
            paths.push((value, (out, ended)));
        }
        Ok((points, ranges, paths))
    })();
    let (points, ranges, paths) = match computed {
        Ok(x) => x,
        Err(Fail::Bail) => return Ok(vec![]),
        Err(Fail::Ni) => return Err(Fail::Ni),
    };
    if points.is_empty() {
        return Ok(vec![]);
    }
    let path_of = |v: i128| -> &Path { &paths.iter().rev().find(|(k, _)| *k == v).unwrap().1 };
    let mut defaults: Vec<&Path> = vec![];
    for &v in &ranges {
        let p = path_of(v);
        if !defaults.contains(&p) {
            defaults.push(p);
        }
    }
    if defaults.len() != 1 {
        return Ok(vec![]);
    }
    let default = defaults[0].clone();
    let cases: Vec<i128> = points.iter().copied().filter(|&v| *path_of(v) != default).collect();
    if cases.is_empty() {
        return Ok(vec![]);
    }
    let indent: Text = source[start..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
    let inner = cat(&[&indent, &chars("    ")]);
    let inner2 = cat(&[&inner, &chars("    ")]);
    let arm = |path: &Path| -> Text {
        let mut text = vec![];
        for st in &path.0 {
            text.extend_from_slice(&inner2);
            text.extend(reindent(st, &inner2));
            text.push('\n');
        }
        if !path.1 {
            text.extend_from_slice(&inner2);
            text.extend(chars("break;\n"));
        }
        text
    };
    let var_s = s(&escape(&var));
    let mut switched: Vec<Text> = vec![var.clone()];
    let slice = &clean[opening..start];
    let assigned = finditer(&re_m(&format!(r"^[ \t]*{var_s}\s*=(?!=)\s*([^;]+);[ \t]*\n")), slice, 0, slice.len());
    let word = re(&format!(r"\b{var_s}\b"));
    if assigned.len() == 1 && word.find_all(&clean[opening..end]).len() as isize - 1 == word.find_all(&clean[start..end]).len() as isize + 1 {
        let (a, b) = span(&assigned[0], 1);
        switched.push(strip(&source[opening + a..opening + b]).to_vec());
    }
    let mut result: Vec<(String, Text)> = vec![];
    for expr in &switched {
        let reversed: Vec<i128> = cases.iter().rev().copied().collect();
        for order in [&cases, &reversed] {
            let mut groups: Vec<Vec<i128>> = vec![];
            for &value in order {
                match groups.iter_mut().find(|g| path_of(g[0]) == path_of(value)) {
                    Some(g) => g.push(value),
                    None => groups.push(vec![value]),
                }
            }
            let mut text = cat(&[&indent, &chars("switch ("), expr, &chars(") {\n")]);
            for g in &groups {
                for &v in g {
                    let label = if v.abs() > 9 { if v < 0 { format!("-0x{:x}", -v) } else { format!("0x{v:x}") } } else { v.to_string() };
                    text.extend_from_slice(&inner);
                    text.extend(chars(&format!("case {label}:\n")));
                }
                text.extend(arm(path_of(g[0])));
            }
            text.extend_from_slice(&indent);
            text.extend(chars("}\n"));
            for st in &default.0 {
                text.extend_from_slice(&indent);
                text.extend(reindent(st, &indent));
                text.push('\n');
            }
            let mut out = cat(&[&source[..start], &text, &source[end - 1..]]);
            if *expr != var {
                let (ds, de) = span(&assigned[0], 0);
                out = cat(&[&out[..opening + ds], &out[opening + de..]]);
                let decl = re_m(&format!(r"^[ \t]*[\w ]+?\s+{var_s}\s*;[ \t]*\n"));
                if let Some(m) = decl.search(&out, 0) {
                    let (a, b) = span(&m, 0);
                    out = cat(&[&out[..a], &out[b..]]);
                }
            }
            if !result.iter().any(|(_, t)| *t == out) {
                result.push((FAMILY.to_string(), out));
            }
        }
    }
    result.truncate(4);
    Ok(result)
}

/// `variants(source, name)`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    variants_inner(source, name).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "if_tree_switch_repairs.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[super::fmt::s(&chars(f)), super::fmt::s(t)]))))
        }
        _ => None,
    }
}
