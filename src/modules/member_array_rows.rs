//! member_array_rows.py: a record table reached through an array member, for gcc 2.7.2's operand order of `BASE + (i * 16)`.
//! Public Python-named functions: `analyze(expr)` and `variants(source, name)`. Python raises `ValueError` for an
//! integer literal `int(text, 0)` refuses (`010`) and `1 << n` for a huge `n` would exhaust memory: those are `Err(())`,
//! answered `ni` by `dispatch`.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, py_int, re, rstrip, slice, span};
use super::escape;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
const FAMILY: &str = "member_array_rows";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|\d+";
const MAX_CHILDREN: usize = 8;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn full(pattern: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!("(?:{pattern})\\Z")).match_at(text, 0)
}

fn width(kind: &str) -> Option<i128> {
    Some(match kind {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" => 4,
        _ => return None,
    })
}

/// `int(text, 0)` for a literal that matched `NUMBER` (surrounding whitespace allowed, as `int` does).
fn int0(text: &[char]) -> Result<i128, ()> {
    let t = strip(text);
    if t.len() > 1 && (t[1] == 'x' || t[1] == 'X') {
        return py_int(&t[2..], 16).ok_or(());
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&d| d != '0') {
        return Err(());
    }
    py_int(t, 10).ok_or(())
}

/// `_strip(text)`: `text` without its outer parentheses and leading integer or byte-pointer casts.
fn strip_outer(text: &[char]) -> Text {
    let cast = re(r"^\(\s*(?:(?:unsigned|signed|const)\s+)*(?:s8|u8|s16|u16|s32|u32|char|short|int|void)\s*\*?\s*\)\s*");
    let mut text = strip(text).to_vec();
    loop {
        if text.first() == Some(&'(') && close(&text, 0, '(', ')') == Some(text.len()) {
            text = strip(&text[1..text.len() - 1]).to_vec();
            continue;
        }
        if let Some(c) = cast.match_at(&text, 0) {
            if text.len() > c[1].unwrap() {
                text = strip(&text[c[1].unwrap()..]).to_vec();
                continue;
            }
        }
        return text;
    }
}

/// `_split(text)`: the top-level `+` terms of `text`, or None.
fn split(text: &[char]) -> Option<Vec<Text>> {
    let (mut parts, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (at, &c) in text.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 && c == '+' {
            parts.push(text[start..at].to_vec());
            start = at + 1;
        } else if depth == 0 && "-/%&|^<>?:=,!".contains(c) {
            if c == '<' && text.get(at + 1) == Some(&'<') {
                continue;
            }
            if c == '<' && at > 0 && text[at - 1] == '<' {
                continue;
            }
            return None;
        }
    }
    parts.push(text[start..].to_vec());
    Some(parts)
}

/// `_leaves(text)`: every additive leaf of an address expression.
fn leaves(text: &[char]) -> Option<Vec<Text>> {
    let text = strip_outer(text);
    let parts = split(&text)?;
    if parts.len() == 1 {
        return Some(vec![text]);
    }
    let mut out = vec![];
    for part in &parts {
        out.extend(leaves(part)?);
    }
    Some(out)
}

/// `analyze(expr)`: (base, index, stride, constant) of `BASE + index * stride + K` in any order. Outer `Err`: Python raises.
pub fn analyze(expr: &[char]) -> Result<Option<(Text, Text, i128, i128)>, ()> {
    let Some(found) = leaves(expr) else { return Ok(None) };
    if found.is_empty() {
        return Ok(None);
    }
    let (mut base, mut index, mut stride): (Option<Text>, Option<Text>, i128) = (None, None, 0);
    let mut constant: i128 = 0;
    for leaf in found {
        let leaf = strip_outer(&leaf);
        if full(NUMBER, &leaf).is_some() {
            constant = constant.checked_add(int0(&leaf)?).ok_or(())?;
            continue;
        }
        let scaled = full(&format!(r"({IDENT})\s*\*\s*({NUMBER})"), &leaf)
            .or_else(|| full(&format!(r"({NUMBER})\s*\*\s*({IDENT})"), &leaf))
            .or_else(|| full(&format!(r"({IDENT})\s*<<\s*({NUMBER})"), &leaf));
        if let Some(m) = scaled {
            let (first, second) = (group(&leaf, &m, 1).to_vec(), group(&leaf, &m, 2).to_vec());
            let (name, size);
            if leaf.windows(2).any(|w| w == ['<', '<']) {
                let shift = int0(&second)?;
                if shift > 120 {
                    return Err(());
                }
                name = first;
                size = 1i128 << shift;
            } else if full(NUMBER, &first).is_some() {
                name = second;
                size = int0(&first)?;
            } else {
                name = first;
                size = int0(&second)?;
            }
            if index.is_some() {
                return Ok(None);
            }
            index = Some(name);
            stride = size;
        } else if full(IDENT, &leaf).is_some() {
            if base.is_some() {
                return Ok(None);
            }
            base = Some(leaf);
        } else {
            return Ok(None);
        }
    }
    let (Some(base), Some(index)) = (base, index) else { return Ok(None) };
    if index == base || stride < 2 {
        return Ok(None);
    }
    Ok(Some((base, index, stride, constant)))
}

