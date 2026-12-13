//! recomputed_offset_for_loop.py: m2c's byte offset recomputed from a loop's counter, written as a `for` loop.
//! A numeric literal Python's `int(x, 0)` rejects (leading zeros) or that does not fit 128 bits hands back ("ni").
use super::csource::{blank, find, rfind_char};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, splice, Edit};
use super::wave3_m_util::{int0, sub};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "recomputed_offset_for_loop";
const LIMIT: usize = 4;
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

fn int(t: &[char]) -> Result<u128, ()> {
    int0(t)?.ok_or(())
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name)`; `None`: hand back to Python (a literal Python's `int` handles differently).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = match clean[span.0.min(clean.len())..].iter().position(|&c| c == '{') {
        Some(p) => span.0 + p,
        None => return Some(vec![]),
    };
    let head = re(&format!(r"({ID})\s*=\s*({NUM})\s*\*\s*({NUM})\s*;\s*do\s*(\{{)"));
    let mut loops: Vec<Vec<Edit>> = vec![];
    for hit in finditer(&head, &clean, opening, span.1) {
        if let Some(l) = one_loop(source, &clean, opening, span.1, &hit).ok()? {
            loops.push(l);
        }
    }
    if loops.is_empty() {
        return Some(vec![]);
    }
    let mut groups: Vec<Vec<&Vec<Edit>>> = vec![loops.iter().collect()];
    if loops.len() > 1 {
        for l in &loops {
            groups.push(vec![l]);
        }
    }
    let mut out = vec![];
    for g in groups.into_iter().take(LIMIT) {
        let mut edits: Vec<Edit> = g.iter().flat_map(|l| l.iter().cloned()).collect();
        edits.sort();
        edits.reverse();
        out.push((FAMILY.to_string(), splice(source.to_vec(), &edits)));
    }
    Some(out)
}

fn one_loop(source: &[char], clean: &[char], opening: usize, end: usize, hit: &[Option<usize>]) -> Result<Option<Vec<Edit>>, ()> {
    let offset = group(clean, hit, 1);
    let scale = int(group(clean, hit, 3))?;
    let start = int(group(clean, hit, 2))?;
    let do_start = hit[8].unwrap();
    let Some(do_end) = close(clean, do_start, '{', '}') else { return Ok(None) };
    let (body_start, body_end) = (hit[9].unwrap(), do_end - 1);
    let test_re = re(&format!(r"\s*while\s*\(\s*({ID})\s*<\s*({NUM})U?\s*\)\s*;"));
    let Some(test) = test_re.match_at(clean, do_end) else { return Ok(None) };
    if start >= int(group(clean, &test, 2))? {
        return Ok(None);
    }
    let counter = group(clean, &test, 1);
    let (o, c) = (st(offset), st(counter));
    let tail_re = re(&format!(
        r"\n[ \t]*(?:{c}\s*\+=\s*1|{c}\+\+|\+\+{c})\s*;[ \t]*\n[ \t]*{o}\s*=\s*{c}\s*\*\s*({NUM})\s*;[ \t]*(?=\n[ \t]*\Z)"
    ));
    let body_clean = slice(clean, body_start, body_end);
    let Some(tail) = tail_re.search(body_clean, 0) else { return Ok(None) };
    if int(group(body_clean, &tail, 1))? != scale {
        return Ok(None);
    }
    let inside = slice(body_clean, 0, tail[0].unwrap());
    let writes = format!(r"\b{o}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--|(?&))\s*{o}\b|\b{o}\s*(?:\+\+|--)|\bcontinue\b|\bgoto\b");
    if re(&writes).search(inside, 0).is_some() {
        return Ok(None);
    }
    let region = slice(clean, opening, end);
    let Some(decl) = re(&format!(r"(?<=[;{{}}])\n[ \t]*(?:s32|u32|int|unsigned int)\s+{o}\s*;")).search(region, 0) else { return Ok(None) };
    let declared = (opening + decl[0].unwrap(), opening + decl[1].unwrap());
    let (hs, test_end) = (hit[0].unwrap(), test[1].unwrap());
    let spans = [declared, (hs, test_end)];
    for u in re(&format!(r"\b{o}\b")).find_all(region) {
        let at = opening + u[0].unwrap();
        if !spans.iter().any(|&(a, b)| a <= at && at < b) {
            return Ok(None);
        }
    }
    if !starts_at(clean, opening, hs, &c, start) {
        return Ok(None);
    }
    let body = slice(source, body_start, body_start + tail[0].unwrap());
    let body = sub(&re(&format!(r"\b{o}\b")), &cs(&format!("({c} * {scale})")), body, 0);
    let ls = rfind_char(source, '\n', hs) + 1;
    let indent = slice(source, ls as usize, hs);
    let mut lp = cs(&format!("for (; {c} < {}; {c}++) {{", st(group(clean, &test, 2))));
    lp.extend(body);
    lp.push('\n');
    lp.extend_from_slice(indent);
    lp.push('}');
    Ok(Some(vec![(declared.0, declared.1, vec![]), (hs, test_end, lp)]))
}

fn starts_at(clean: &[char], opening: usize, at: usize, counter: &str, start: u128) -> bool {
    let region = slice(clean, opening, at);
    let w = format!(r"\b{counter}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{counter}\b|\b{counter}\s*(?:\+\+|--)");
    let writes = re(&w).find_all(region);
    let enclosing = blocks(clean, opening, at);
    for write in writes.iter().rev() {
        let ws = write[0].unwrap();
        let wh = blocks(clean, opening, opening + ws);
        if enclosing[..wh.len().min(enclosing.len())] == wh[..] {
            return re(&format!(r"{counter}\s*=\s*(?:0[xX]0*{start:x}|{start})\s*;")).match_at(clean, opening + ws).is_some();
        }
        if !sibling(clean, &wh, &enclosing) {
            return false;
        }
    }
    false
}

fn blocks(clean: &[char], opening: usize, at: usize) -> Vec<usize> {
    let mut stack = vec![];
    for (k, &ch) in slice(clean, opening, at).iter().enumerate() {
        if ch == '{' {
            stack.push(opening + k);
        } else if ch == '}' {
            stack.pop();
        }
    }
    stack
}

fn sibling(clean: &[char], wh: &[usize], enclosing: &[usize]) -> bool {
    let mut shared = 0;
    while shared < wh.len().min(enclosing.len()) && wh[shared] == enclosing[shared] {
        shared += 1;
    }
    if shared >= wh.len() || shared >= enclosing.len() {
        return false;
    }
    let Some(first) = close(clean, wh[shared], '{', '}') else { return false };
    let _ = slice_from;
    match re(r"\s*else\b\s*\{").match_at(clean, first) {
        Some(m) => m[1].unwrap() - 1 == enclosing[shared],
        None => false,
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "recomputed_offset_for_loop.variants" => match variants(&text(a[0]), &text(a[1])) {
            Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".to_string()),
        },
        _ => Some("ni".to_string()),
    }
}
