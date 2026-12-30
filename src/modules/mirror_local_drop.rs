//! mirror_local_drop.py: a local that only mirrors another variable, written as that variable.
//! Complete for every argument (no keep-Python domain).
use super::csource::rfind_char;
use super::integer_repair_support::{address_taken, edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, slice_from, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "mirror_local_drop";
const LIMIT: usize = 6;

fn width(t: &[char]) -> Option<u32> {
    match t.iter().collect::<String>().as_str() {
        "u8" => Some(8),
        "u16" => Some(16),
        "u32" | "s32" | "int" => Some(32),
        _ => None,
    }
}

/// An insertion-ordered map with Python dict assignment (`d[k] = v` keeps the first position).
fn put<V>(map: &mut Vec<(Text, V)>, k: Text, v: V) {
    match map.iter_mut().find(|(n, _)| *n == k) {
        Some(e) => e.1 = v,
        None => map.push((k, v)),
    }
}

fn get<'a, V>(map: &'a [(Text, V)], k: &[char]) -> Option<&'a V> {
    map.iter().find(|(n, _)| n == k).map(|e| &e.1)
}

fn decl_regex() -> crate::pyre::Regex {
    re(&format!(r"(?<=[;{{}}])[ \t]*\n?[ \t]*(u8|u16|u32|s32|int)[ \t]+({IDENT})[ \t]*;"))
}

type Types = Vec<(Text, Text)>;
type Locals = Vec<(Text, (usize, usize, Text))>;

fn types_of(part: &View, name: &[char]) -> (Types, Locals) {
    let head = slice(&part.clean, 0, part.opening);
    let start = (0..head.len()).rev().find(|&i| head[i..].starts_with(name)).map_or(head.len().saturating_sub(1), |i| i);
    let start = if name.is_empty() { head.len() } else { start };
    let mut found: Types = vec![];
    let hp = re(&format!(r"[(,]\s*(u8|u16|u32|s32|int)\s+({IDENT})\s*(?=[,)])"));
    let tail = slice_from(head, start);
    for hit in hp.find_all(tail) {
        put(&mut found, group(tail, &hit, 2).to_vec(), group(tail, &hit, 1).to_vec());
    }
    let mut locals: Locals = vec![];
    for hit in finditer(&decl_regex(), &part.clean, part.opening, part.end) {
        put(&mut locals, group(&part.clean, &hit, 2).to_vec(), (hit[0].unwrap(), hit[1].unwrap(), group(&part.clean, &hit, 1).to_vec()));
    }
    for (k, v) in &locals {
        put(&mut found, k.clone(), v.2.clone());
    }
    (found, locals)
}

/// Whether `region` takes the address of a stack slot below `name`'s: indexing or a callee reads on upward through it
/// (`&(&sp11C)[i]`, `sp20 = a; sp24 = b; f(&sp20);`), so a value nobody names again is still read.
pub(super) fn reached_by_address(region: &[char], name: &[char]) -> bool {
    let slot = |n: &[char]| {
        let n: String = n.iter().collect();
        n.strip_prefix("sp").and_then(|h| usize::from_str_radix(h, 16).ok())
    };
    let Some(at) = slot(name) else { return false };
    re(r"(?&)\s*(sp[0-9A-Fa-f]+)\b").find_all(region).iter().any(|m| slot(group(region, m, 1)).is_some_and(|below| below <= at && at - below <= 0x40))
}

/// Whether `name` is a parameter or local of the function that no callee or pointer can reach: its address is never
/// taken, an array only ever indexed, and no lower stack slot's address or bare array reaches up to it. A store to it
/// may then cross a call.
pub(super) fn unseen_local(part: &View, name: &[char]) -> bool {
    let word: String = escape(name).iter().collect();
    let clean = &part.clean;
    let head = slice(clean, 0, part.opening);
    let open = head.iter().rposition(|&c| c == '(').unwrap_or(0);
    let body = slice(clean, part.opening, part.end);
    let declaration = |name: &str| {
        re(&format!(r"[;{{]\s*(?!(?:return|goto|else|case|static|extern|volatile)\b)(?:(?:unsigned|signed|struct|union)\s+)*[A-Za-z_]\w*(?:\s+|\s*\*[\s*]*){name}\s*(\[[^\]]*\])?\s*;"))
    };
    let found = declaration(&word).search(body, 0);
    let parameter = re(&format!(r"\b{word}\s*[,)]")).search(&head[open..], 0).is_some();
    if found.is_none() && !parameter || address_taken(body, name) || reached_by_address(body, name) {
        return false;
    }
    // an array named without its index is a pointer to all of it
    let bare = |name: &str| re(&format!(r"(?<![\w.>]){name}\b(?!\s*\[)")).find_all(body).len() > 0;
    if found.as_ref().is_some_and(|m| m[2].is_some()) && bare(&word) {
        return false;
    }
    let slot = |n: &str| n.strip_prefix("sp").and_then(|h| usize::from_str_radix(h, 16).ok());
    let text: String = name.iter().collect();
    let Some(at) = slot(&text) else { return true };
    re(r"\b(sp[0-9A-Fa-f]+)\s*\[[^\]]*\]\s*;").find_all(body).iter().all(|m| {
        let lower: String = group(body, m, 1).iter().collect();
        !slot(&lower).is_some_and(|below| below < at && at - below <= 0x40) || re(&format!(r"(?<![\w.>]){lower}\b(?!\s*\[)")).find_all(body).is_empty()
    })
}