/// One access: (start, end, kind, base, index, stride, offset).
type Access = (usize, usize, String, Text, Text, i128, i128);

fn accesses(source: &[char], clean: &[char], start: usize, end: usize) -> Result<Vec<Access>, ()> {
    let mut found = vec![];
    let mut taken = 0usize;
    let pattern = re(r"M2C_FIELD\s*\(|\*\s*\(\s*(?:(?:unsigned|signed)\s+)?\w+\s*\*\s*\)\s*\(");
    let kind_re = r"\s*((?:(?:unsigned|signed)\s+)?\w+)\s*\*\s*";
    let cast_re = re(r"\*\s*\(\s*((?:(?:unsigned|signed)\s+)?\w+)\s*\*");
    for m in finditer(&pattern, clean, start, end) {
        let (ms, me) = span(&m, 0);
        if ms < taken {
            continue;
        }
        let opening = me - 1;
        let stop = match close(clean, opening, '(', ')') {
            Some(s) if s != 0 => s,
            _ => continue,
        };
        let inner = slice(source, opening + 1, stop - 1);
        let (mut kind, expr, extra): (Text, Text, i128);
        if clean[ms..].starts_with(&chars("M2C_FIELD")) {
            let (mut depth, mut cuts) = (0i64, vec![]);
            for (at, &c) in inner.iter().enumerate() {
                depth += "([{".contains(c) as i64;
                depth -= ")]}".contains(c) as i64;
                if c == ',' && depth == 0 {
                    cuts.push(at);
                }
            }
            if cuts.len() != 2 {
                continue;
            }
            let (e, k, x) = (&inner[..cuts[0]], &inner[cuts[0] + 1..cuts[1]], &inner[cuts[1] + 1..]);
            let Some(km) = full(kind_re, k) else { continue };
            if full(&format!(r"\s*(?:{NUMBER})\s*"), x).is_none() {
                continue;
            }
            kind = group(k, &km, 1).to_vec();
            extra = int0(x)?;
            expr = e.to_vec();
        } else {
            let text = &clean[ms..me];
            let c = cast_re.match_at(text, 0).ok_or(())?;
            kind = group(text, &c, 1).to_vec();
            expr = inner.to_vec();
            extra = 0;
        }
        let info = analyze(&expr)?;
        // `re.sub(r'^(?:unsigned|signed)\s+', 'u' or 's', kind)`
        if let Some(p) = re(r"^(?:unsigned|signed)\s+").match_at(&kind, 0) {
            let lead = if kind.starts_with(&['u', 'n']) { 'u' } else { 's' };
            let mut t = vec![lead];
            t.extend_from_slice(&kind[p[1].unwrap()..]);
            kind = t;
        }
        let squeezed: String = kind.iter().filter(|&&c| c != ' ').collect();
        let kind_s = match squeezed.as_str() {
            "unsignedchar" => "u8".to_string(),
            "signedchar" => "s8".to_string(),
            _ => string(&kind),
        };
        let Some((base, index, stride, constant)) = info else { continue };
        if width(&kind_s).is_none() {
            continue;
        }
        found.push((ms, stop, kind_s, base, index, stride, constant + extra));
        taken = stop;
    }
    Ok(found)
}

