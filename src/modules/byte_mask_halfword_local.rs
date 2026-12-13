//! byte_mask_halfword_local.py: a byte value masked twice, a halfword local set from a `(u8)` cast.
//! `variants(source, name)` answers `Err(())` where the Python raises (`int(x, 0)` of a decimal with a leading zero,
//! `str.index` of a missing `;`).
use super::csource::strip;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, re, re_m};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape};
use crate::pyre::DOTALL;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Edit = (usize, usize, Text);
const FAMILY: &str = "byte_mask_halfword_local";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
const WIDE: [&str; 5] = ["unsigned int", "unsigned", "u32", "s32", "int"];
const DECL: &str = r"(?<=[;{}\n])([ \t]*)(u8|unsigned\s+char|unsigned\s+int|unsigned|u32|s32|int)\s+([A-Za-z_]\w*)\s*;";
const CAST: &str = r"\(\s*(?:u8|unsigned\s+char)\s*\)";

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &str) -> String {
    st(&escape(&cs(t)))
}
fn full(p: &str, flags: u32, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], flags, t)
}
fn g<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}

/// `_mask`: `E & M` at the top level (M below 0x100).
fn mask(text: &[char]) -> R<Option<(Text, Text)>> {
    let (mut depth, mut at) = (0i64, None);
    for (i, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth == 0 && c == '&' && text.get(i + 1) != Some(&'&') && (i == 0 || text[i - 1] != '&') {
            at = Some(i);
        }
    }
    let Some(at) = at else { return Ok(None) };
    let (left, right) = (strip(&text[..at]), strip(&text[at + 1..]));
    if left.is_empty() || full(NUMBER, 0, right).is_none() {
        return Ok(None);
    }
    let mut e = right.len();
    while e > 0 && "uUlL".contains(right[e - 1]) {
        e -= 1;
    }
    let small = match int0(&right[..e])? {
        None => false,
        Some(v) => 0 < v && v < 0x100,
    };
    Ok(if small { Some((left.to_vec(), right.to_vec())) } else { None })
}

fn group(text: &[char]) -> Option<Text> {
    let text = strip(text);
    if text.first() != Some(&'(') {
        return None;
    }
    let mut depth = 0i64;
    for (i, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth == 0 {
            return if i == text.len() - 1 { Some(text[1..i].to_vec()) } else { None };
        }
    }
    None
}

/// `_byte_of`: (E, M), or ('', name) for `T & 0xFF`.
fn byte_of(rhs: &[char]) -> R<Option<(Text, Text)>> {
    let rhs = strip(rhs);
    if let Some(cast) = re(&format!(r"{CAST}\s*")).match_at(rhs, 0) {
        return match group(&rhs[cast[1].unwrap()..]) {
            Some(inner) => mask(&inner),
            None => Ok(None),
        };
    }
    let Some(hit) = full(r"(.*?)\s*&\s*(?:0[xX]0*[fF]{2}|255)[uU]?", DOTALL, rhs) else { return Ok(None) };
    let e = g(rhs, &hit, 1);
    if let Some(inner) = group(e) {
        return mask(&inner);
    }
    Ok(if full(IDENT, 0, e).is_some() { Some((vec![], e.to_vec())) } else { None })
}

fn statements(part: &View, name: &str) -> Vec<Vec<Option<usize>>> {
    re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*([^;{{}}]*);", esc(name)))
        .find_all(&part.clean)
        .into_iter()
        .filter(|h| part.opening < h[0].unwrap() && h[0].unwrap() < part.end)
        .collect()
}

fn word_in(n: &str, t: &[char]) -> bool {
    re(&format!(r"(?<![\w.>]){}\b", esc(n))).search(t, 0).is_some()
}

