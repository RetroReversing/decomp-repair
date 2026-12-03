//! embedded_if_tree_switch.py: an `if` tree over one variable inside a function, read back as the `switch` it came from.
//! `variants` answers `None` (`ni`) where Python raises: a tested constant `int(text, 0)` rejects (or beyond 2^100) and
//! trees nested deeper than 200 `if`s.
use super::csource::{blank, find, strip, sub_with};
use super::escape;
use super::if_tree_switch_repairs::{number, reindent, test, walk, Fail, Item, R};
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice, span};
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "embedded_if_tree_switch";
const LIMIT: usize = 12;
const MAX_CASE_VALUES: i128 = 8;
const IDENT: &str = r"[A-Za-z_]\w*";

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn ws(c: char) -> bool {
    c == ' ' || c == '\t' || c == '\n'
}

fn tail(clean: &[char], a: usize, end: usize) -> &[char] {
    slice(clean, a, end)
}

/// `_block(source, clean, start, end)`.
fn block(source: &[char], clean: &[char], start: usize, end: usize, depth: usize) -> R<Vec<Item>> {
    if depth > 200 {
        return Err(Fail::Ni);
    }
    let mut items = vec![];
    let mut i = start;
    while i < end {
        while i < end && ws(clean[i]) {
            i += 1;
        }
        if i >= end {
            break;
        }
        if re(r"if\s*\(").match_at(tail(clean, i, end), 0).is_some() {
            let (item, next) = if_item(source, clean, i, end, depth + 1)?;
            items.push(item);
            i = next;
            continue;
        }
        let pat = format!(r"(?:for|while|do|switch|goto|case|default)\b|{IDENT}\s*:(?!:)");
        if re(&pat).match_at(tail(clean, i, end), 0).is_some() || clean[i] == '{' {
            return Err(Fail::Bail);
        }
        let mut stop = i;
        let mut level = 0i64;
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

/// `_if(source, clean, i, end)`: the statement at `i` (an `else if` chain included) and the position after it.
pub fn if_item(source: &[char], clean: &[char], i: usize, end: usize, depth: usize) -> R<(Item, usize)> {
    if depth > 200 {
        return Err(Fail::Ni);
    }
    let head = re(r"if\s*\(").match_at(tail(clean, i, end), 0).unwrap();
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
    let mut after = then_close;
    if re(r"else\b").match_at(tail(clean, j, end), 0).is_some() {
        let mut k = j + 4;
        while k < end && ws(clean[k]) {
            k += 1;
        }
        if clean.get(k) == Some(&'{') {
            let else_close = close(clean, k, '{', '}').ok_or(Fail::Bail)?;
            other = Some(block(source, clean, k + 1, else_close - 1, depth + 1)?);
            after = else_close;
        } else if re(r"if\s*\(").match_at(tail(clean, k, end), 0).is_some() {
            let (nested, a) = if_item(source, clean, k, end, depth + 1)?;
            other = Some(vec![nested]);
            after = a;
        } else {
            return Err(Fail::Bail);
        }
    }
    let then = block(source, clean, then_open + 1, then_close - 1, depth + 1)?;
    Ok((Item::If { cond: clean[cond_open + 1..cond_close - 1].to_vec(), then, other, src: strip(&source[i..after]).to_vec() }, after))
}

fn constant(x: &[char]) -> R<i128> {
    number(x)
}

/// `_boundaries(items, var, found, tests)`.
fn boundaries(items: &[Item], var: &[char], found: &mut BTreeSet<i128>, tests: &mut Vec<Text>) -> R<()> {
    let name = s(&escape(var));
    let changes = re(&format!(r"\b{name}\b\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)"));
    for item in items {
        match item {
            Item::Plain(text) => {
                if changes.search(text, 0).is_some() {
                    return Err(Fail::Bail);
                }
            }
            Item::If { cond, then, other, .. } => {
                if let Some((v, op, k)) = test(cond) {
                    if v == var {
                        tests.push(cond.clone());
                        let c = constant(&k)?;
                        match s(&op).as_str() {
                            "==" | "!=" => {
                                found.insert(c);
                                found.insert(c + 1);
                            }
                            "<" | ">=" => {
                                found.insert(c);
                            }
                            _ => {
                                found.insert(c + 1);
                            }
                        }
                    }
                }
                boundaries(then, var, found, tests)?;
                boundaries(other.as_deref().unwrap_or(&[]), var, found, tests)?;
            }
        }
    }
    Ok(())
}

/// `_uncast(items, narrow)`.
fn uncast(items: &[Item], narrow: &BTreeSet<Text>) -> Vec<Item> {
    let rx = re(&format!(r"\s*\(\s*s32\s*\)\s*({IDENT})\s*(?=[=!<>])"));
    items
        .iter()
        .map(|item| match item {
            Item::Plain(_) => item.clone(),
            Item::If { cond, then, other, src } => {
                let condition = match rx.match_at(cond, 0) {
                    Some(m) if narrow.contains(group(cond, &m, 1)) => cond[span(&m, 1).0..].to_vec(),
                    _ => cond.clone(),
                };
                Item::If { cond: condition, then: uncast(then, narrow), other: other.as_ref().map(|o| uncast(o, narrow)), src: src.clone() }
            }
        })
        .collect()
}

type Interval = (i128, i128, Vec<Text>);

/// `_tree_switch(source, clean, start)`: (end, variable, intervals, default); outer `Err(Ni)` where Python raises.
fn tree_switch(source: &[char], clean: &[char], start: usize) -> R<Option<(usize, Text, Vec<Interval>, Vec<Text>)>> {
    let (item, end) = match if_item(source, clean, start, clean.len(), 0) {
        Ok(x) => x,
        Err(Fail::Bail) => return Ok(None),
        Err(Fail::Ni) => return Err(Fail::Ni),
    };
    let narrow: BTreeSet<Text> = re(&format!(r"\b(?:u8|s8|u16|s16|s32)[ \t]+({IDENT})\b")).find_all(clean).iter().map(|m| group(clean, m, 1).to_vec()).collect();
    let item = uncast(&[item], &narrow).remove(0);
    let Item::If { cond, .. } = &item else { return Ok(None) };
    let Some((var, _, _)) = test(cond) else { return Ok(None) };
    let mut found = BTreeSet::new();
    let mut tests = vec![];
    let mut paths: Vec<Vec<Text>> = vec![];
    let mut starts: Vec<i128> = vec![];
    match boundaries(std::slice::from_ref(&item), &var, &mut found, &mut tests) {
        Ok(()) => {}
        Err(Fail::Bail) => return Ok(None),
        Err(Fail::Ni) => return Err(Fail::Ni),
    }
    if tests.len() < 2 {
        return Ok(None);
    }
    starts.push(*found.iter().next().unwrap() - 1);
    starts.extend(found.iter().copied());
    for &value in &starts {
        let mut out = vec![];
        match walk(std::slice::from_ref(&item), value, &var, &mut out) {
            Ok(true) => return Ok(None),
            Ok(false) => {}
            Err(Fail::Bail) => return Ok(None),
            Err(Fail::Ni) => return Err(Fail::Ni),
        }
        paths.push(out);
    }
    let default = paths[0].clone();
    if *paths.last().unwrap() != default {
        return Ok(None);
    }
    let mut intervals = vec![];
    for (index, &value) in starts.iter().enumerate() {
        if paths[index] == default {
            continue;
        }
        let last = starts[index + 1] - 1;
        if last - value + 1 > MAX_CASE_VALUES {
            return Ok(None);
        }
        intervals.push((value, last, paths[index].clone()));
    }
    if intervals.is_empty() {
        return Ok(None);
    }
    Ok(Some((end, var, intervals, default)))
}

fn arm(statements: &[Text], inner: &[char]) -> Text {
    let mut out = vec![];
    let deeper: Text = inner.iter().copied().chain(t("    ")).collect();
    for st in statements {
        out.extend_from_slice(&deeper);
        out.extend(reindent(st, &deeper));
        out.push('\n');
    }
    out.extend_from_slice(inner);
    out.extend(t("    break;\n"));
    out
}

fn hex(value: i128) -> String {
    if value < 0 { format!("-0x{:x}", -value) } else { format!("0x{value:x}") }
}

/// `_unguarded(source, name)`.
fn unguarded(source: &[char], name: &[char]) -> R<Option<Text>> {
    let Some(sp) = find(source, name) else { return Ok(None) };
    let clean = blank(source);
    let Some(opening) = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0) else { return Ok(None) };
    let void = re(&format!(r"\bvoid[ \t\n]+{}\s*\(", s(&escape(name))));
    if void.search(&clean[sp.0..opening], 0).is_none() {
        return Ok(None);
    }
    let guard_re = re(&format!(r"\bif\s*\(\s*(?:\(s32\)\s*)?({IDENT})\s*!=\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))[uUlL]*\s*\)\s*\{{\s*return\s*;\s*\}}"));
    let mut out = source.to_vec();
    let mut changed = false;
    for _ in 0..MAX_CASE_VALUES {
        let clean = blank(&out);
        let Some(f) = find(&out, name) else { return Ok(None) };
        let Some(opening) = clean[f.0.min(clean.len())..].iter().position(|&c| c == '{').map(|p| p + f.0) else { break };
        let end = close(&clean, opening, '{', '}');
        let guard = match end {
            Some(e) => guard_re.search(&clean[..e.min(clean.len())], opening),
            None => None,
        };
        let Some(guard) = guard else { break };
        let end = end.unwrap();
        let gs = guard[0].unwrap();
        let (mut depth, mut start) = (0i64, gs);
        while start > opening {
            start -= 1;
            if clean[start] == '}' {
                depth += 1;
            } else if clean[start] == '{' {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
        }
        let stop = close(&clean, start, '{', '}');
        let prefix = slice(&clean, start + 1, gs);
        let prefix_ok = fullmatch(&[&cs(&format!(r"(?:\s*{IDENT}\s*=(?!=)[^;{{}}()]*;)*\s*"))], 0, prefix).is_some();
        let Some(stop) = stop else { return Ok(None) };
        if start <= opening || !prefix_ok {
            return Ok(None);
        }
        let Some(outer) = re(r"\bif\s*\(").search(&clean[opening..start], 0) else { return Ok(None) };
        let tree_end = match if_item(&out, &clean, opening + outer[0].unwrap(), end, 0) {
            Ok((_, e)) => Some(e),
            Err(Fail::Bail) => None,
            Err(Fail::Ni) => return Err(Fail::Ni),
        };
        if let Some(te) = tree_end {
            if !strip(slice(&clean, te, end.saturating_sub(1))).is_empty() {
                return Ok(None);
            }
        }
        let rest = slice(&out, guard[1].unwrap(), stop - 1);
        let mut next = out[..start + 1].to_vec();
        next.push(' ');
        next.extend(t("if ("));
        next.extend_from_slice(group(&clean, &guard, 1));
        next.extend(t(" == "));
        next.extend_from_slice(group(&clean, &guard, 2));
        next.extend(t(") {"));
        next.extend_from_slice(&out[start + 1..gs]);
        next.extend_from_slice(rstrip(rest));
        next.extend(t(" } "));
        next.extend_from_slice(&out[stop - 1..]);
        out = next;
        changed = true;
    }
    if !changed {
        return Ok(None);
    }
    let cast = re(&format!(r"(\bif\s*\(\s*)\(s32\)\s*(?={IDENT}\s*(?:==|!=|<=|>=|<|>))"));
    Ok(Some(sub_with(&cast, &out, |x, m| group(x, m, 1).to_vec())))
}

fn variants_inner(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0) else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(vec![]) };
    let mut forward: Vec<(String, Text)> = vec![];
    let mut backward: Vec<(String, Text)> = vec![];
    let mut covered = 0;
    let region = &clean[opening..end.min(clean.len())];
    for hit in finditer(&re(r"\bif\s*\("), region, 0, region.len()) {
        let start = opening + hit[0].unwrap();
        if start < covered {
            continue;
        }
        let before = rstrip(slice(&clean, opening + 1, start));
        match before.last() {
            Some(c) if ";{}".contains(*c) => {}
            _ => continue,
        }
        let Some((stop, var, intervals, default)) = tree_switch(source, &clean, start)? else { continue };
        covered = stop;
        let ls = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = source[ls..start].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let inner: Text = indent.iter().copied().chain(t("    ")).collect();
        for pass in 0..2 {
            let order: Vec<&Interval> = if pass == 0 { intervals.iter().collect() } else { intervals.iter().rev().collect() };
            let mut groups: Vec<(Vec<Text>, Vec<(i128, i128)>)> = vec![];
            for (first, last, path) in order {
                match groups.iter_mut().find(|g| g.0 == *path) {
                    Some(g) => g.1.push((*first, *last)),
                    None => groups.push((path.clone(), vec![(*first, *last)])),
                }
            }
            let mut text = t("switch (");
            text.extend_from_slice(&var);
            text.extend(t(") {\n"));
            for (path, ranges) in &groups {
                for &(first, last) in ranges {
                    for value in first..=last {
                        text.extend_from_slice(&inner);
                        let label = if value.abs() > 9 { hex(value) } else { value.to_string() };
                        text.extend(t(&format!("case {label}:\n")));
                    }
                }
                text.extend(arm(path, &inner));
            }
            if !default.is_empty() {
                text.extend_from_slice(&inner);
                text.extend(t("default:\n"));
                text.extend(arm(&default, &inner));
            }
            text.extend_from_slice(&indent);
            text.push('}');
            let mut out = source[..start].to_vec();
            out.extend(text);
            out.extend_from_slice(&source[stop.min(source.len())..]);
            if forward.iter().chain(backward.iter()).all(|(_, o)| *o != out) {
                if pass == 0 {
                    forward.push((FAMILY.to_string(), out));
                } else {
                    backward.push((FAMILY.to_string(), out));
                }
            }
        }
        if forward.len() >= LIMIT {
            break;
        }
    }
    let mut all = forward;
    all.extend(backward);
    all.truncate(LIMIT);
    Ok(all)
}

fn variants_wrapped(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let mut result = variants_inner(source, name)?;
    if result.is_empty() {
        if let Some(u) = unguarded(source, name)? {
            if !u.is_empty() {
                result = variants_inner(&u, name)?;
            }
        }
    }
    Ok(result)
}

/// `variants(source, name)`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    variants_wrapped(source, name).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "embedded_if_tree_switch.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, x)| tuple(&[fs(&t(f)), fs(x)])),
        }),
        _ => None,
    }
}