fn field(offset: i128, kinds: &BTreeSet<String>) -> String {
    format!("{}{:x}", if kinds.len() == 1 { 'm' } else { 'u' }, offset)
}

fn declaration(name: &str, start: i128, stride: i128, members: &BTreeMap<i128, BTreeSet<String>>) -> String {
    let (mut lines, mut at): (Vec<String>, i128) = (vec![], 0);
    for (&offset, kinds) in members {
        let w = kinds.iter().map(|k| width(k).unwrap()).max().unwrap();
        if offset > at {
            lines.push(format!("char p{at:x}[{:#x}];", offset - at));
        }
        if kinds.len() == 1 {
            lines.push(format!("{} {};", kinds.iter().next().unwrap(), field(offset, kinds)));
        } else {
            let body: Vec<String> = kinds.iter().map(|k| format!("{k} {k};")).collect();
            lines.push(format!("union {{ {} }} {};", body.join(" "), field(offset, kinds)));
        }
        at = offset + w;
    }
    if at < stride {
        lines.push(format!("char p{at:x}[{:#x}];", stride - at));
    }
    let pad = if start != 0 { format!("char pad[{start:#x}]; ") } else { String::new() };
    format!("struct {name} {{ {pad}struct {{ {} }} e[1]; }};\n", lines.join(" "))
}

type Key = (Text, Text, i128);
type Group = (i128, BTreeMap<i128, BTreeSet<String>>, Vec<Access>);

fn groups(found: &[Access]) -> Vec<(Key, Group)> {
    let mut grouped: Vec<(Key, Vec<Access>)> = vec![];
    for item in found {
        let key: Key = (item.3.clone(), item.4.clone(), item.5);
        match grouped.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push(item.clone()),
            None => grouped.push((key, vec![item.clone()])),
        }
    }
    let mut out = vec![];
    for (key, items) in grouped {
        let stride = key.2;
        let start = items.iter().map(|i| i.6).min().unwrap().div_euclid(stride) * stride;
        let fits: Vec<Access> = items
            .iter()
            .filter(|i| {
                let w = width(&i.2).unwrap();
                0 <= i.6 - start && i.6 - start + w <= stride && (i.6 - start) % w == 0
            })
            .cloned()
            .collect();
        if fits.is_empty() {
            continue;
        }
        let align = fits.iter().map(|i| width(&i.2).unwrap()).max().unwrap();
        if start % align != 0 || stride % align != 0 {
            continue;
        }
        let mut members: BTreeMap<i128, BTreeSet<String>> = BTreeMap::new();
        for i in &fits {
            members.entry(i.6 - start).or_default().insert(i.2.clone());
        }
        out.push((key, (start, members, fits)));
    }
    out
}

