//! volatile_read_subset_unpin.py: some of a volatile pointer's reads written through a plain cast.
//! `variants(source, name)`; `None` where Python raises (`int(offset, 0)` on a leading-zero decimal), handed back as `ni`.
use super::csource::find;
use super::pattern_repairs::{close, finditer, group, re, re_m};
use super::escape;

type Text = Vec<char>;
const ID: &str = r"[A-Za-z_]\w*";
const FAMILY: &str = "volatile_read_subset_unpin";
const MAX_CHILDREN: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_pointers(text)`: name -> plain cast type for each local pointer declared `volatile`, in order of first declaration.
fn pointers(text: &[char]) -> Vec<(Text, Text)> {
    let decl = re_m(&format!(
        r"^[ \t]*((?:const\s+|volatile\s+)+)?((?:[su](?:8|16|32)|unsigned\s+\w+|char|short|int))\s*((?:const\s+|volatile\s+)*)\*\s*({ID})\s*;"
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&decl, text, 0, text.len()) {
        let quals: Vec<String> = [1, 3]
            .iter()
            .flat_map(|&k| group_opt(text, &hit, k).map(|g| st(g)).unwrap_or_default().split_whitespace().map(String::from).collect::<Vec<_>>())
            .collect();
        if !quals.iter().any(|q| q == "volatile") {
            continue;
        }
        let constant = if quals.iter().any(|q| q == "const") { "const " } else { "" };
        let ty = st(group(text, &hit, 2)).split_whitespace().collect::<Vec<_>>().join(" ");
        let cast: Text = format!("{constant}{ty} *").chars().collect();
        let name = group(text, &hit, 4).to_vec();
        match out.iter_mut().find(|(k, _)| *k == name) {
            Some(e) => e.1 = cast,
            None => out.push((name, cast)),
        }
    }
    out
}

fn group_opt<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> Option<&'a [char]> {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

/// `_statements(text)`: the `{ ... }` bodies as (start, end) of their inner text, sorted.
fn statements(text: &[char]) -> Vec<(usize, usize)> {
    let (mut out, mut stack) = (vec![], vec![]);
    for (pos, &c) in text.iter().enumerate() {
        if c == '{' {
            stack.push(pos);
        } else if c == '}' {
            if let Some(s) = stack.pop() {
                out.push((s + 1, pos));
            }
        }
    }
    out.sort();
    out
}

/// The parity of `int(digits, 0)` for `0[xX]hex+` or `\d+`; `Err`: Python raises (a decimal with a leading zero and a nonzero value).
fn parity(d: &[char]) -> Result<usize, ()> {
    let s = st(d);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return Ok(h.chars().last().and_then(|c| c.to_digit(16)).unwrap_or(0) as usize % 2);
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return Err(());
    }
    Ok(s.chars().last().and_then(|c| c.to_digit(10)).unwrap_or(0) as usize % 2)
}

/// `_offset(index)`: parity (0 or 1) of the constant part of an index.
fn offset_parity(index: &[char]) -> Result<usize, ()> {
    if let Some(t) = re(r"\+\s*(0[xX][0-9a-fA-F]+|\d+)\s*$").search(index, 0) {
        return parity(group(index, &t, 1));
    }
    if super::wave3_m_util::fullmatch(&[&super::cs(r"\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*")], 0, index).is_some() {
        return parity(super::wave3_m_util::strip(index));
    }
    Ok(0)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((s0, s1)) = find(source, name) else { return Some(vec![]) };
    let text = &source[s0..s1.min(source.len())];
    let ptrs = pointers(text);
    if ptrs.is_empty() {
        return Some(vec![]);
    }
    let blocks = statements(text);
    let mut children: Vec<Text> = vec![];
    for (pointer, cast) in &ptrs {
        let p = st(&escape(pointer));
        let mut reads: Vec<(usize, usize)> = vec![];
        for hit in finditer(&re(&format!(r"(?<![\w.>*&]){p}\s*\[")), text, 0, text.len()) {
            let Some(shut) = close(text, hit[1].unwrap() - 1, '[', ']') else { continue };
            let win = &text[shut.min(text.len())..(shut + 12).min(text.len())];
            if re(r"\s*(?:=(?!=)|[-+*/|&^]=|<<=|>>=|\+\+|--)").match_at(win, 0).is_some() {
                continue;
            }
            let off = offset_parity(&text[hit[1].unwrap()..shut - 1]).ok()?;
            reads.push((hit[0].unwrap(), off));
        }
        let mut groups: Vec<((usize, usize), Vec<(usize, usize)>)> = vec![];
        for &(at, off) in &reads {
            let inner = blocks.iter().filter(|b| b.0 <= at && at < b.1).max_by_key(|b| b.0).copied();
            if let Some(inner) = inner {
                match groups.iter_mut().find(|(k, _)| *k == inner) {
                    Some(g) => g.1.push((at, off)),
                    None => groups.push((inner, vec![(at, off)])),
                }
            }
        }
        for (_, group) in &groups {
            let picks: Vec<Vec<usize>> = vec![
                group.iter().map(|g| g.0).collect(),
                group.iter().filter(|g| g.1 == 1).map(|g| g.0).collect(),
                group.iter().filter(|g| g.1 == 0).map(|g| g.0).collect(),
                vec![group[0].0],
            ];
            let mut seen: Vec<&Vec<usize>> = vec![];
            for pick in &picks {
                if pick.is_empty() || seen.contains(&pick) {
                    continue;
                }
                seen.push(pick);
                let mut child = text.to_vec();
                let mut sorted = pick.clone();
                sorted.sort();
                sorted.reverse();
                for at in sorted {
                    let mut t = child[..at].to_vec();
                    t.extend("((".chars());
                    t.extend_from_slice(cast);
                    t.extend(") ".chars());
                    t.extend_from_slice(pointer);
                    t.push(')');
                    t.extend_from_slice(super::pattern_repairs::slice_from(&child, at + pointer.len()));
                    child = t;
                }
                let mut whole = source[..s0].to_vec();
                whole.extend_from_slice(&child);
                whole.extend_from_slice(&source[s1.min(source.len())..]);
                children.push(whole);
            }
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for c in children {
        if !uniq.contains(&c) {
            uniq.push(c);
        }
    }
    Some(uniq.into_iter().take(MAX_CHILDREN * 4).map(|k| (FAMILY.to_string(), k)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_read_subset_unpin.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