type Staged = (Vec<Option<usize>>, (Text, Text));
fn staged(part: &View, temp: &[char], before: usize) -> R<Option<Staged>> {
    let t = st(temp);
    let sets: Vec<_> = statements(part, &t).into_iter().filter(|h| h[1].unwrap() <= before).collect();
    let Some(last) = sets.last() else { return Ok(None) };
    let between = sl(&part.clean, last[1].unwrap(), before);
    if word_in(&t, between) || between.contains(&'{') || between.contains(&'}') {
        return Ok(None);
    }
    let Some(m) = mask(sl(&part.source, last[2].unwrap(), last[3].unwrap()))? else { return Ok(None) };
    let after = sl(&part.clean, before, part.end);
    let Some(semi) = after.iter().position(|&c| c == ';') else { return Err(()) };
    let later = re(&format!(r"(?<![\w.>]){}\b(\s*=(?!=))?", esc(&t))).search(&after[semi + 1..], 0);
    if let Some(l) = later {
        if l[2].is_none() {
            return Ok(None);
        }
    }
    Ok(Some((last.clone(), m)))
}

fn space(clean: &[char], at: usize) -> usize {
    sl(clean, at, clean.len()).iter().take_while(|&&c| c == ' ' || c == '\t').count()
}

fn is_wide(t: &[char]) -> bool {
    WIDE.contains(&st(t).as_str())
}

struct Decl {
    type_: (usize, usize),
    name: Text,
    name_start: usize,
    end: usize,
}
fn decls(part: &View) -> Vec<Decl> {
    finditer(&re_m(DECL), &part.clean, part.opening, part.end)
        .iter()
        .map(|d| Decl { type_: (d[4].unwrap(), d[5].unwrap()), name: part.clean[d[6].unwrap()..d[7].unwrap()].to_vec(), name_start: d[6].unwrap(), end: d[1].unwrap() })
        .collect()
}

fn rewrite(source: &[char], name: &[char]) -> R<Option<(Vec<Edit>, Vec<Text>, View)>> {
    let Some(part) = view(source, name) else { return Ok(None) };
    let mut table: Vec<Decl> = vec![];
    for d in decls(&part) {
        match table.iter().position(|x| x.name == d.name) {
            Some(p) => table[p] = d,
            None => table.push(d),
        }
    }
    let (mut edits, mut names): (Vec<Edit>, Vec<Text>) = (vec![], vec![]);
    for decl in &table {
        let var = st(&decl.name);
        let w = esc(&var);
        let body = sl(&part.clean, part.opening, part.end);
        if re(&format!(r"(?&)\s*{w}\b|(?<![\w.>]){w}\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=)")).search(body, 0).is_some() {
            continue;
        }
        let mut local: Vec<Edit> = vec![];
        for hit in statements(&part, &var) {
            let (rs, re_) = (hit[2].unwrap(), hit[3].unwrap());
            let rhs = sl(&part.source, rs, re_);
            let found = byte_of(rhs)?;
            let Some(found) = found else { continue };
            if re(CAST).match_at(rhs, 0).is_some() && is_wide(sl(&part.clean, decl.type_.0, decl.type_.1)) {
                continue;
            }
            if found.0.is_empty() {
                let Some((stage, (expr, m))) = staged(&part, &found.1, hit[0].unwrap())? else { continue };
                if stage[0].unwrap() < decl.end {
                    continue;
                }
                local.push((stage[0].unwrap(), stage[1].unwrap() + space(&part.clean, stage[1].unwrap()), vec![]));
                local.push((rs, re_, cs(&format!("(u8) ({} & {})", st(&expr), st(&m)))));
            } else {
                local.push((rs, re_, cs(&format!("(u8) ({} & {})", st(&found.0), st(&found.1)))));
            }
        }
        if !local.is_empty() {
            edits.extend(local);
            edits.push((decl.type_.0, decl.type_.1, cs("u16")));
            names.push(decl.name.clone());
        }
    }
    Ok(if names.is_empty() { None } else { Some((edits, names, part)) })
}