/// A `__rows_` record longer than the step a byte cursor takes through the same table in this function, its trailing
/// pad cut to that step: the draft read the stride from a cursor's step in words (a saved search walked 0x40 bytes a pass
/// where the target steps 0x10, and the loop beside it, `var_s4 += 0x10` on a `char *`, still said so).
fn narrowed(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Text> {
    let record = re(&format!(
        r"struct\s+__rows_({IDENT})_[0-9a-f]+\s*\{{[^\n]*?(char\s+p([0-9a-f]+)\[(0x[0-9a-f]+)\];\s*)\}}\s*e\[1\];\s*\}};"
    ));
    let body = slice(clean, opening, end);
    for m in record.find_all(clean) {
        let base = string(group(clean, &m, 1));
        let (from, size) = (py_int(group(clean, &m, 3), 16)?, int0(group(clean, &m, 4)).ok()?);
        let set = re(&format!(r"\b({IDENT})\s*=\s*(?:\(\s*(?:char|s8|u8)\s*\*\s*\)\s*)?{base}\s*;"));
        for cursor in set.find_all(body) {
            let name = string(group(body, &cursor, 1));
            if re(&format!(r"\b(?:char|s8|u8)\s*\*\s*{name}\s*;")).search(body, 0).is_none() {
                continue;
            }
            let step = re(&format!(r"\b{name}\s*\+=\s*({NUMBER})\s*;"));
            let steps: Vec<i128> = step.find_all(body).iter().filter_map(|s| int0(group(body, s, 1)).ok()).collect();
            let Some(&stride) = steps.first() else { continue };
            // the members must still fit, and be aligned in every element
            if stride < from || stride >= from + size || stride % 4 != 0 || steps.iter().any(|&s| s != stride) {
                continue;
            }
            let (start, stop) = span(&m, 2);
            let pad = if stride > from { format!("char p{from:x}[{:#x}]; ", stride - from) } else { String::new() };
            let mut out = source[..start].to_vec();
            out.extend(chars(&pad));
            out.extend_from_slice(&source[stop..]);
            return Some(out);
        }
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let region = slice(&clean, sp.0, sp.1);
    let Some(definition) = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*{{", string(&escape(name)))).search(region, 0) else { return Ok(vec![]) };
    let opening = sp.0 + definition[1].unwrap() - 1;
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 && !slice(&clean, opening, e).contains(&'#') => e,
        _ => return Ok(vec![]),
    };
    let found = accesses(source, &clean, opening, end)?;
    let grouped = groups(&found);
    let mut names: Vec<(Key, String)> = vec![];
    for (key, _) in &grouped {
        let label = format!("__rows_{}_{:x}", string(&key.0), key.2);
        if string(source).contains(&label) {
            continue;
        }
        names.push((key.clone(), label));
    }
    if names.is_empty() {
        return Ok(narrowed(source, &clean, opening, end).into_iter().map(|c| (FAMILY.to_string(), c)).collect());
    }
    let build = |chosen: &[Key]| -> Text {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut declared = String::new();
        for key in chosen {
            let (_, (start, members, fits)) = grouped.iter().find(|(k, _)| k == key).unwrap();
            let label = &names.iter().find(|(k, _)| k == key).unwrap().1;
            declared += &declaration(label, *start, key.2, members);
            for (begin, stop, kind, base, index, _, offset) in fits {
                let kinds = &members[&(offset - start)];
                let mut f = field(offset - start, kinds);
                if kinds.len() > 1 {
                    f += &format!(".{kind}");
                }
                edits.push((*begin, *stop, chars(&format!("(((struct {label} *){})->e[{}].{f})", string(base), string(index)))));
            }
        }
        edits.sort();
        edits.reverse();
        let mut text = source.to_vec();
        for (begin, stop, rep) in &edits {
            let mut t = text[..*begin].to_vec();
            t.extend_from_slice(rep);
            t.extend_from_slice(&text[(*stop).min(text.len())..]);
            text = t;
        }
        let line = source[..sp.0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let mut out = text[..line].to_vec();
        out.extend(chars(&declared));
        out.extend_from_slice(&text[line..]);
        out
    };
    let keys: Vec<Key> = names.iter().map(|(k, _)| k.clone()).collect();
    let mut result = vec![(FAMILY.to_string(), build(&keys))];
    if keys.len() > 1 {
        for key in keys.iter().take(MAX_CHILDREN) {
            result.push((FAMILY.to_string(), build(std::slice::from_ref(key))));
        }
    }
    let _ = rstrip;
    result.extend(narrowed(source, &clean, opening, end).into_iter().map(|c| (FAMILY.to_string(), c)));
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_array_rows.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_longer_than_its_byte_cursors_step_loses_the_pad() {
        let source = "struct __rows_D_40 { struct { char p0[0x8]; s32 m8; char pc[0x34]; } e[1]; };\nvoid f(void) {\n    char *c;\n    c = D;\n    for (i = 0; i < n; i++) {\n        g(((struct __rows_D_40 *)D)->e[i].m8);\n        c += 0x10;\n    }\n}\n";
        let run = |s: &str| variants(&chars(s), &chars("f")).unwrap().iter().map(|(_, t)| string(t)).collect::<Vec<_>>();
        assert_eq!(run(source), vec![source.replace("pc[0x34]", "pc[0x4]")]);
        assert_eq!(run(&source.replace("0x10;", "0xC;")), vec![source.replace("0x10;", "0xC;").replace("char pc[0x34]; ", "")]);
        assert!(run(&source.replace("0x10;", "0x8;")).is_empty());
        assert!(run(&source.replace("char *c;", "s32 *c;")).is_empty());
    }
}