/// Whether `value` reads only constants and locals `unseen_local` accepts: no memory, no call.
pub(super) fn unseen_value(part: &View, value: &[char]) -> bool {
    // a private array's element at a constant index is such a local too
    let text: String = value.iter().collect();
    let mut rest: Vec<char> = text.trim().trim_end_matches(';').chars().collect();
    let mut names: Vec<Vec<char>> = vec![];
    while let Some(m) = re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\[\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\]").search(&rest, 0) {
        names.push(group(&rest, &m, 1).to_vec());
        rest.splice(m[0].unwrap()..m[1].unwrap(), ['0']);
    }
    let casts = re(r"\(\s*(?:(?:unsigned|signed)\s+)?(?:s8|u8|s16|u16|s32|u32|f32|f64|int|char|short|float|double)\s*\)");
    while let Some(m) = casts.search(&rest, 0) {
        rest.drain(m[0].unwrap()..m[1].unwrap());
    }
    // a `*` with nothing to multiply reads through a pointer
    if re(r"->|\[|\]|[A-Za-z_]\w*\s*\(|\.\s*[A-Za-z_]|(?:^|[(+\-*/%&|^<>=!~?:,])\s*[*&](?![&=])|\+\+|--|=(?!=)").search(&rest, 0).is_some() {
        return false;
    }
    names.extend(re(r"(?<![\w.])[A-Za-z_]\w*").find_all(&rest).iter().map(|m| rest[m[0].unwrap()..m[1].unwrap()].to_vec()));
    names.iter().all(|n| unseen_local(part, n))
}

fn drop_local(source: &[char], part: &View, mirror: &[char], declaration: (usize, usize), types: &Types) -> Option<Text> {
    let body = &part.clean;
    let (opening, end) = (part.opening, part.end);
    let word: String = escape(mirror).iter().collect();
    let region = slice(body, opening, end);
    if !re(&format!(r"\b{word}\b")).find_all(slice(body, opening, declaration.0)).is_empty() {
        return None;
    }
    let bad = format!(r"(?&)\s*{word}\b|(?:\+\+|--)\s*{word}\b|\b{word}\s*(?:\+\+|--)|\b{word}\s*(?:[-+*/%&|^]|<<|>>)=|(?:\.|->)\s*{word}\b");
    if re(&bad).search(region, 0).is_some() || reached_by_address(region, mirror) {
        return None;
    }
    let writes = finditer(&re(&format!(r"(?<![.>\w]){word}\s*=(?!=)\s*([^;{{}}]+);")), region, 0, region.len());
    if writes.is_empty() || re(&format!(r"(?<![.>\w]){word}\s*=(?!=)")).find_all(region).len() != writes.len() {
        return None;
    }
    let mut sources: Vec<Text> = vec![];
    let mut spans: Vec<(usize, usize)> = vec![];
    let vp = cs(&format!(r"\s*(?:\(\s*u16\s*\)\s*({IDENT})|({IDENT})(\s*&\s*0xFFFF)?)\s*"));
    for hit in &writes {
        let value = group(region, hit, 1);
        let v = fullmatch(&[&vp], 0, value)?;
        let cast = v.get(2).copied().flatten().is_some();
        let origin = if cast { group(value, &v, 1) } else { group(value, &v, 2) }.to_vec();
        let mask = v.get(6).copied().flatten().is_some();
        if (cast || mask) && get(types, &origin).map(|t| t.iter().collect::<String>()) != Some("u16".to_string()) {
            return None;
        }
        if !sources.contains(&origin) {
            sources.push(origin);
        }
        let at = opening + hit[0].unwrap();
        if let Some(&c) = rstrip(slice(body, 0, at)).last() {
            if !";{}".contains(c) {
                return None;
            }
        }
        spans.push((at, opening + hit[1].unwrap()));
    }
    if sources.len() != 1 {
        return None;
    }
    let origin = sources.pop().unwrap();
    let narrow = get(types, &origin).and_then(|t| width(t));
    let wide = width(get(types, mirror)?)?;
    if origin == mirror || narrow.is_none() || !(get(types, &origin) == get(types, mirror) || narrow.unwrap() < wide) {
        return None;
    }
    let other: String = escape(&origin).iter().collect();
    let bad2 = format!(r"(?&)\s*{other}\b|(?:\+\+|--)\s*{other}\b|\b{other}\s*(?:\+\+|--)|\b{other}\s*(?:[-+*/%&|^]|<<|>>)=");
    if re(&bad2).search(region, 0).is_some() {
        return None;
    }
    for hit in finditer(&re(&format!(r"(?<![.>\w]){other}\s*=(?!=)[^;{{}}]*;")), region, 0, region.len()) {
        let following = slice(body, opening + hit[1].unwrap(), end);
        let gap = following.iter().take_while(|&&c| py_isspace(c)).count();
        if !spans.iter().any(|&(s, _)| s == opening + hit[1].unwrap() + gap) {
            return None;
        }
    }
    let mut edits: Vec<Edit> = vec![];
    let mut all = spans.clone();
    all.push(declaration);
    for (mut start, stop) in all {
        let line = rfind_char(source, '\n', start);
        if line >= 0 && slice(source, line as usize + 1, start).iter().all(|&c| py_isspace(c)) {
            start = line as usize;
        }
        edits.push((start, stop, vec![]));
    }
    for hit in finditer(&re(&format!(r"(?<![.>\w]){word}\b")), region, 0, region.len()) {
        let at = opening + hit[0].unwrap();
        if !edits.iter().any(|(s, e, _)| *s <= at && at < *e) {
            edits.push((at, at + mirror.len(), origin.clone()));
        }
    }
    Some(edit(source, &edits))
}