fn copies(part: &View, names: &[Text]) -> Vec<Edit> {
    let mut out = vec![];
    for decl in decls(part) {
        if !is_wide(sl(&part.clean, decl.type_.0, decl.type_.1)) || names.contains(&decl.name) {
            continue;
        }
        for hit in statements(part, &st(&decl.name)) {
            let (rs, re_) = (hit[2].unwrap(), hit[3].unwrap());
            let rhs = sl(&part.source, rs, re_);
            if let Some(cast) = re(&format!(r"{CAST}\s*")).match_at(rhs, 0) {
                let end = cast[1].unwrap();
                if group(&rhs[end..]).is_some() && names.iter().any(|n| word_in(&st(n), rhs)) {
                    out.push((rs, rs + end, vec![]));
                }
            }
        }
    }
    out
}

fn results(part: &View, names: &[Text]) -> Vec<Edit> {
    let mut out = vec![];
    let body = sl(&part.clean, part.opening, part.end);
    for decl in decls(part) {
        let ty = st(sl(&part.clean, decl.type_.0, decl.type_.1));
        if (ty != "int" && ty != "s32") || names.contains(&decl.name) {
            continue;
        }
        let var = esc(&st(&decl.name));
        let sets = statements(part, &st(&decl.name));
        if sets.is_empty() || !sets.iter().all(|h| names.iter().any(|n| word_in(&st(n), g(&part.clean, h, 1)))) {
            continue;
        }
        let reads: Vec<_> = re(&format!(r"(?<![\w.>]){var}\b"))
            .find_all(body)
            .into_iter()
            .filter(|r| re(r"\s*=(?!=)").match_at(&body[r[1].unwrap()..], 0).is_none() && part.opening + r[0].unwrap() != decl.name_start)
            .collect();
        let tail = re(r"\*\s*\(\s*\(\s*[su]16\s*\*\s*\)[^;=]*\)\s*=\s*$");
        let semi = re(r"\s*;");
        if !reads.is_empty()
            && reads.iter().all(|r| tail.search(&body[..r[0].unwrap()], 0).is_some() && semi.match_at(&body[r[1].unwrap()..], 0).is_some())
        {
            out.push((decl.type_.0, decl.type_.1, cs("s16")));
        }
    }
    out
}

fn owner(part: &View, change: &Edit, one: &[char]) -> bool {
    let start = change.0;
    let text = sl(&part.clean, start, start + 400);
    let o = esc(&st(one));
    if re(&format!(r"(?:u8|unsigned\s+char|unsigned\s+int|unsigned|u32|s32|int)\s+{o}\s*;")).match_at(text, 0).is_some() {
        return true;
    }
    let head = sl(&part.clean, 0, start);
    if let Some(s) = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*$")).search(head, 0) {
        return g(head, &s, 1) == one;
    }
    match re(&format!(r"[^;]*;\s*({IDENT})\s*=")).match_at(text, 0) {
        Some(f) => g(text, &f, 1) == one,
        None => false,
    }
}

pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some((edits, names, part)) = rewrite(source, name)? else { return Ok(vec![]) };
    let (cp, rs) = (copies(&part, &names), results(&part, &names));
    let cat = |parts: &[&[Edit]]| -> Vec<Edit> { parts.iter().flat_map(|p| p.iter().cloned()).collect() };
    let mut out: Vec<Text> = vec![edit(source, &edits), edit(source, &cat(&[&edits, &cp])), edit(source, &cat(&[&edits, &cp, &rs]))];
    if names.len() > 1 {
        for one in &names {
            let mine: Vec<Edit> = edits.iter().filter(|e| owner(&part, e, one)).cloned().collect();
            let (oc, or) = (copies(&part, std::slice::from_ref(one)), results(&part, std::slice::from_ref(one)));
            out.push(edit(source, &cat(&[&mine, &oc, &or])));
        }
    }
    let mut seen: Vec<Text> = vec![];
    let mut res = vec![];
    for c in out {
        if seen.contains(&c) {
            continue;
        }
        seen.push(c.clone());
        if c != source {
            res.push((FAMILY.to_string(), c));
        }
    }
    Ok(res)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_mask_halfword_local.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}
