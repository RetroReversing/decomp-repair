//! word_symbol_array_index.py: declare lone-word table symbols as arrays and rewrite byte offsets into them.
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close_paren, finditer, group, lstrip, re, re_m, rstrip, Edit};
use super::wave10_p_util::{gn, gno};
use super::wave3_m_util::fullmatch;
use super::{cs, escape, rx};
use crate::pyre::DOTALL;
use crate::scan::py_isalnum;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "word_symbol_array_index";
const WORDS: [&str; 4] = ["s32", "u32", "int", "M2C_UNK"];

fn esc(t: &[char]) -> String {
    escape(t).into_iter().collect()
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn stripped(t: &[char]) -> Text {
    let mut text = strip(t).to_vec();
    while text.starts_with(&['(']) && close_paren(&text, 0) == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

fn index_of(offset: &[char], body: &[char]) -> Option<Text> {
    let mut text = stripped(offset);
    let ident_pat = cs(r"[A-Za-z_]\w*");
    if fullmatch(&[&ident_pat], 0, &text).is_some() {
        let et = esc(&text);
        let sets = re(&format!(r"(?<![\w.>]){et}\s*=(?!=)\s*([^;{{}}]+);")).find_all(body);
        if sets.len() != 1 {
            return None;
        }
        text = stripped(group(body, &sets[0], 1));
    }
    let four_re = rx(&[&cs(r"(?P<index>.+?)\s*(?:\*\s*(?:4|0x4)|<<\s*2)\Z")], DOTALL);
    let hit = four_re.match_at(&text, 0)?;
    let index = strip(&gn(&text, &hit, &four_re, "index")).to_vec();
    let mut bare = Vec::with_capacity(index.len());
    let mut k = 0;
    while k < index.len() {
        if k + 1 < index.len() && index[k] == '-' && index[k + 1] == '>' {
            bare.push('.');
            k += 2;
        } else {
            bare.push(index[k]);
            k += 1;
        }
    }
    let group_re = re(r"\([^()\[\]]*\)|\[[^()\[\]]*\]");
    loop {
        let matches = group_re.find_all(&bare);
        if matches.is_empty() {
            break;
        }
        let mut next = Vec::with_capacity(bare.len());
        let mut pos = 0;
        for m in matches {
            next.extend_from_slice(&bare[pos..m[0].unwrap()]);
            next.push('_');
            pos = m[1].unwrap();
        }
        next.extend_from_slice(&bare[pos..]);
        bare = next;
    }
    if re(r"[-+&|^<?]").search(&bare, 0).is_some() {
        None
    } else {
        Some(stripped(&index))
    }
}

fn sum(clean: &[char], start: usize, stop: usize, low: usize) -> Option<(usize, usize)> {
    re(r"\s*[),;]").match_at(&clean[stop..], 0)?;
    re(r"\+\s*$").search(&clean[low..start], 0)?;
    let mark_re = re(r"[()\[\];{},=]");
    let mut depth = 0i64;
    for mark in finditer(&mark_re, clean, low, start).into_iter().rev() {
        let at = mark[0].unwrap();
        let ch = clean[at];
        if ch == ')' || ch == ']' {
            depth += 1;
        } else if ch == '(' || ch == '[' {
            if depth == 0 {
                return Some((at + 1, stop));
            }
            depth -= 1;
        } else if depth == 0 && (ch != '=' || (at > 0 && !matches!(clean[at - 1], '=' | '!' | '<' | '>'))) {
            return Some((at + 1, stop));
        }
    }
    None
}

fn rewrite(
    text: &[char],
    clean: &[char],
    low: usize,
    body: &[char],
    symbol: &[char],
    is_array: bool,
    at: usize,
    left: usize,
    right: usize,
) -> Edit {
    let raw_off = rstrip(&text[left..at]);
    let offset = strip(&raw_off[..raw_off.len() - 1]).to_vec();
    let enclosed = clean[left - 1] == '('
        && lstrip(&clean[right..]).first() == Some(&')')
        && re(r"[A-Za-z0-9_\]]\s*$")
            .search(&clean[low.max(left.saturating_sub(80))..left - 1], 0)
            .is_none();
    let end = if enclosed {
        right + clean[right..].iter().position(|&c| c == ')').unwrap() + 1
    } else {
        right
    };
    let cast_re = re(r"\*\s*(?:\(\s*(?P<type>s8|u8|s16|u16|s32|u32|f32|int|M2C_UNK)\s*(?P<stars>\*+)\s*\)\s*)?$");
    let mut star = if enclosed {
        let lo = low.max(left.saturating_sub(80));
        cast_re.search(&clean[..left - 1], lo)
    } else {
        None
    };
    if let Some(ref sm) = star {
        if gno(clean, sm, &cast_re, "type").is_none() {
            let s_start = sm[0].unwrap();
            let before = rstrip(&clean[low.max(s_start.saturating_sub(80))..s_start]);
            if let Some(&last) = before.last() {
                if py_isalnum(last) || last == '_' || last == ']' {
                    star = None;
                }
            }
        }
    }
    let mut start = match &star {
        Some(sm) => sm[0].unwrap(),
        None if enclosed => left - 1,
        None => left,
    };
    let index = if is_array { index_of(&offset, body) } else { None };
    let kind: Option<String> = star.as_ref().and_then(|sm| {
        let ty = gno(clean, sm, &cast_re, "type")?;
        let stars = gno(clean, sm, &cast_re, "stars")?;
        let mut s = st(&ty);
        if stars.len() > 1 {
            s.push(' ');
            s.push_str(&st(&stars[1..]));
        }
        Some(s)
    });
    let mut new = if is_array {
        let idx_s = index.as_ref().map_or_else(|| "None".to_string(), |i| st(i));
        let element = format!("{}[{idx_s}]", st(symbol));
        if star.is_none() {
            format!("&{element}")
        } else {
            match &kind {
                None => element,
                Some(k) if WORDS.contains(&k.as_str()) => element,
                Some(k) => format!("*({k} *)&{element}"),
            }
        }
    } else {
        let total = format!("({} + (u8 *)&{})", st(&offset), st(symbol));
        if star.is_some() {
            format!("*({} *){total}", kind.as_deref().unwrap_or("s32"))
        } else {
            total
        }
    };
    if star.is_none() && !enclosed {
        if matches!(clean[left - 1], '=' | ',') {
            new.insert(0, ' ');
        }
        start = left;
    }
    let stop = if star.is_some() || enclosed { end } else { right };
    (start, stop, cs(&new))
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if !source.contains(&'&') {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let low = part.opening + 1;
    let body = &clean[low..part.end - 1];
    let decl_re = re_m(r"^[ \t]*extern\s+(?P<type>s32|u32|int|M2C_UNK)\s+(?P<name>[A-Za-z_]\w*)\s*;");
    let mut declarations: Vec<(Text, Text)> = Vec::new();
    for m in decl_re.find_all(&clean[..part.opening]) {
        let sym = gn(clean, &m, &decl_re, "name");
        let ty = gn(clean, &m, &decl_re, "type");
        if let Some(entry) = declarations.iter_mut().find(|(s, _)| *s == sym) {
            entry.1 = ty;
        } else {
            declarations.push((sym, ty));
        }
    }
    let mut sites: Vec<(Text, Vec<(usize, usize, usize, Text)>)> = Vec::new();
    let mut indexed: BTreeSet<Text> = BTreeSet::new();
    for (symbol, _) in &declarations {
        let es = esc(symbol);
        let hit_re = re(&format!(r"(?<![\w&])&\s*{es}\b(?!\s*(?:\[|\.|->))"));
        let mut found = Vec::new();
        for hit in hit_re.find_all(body) {
            let hs = low + hit[0].unwrap();
            let he = low + hit[1].unwrap();
            if let Some((left, right)) = sum(clean, hs, he, low) {
                let raw_off = rstrip(&source[left..hs]);
                let offset = strip(&raw_off[..raw_off.len() - 1]).to_vec();
                found.push((left, right, hs, offset));
            }
        }
        if found.is_empty() {
            continue;
        }
        let mentions = re(&format!(r"(?<![\w.>]){es}\b")).find_all(body).len();
        if mentions == found.len() && found.iter().all(|(_, _, _, off)| index_of(off, body).is_some()) {
            indexed.insert(symbol.clone());
        }
        sites.push((symbol.clone(), found));
    }
    if indexed.is_empty() {
        return Some(vec![]);
    }
    let mut text = source.to_vec();
    let mut sorted_sites: Vec<(Text, Text)> = sites
        .iter()
        .filter(|(s, _)| indexed.contains(s))
        .map(|(s, _)| {
            let ty = declarations.iter().find(|(n, _)| n == s).unwrap().1.clone();
            (s.clone(), ty)
        })
        .collect();
    sorted_sites.sort_by(|a, b| a.0.cmp(&b.0));
    for (symbol, ty) in sorted_sites {
        let decl_pat = re_m(&format!(r"^([ \t]*extern\s+){}(\s+{})\s*;", st(&ty), esc(&symbol)));
        if let Some(m) = decl_pat.search(&text, 0) {
            let mut next = text[..m[0].unwrap()].to_vec();
            next.extend_from_slice(group(&text, &m, 1));
            next.extend_from_slice(&cs("s32"));
            next.extend_from_slice(group(&text, &m, 2));
            next.extend_from_slice(&cs("[];"));
            next.extend_from_slice(&text[m[1].unwrap()..]);
            text = next;
        }
    }
    let cast_u8_re = re(r"\(\s*u8\s*\*\s*\)\s*$");
    for _ in 0..8 {
        let part = view(&text, name)?;
        let clean = &part.clean;
        let low = part.opening + 1;
        let body = &clean[low..part.end - 1];
        let mut pending: Vec<(usize, Text, usize, usize, usize)> = Vec::new();
        for (symbol, _) in &sites {
            let es = esc(symbol);
            let hit_re = re(&format!(r"(?<![\w&])&\s*{es}\b(?!\s*(?:\[|\.|->))"));
            for hit in hit_re.find_all(body) {
                let at = low + hit[0].unwrap();
                if cast_u8_re.search(&clean[low..at], 0).is_some() {
                    continue;
                }
                if let Some((left, right)) = sum(clean, at, low + hit[1].unwrap(), low) {
                    pending.push((right - left, symbol.clone(), at, left, right));
                }
            }
        }
        pending.sort();
        let mut changes: Vec<Edit> = Vec::new();
        for (_, symbol, at, left, right) in pending {
            let change = rewrite(&text, clean, low, body, &symbol, indexed.contains(&symbol), at, left, right);
            if changes.iter().all(|&(s, e, _)| change.1 <= s || change.0 >= e) {
                changes.push(change);
            }
        }
        if changes.is_empty() {
            break;
        }
        text = edit(&text, &changes);
    }
    if text != source {
        Some(vec![(FAMILY.to_string(), text)])
    } else {
        Some(vec![])
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_symbol_array_index.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| {
            list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))
        })),
        _ => None,
    }
}