fn closing(text: &[char], opening: usize) -> isize {
    let mut depth = 0i64;
    for at in opening..text.len() {
        if text[at] == '{' {
            depth += 1;
        } else if text[at] == '}' {
            depth -= 1;
            if depth == 0 {
                return at as isize;
            }
        }
    }
    -1
}

fn guarded_loops(source: &[char], name: &[char]) -> Text {
    let mut changed = source.to_vec();
    let head = re(r"\bif\s*\(([^{};]+)\)\s*\{\s*do\s*(?=\{)");
    let tail_re = re(r"\s*while\s*\(([^{};]+)\)\s*;\s*\}");
    for _ in 0..LIMIT {
        let Some(part) = view(&changed, name) else { break };
        let clean = part.clean.clone();
        let mut applied = false;
        for hit in head.find_all(&clean) {
            let inner = hit[1].unwrap();
            let close = closing(&clean, inner);
            let tail = tail_re.match_at(&clean, (close + 1) as usize);
            if close < 0 || tail.is_none() {
                continue;
            }
            let tail = tail.unwrap();
            let first = slice(&changed, hit[2].unwrap(), hit[3].unwrap()).to_vec();
            let second = slice(&changed, tail[2].unwrap(), tail[3].unwrap()).to_vec();
            let squeeze = |t: &[char]| -> Text { t.iter().copied().filter(|&c| !py_isspace(c)).collect() };
            if squeeze(&first) != squeeze(&second) {
                continue;
            }
            let mut next = slice(&changed, 0, hit[0].unwrap()).to_vec();
            next.extend(cs("while ("));
            next.extend(first);
            next.extend(cs(") "));
            next.extend_from_slice(slice(&changed, inner, close as usize + 1));
            next.extend_from_slice(slice_from(&changed, tail[1].unwrap()));
            changed = next;
            applied = true;
            break;
        }
        if !applied {
            break;
        }
    }
    changed
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (types, locals) = types_of(&part, name);
    let mut out: Vec<Text> = vec![];
    for (mirror, (ds, de, _)) in locals.iter().take(40) {
        let Some(text) = drop_local(source, &part, mirror, (*ds, *de), &types) else { continue };
        if text.is_empty() {
            continue;
        }
        out.push(text.clone());
        let looped = guarded_loops(&text, name);
        if looped != text {
            out.insert(0, looped);
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mirror_local_drop.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => Some("ni".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_read_through_a_lower_address_is_no_mirror() {
        let src = "void f(s32 a) {\n    s32 sp24;\n    s32 sp20;\n    sp24 = a;\n    g(&sp20, sp24);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
        assert!(!variants(&cs(&src.replace("g(&sp20, sp24)", "g(sp24)")), &cs("f")).is_empty());
    }
    #[test]
    fn a_local_is_unseen_only_when_nothing_points_at_it() {
        let seen = |body: &str, name: &str| {
            let src = cs(&format!("void f(s32 a) {{\n{body}}}\n"));
            unseen_local(&view(&src, &cs("f")).unwrap(), &cs(name))
        };
        assert!(seen("    s32 v;\n    v = a;\n    g();\n", "v"));
        assert!(seen("    s32 sp4C[2];\n    sp4C[0] = 1;\n    g(sp4C[0]);\n", "sp4C"));
        for (body, name) in [("    s32 v;\n    g(&v);\n", "v"), ("    s32 sp4C[2];\n    g(sp4C);\n", "sp4C"), ("    s32 sp20;\n    s32 sp24;\n    g(&sp20);\n", "sp24"),
            ("    s32 sp20[4];\n    s32 sp30;\n    g(sp20);\n", "sp30"), ("    static s32 v;\n    v = 1;\n", "v"), ("    D_1 = 1;\n", "D_1")] {
            assert!(!seen(body, name), "{body}");
        }
    }
}
