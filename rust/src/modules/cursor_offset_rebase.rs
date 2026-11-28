//! cursor_offset_rebase.py: a second cursor started past a record's first element, rebased to where the target starts it.
//! `None` (keep the Python): the function has no `{` inside its span (Python then slices from index -1), or an offset
//! number too large for an i64.
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;
const I: &str = r"[A-Za-z_]\w*";

fn pat(p: &str, flags: u32) -> Regex {
    rx(&[&cs(p)], flags)
}
fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn size(k: &str) -> Option<i64> {
    match k {
        "u8" | "s8" | "char" => Some(1),
        "u16" | "s16" => Some(2),
        "u32" | "s32" => Some(4),
        _ => None,
    }
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    csource::sl(t, a, b)
}

struct Read {
    start: usize,
    end: usize,
    kind: String,
    offset: i64,
    typed: bool,
}

fn reads(text: &[char], q: &str) -> Option<Vec<Read>> {
    let mut out = vec![];
    for m in pat(&format!(r"\(\(\(char \*\) {q}\) \+ (?:\((-?\d+)\)|(\d+))\)"), 0).find_all(text) {
        let n = g(text, &m, 1).or(g(text, &m, 2)).unwrap();
        out.push(Read { start: m[0].unwrap(), end: m[1].unwrap(), kind: "char".into(), offset: st(n).parse().ok()?, typed: false });
    }
    for m in pat(&format!(r"\(\(\((u8|s8|u16|s16|u32|s32) \*\) {q}\) - (\d+)\)"), 0).find_all(text) {
        let k = st(g(text, &m, 1).unwrap());
        let n: i64 = st(g(text, &m, 2).unwrap()).parse().ok()?;
        let off = -n.checked_mul(size(&k).unwrap())?;
        out.push(Read { start: m[0].unwrap(), end: m[1].unwrap(), kind: k, offset: off, typed: true });
    }
    out.sort_by_key(|r| (r.start, r.end));
    Some(out)
}

fn spell(q: &str, offset: i64, r: &Read) -> String {
    if r.typed {
        format!("(({} *) (((char *) {q}) + ({offset})))", r.kind)
    } else if offset < 0 {
        format!("(((char *) {q}) + ({offset}))")
    } else {
        format!("(((char *) {q}) + {offset})")
    }
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let body_at = clean[span.0..span.1].iter().position(|&c| c == '{')? + span.0;
    let body = &source[body_at..span.1];
    let mut out: Vec<(Text, Text)> = vec![];
    let starts = pat(&format!(r"^([ \t]*)({I}) = (?:\(\(char \*\) ({I})\)|({I})) \+ (\d+);\n"), MULTILINE);
    let whole = |newbody: &[char]| join(&[&source[..body_at], newbody, &source[span.1..]]);
    'outer: for m in starts.find_all(body) {
        let q = st(g(body, &m, 2).unwrap());
        let p = st(g(body, &m, 3).or(g(body, &m, 4)).unwrap());
        let m4 = g(body, &m, 4).is_some();
        let start: i64 = st(g(body, &m, 5).unwrap()).parse().ok()?;
        if m4 {
            let decl = pat(&format!(r"^[ \t]*(\w+) \*{p};"), MULTILINE).search(body, 0);
            match decl {
                Some(d) if size(&st(g(body, &d, 1).unwrap())) == Some(1) => {}
                _ => continue,
            }
        }
        let m_end = m[1].unwrap();
        let after = &body[m_end..];
        let Some(step) = pat(&format!(r"^([ \t]*){q} \+= (\d+);\n"), MULTILINE).search(after, 0) else { continue };
        let (s0, s1) = (step[0].unwrap(), step[1].unwrap());
        let loop_ = &after[..s0];
        let rs = reads(loop_, &q)?;
        if rs.len() < 2 {
            continue;
        }
        let mut offsets: Vec<i64> = rs.iter().map(|r| r.offset).collect();
        offsets.sort();
        offsets.dedup();
        let later: Vec<i64> = offsets.into_iter().filter(|&o| o > -start).collect();
        let indent = g(body, &m, 1).unwrap();
        let step_amount: i64 = st(g(after, &step, 2).unwrap()).parse().ok()?;
        if let Some(&shift) = later.first() {
            if shift != 0 {
                let mut text = loop_.to_vec();
                for r in rs.iter().rev() {
                    text = join(&[&text[..r.start], &cs(&spell(&q, r.offset - shift, r)), &text[r.end..]]);
                }
                let head = if m4 {
                    format!("{}{q} = {p} + {};\n", st(indent), start + shift)
                } else {
                    format!("{}{q} = ((char *) {p}) + {};\n", st(indent), start + shift)
                };
                let new = join(&[&body[..m[0].unwrap()], &cs(&head), &text, &after[s0..]]);
                out.push((cs("cursor_offset_rebase"), whole(&new)));
            }
        }
        let firsts: Vec<&Read> = rs.iter().filter(|r| r.offset == -start).collect();
        if !firsts.is_empty() {
            let mut text = loop_.to_vec();
            let kind: Option<String> = if firsts[0].typed { Some(firsts[0].kind.clone()) } else { None };
            for r in firsts.iter().rev() {
                let rep = match &kind {
                    Some(k) => format!("(({k} *) {p})"),
                    None => format!("((char *) {p})"),
                };
                text = join(&[&text[..r.start], &cs(&rep), &text[r.end..]]);
            }
            let mut rest: Text = after[s0..].to_vec();
            let stepped = pat(&format!(r"^[ \t]*{p} \+= "), MULTILINE).search(&text, 0).is_some();
            let mut head: Text = body[..m_end].to_vec();
            if !stepped {
                let decl = pat(&format!(r"^([ \t]*)(\w+) \*{p};"), MULTILINE).search(&head, 0);
                let mut unit = match &decl {
                    Some(d) => size(&st(g(&head, d, 2).unwrap())).unwrap_or(1),
                    None => 1,
                };
                if let (Some(d), Some(k)) = (&decl, &kind) {
                    if step_amount % unit != 0 {
                        let sets = pat(&format!(r"^([ \t]*){p} = (?!\()"), MULTILINE).find_all(&head);
                        let mentions = pat(&format!(r"\b{p}\b"), 0).find_all(&clean).len();
                        if sets.len() != 1 || mentions > 4 {
                            continue 'outer;
                        }
                        let at = sets[0][1].unwrap();
                        let mut h = join(&[sl(&head, 0, at), &cs(&format!("({k} *) ")), sl(&head, at, usize::MAX)]);
                        let (d0, d1) = (d[0].unwrap(), d[1].unwrap());
                        let line = format!("{}{k} *{p};", st(g(&head, d, 1).unwrap()));
                        h = join(&[sl(&h, 0, d0), &cs(&line), sl(&h, d1, usize::MAX)]);
                        head = h;
                        unit = size(k).unwrap();
                    }
                }
                if step_amount % unit != 0 {
                    continue;
                }
                let cut = s1 - s0;
                let ins = format!("{}{p} += {};\n", st(g(after, &step, 1).unwrap()), step_amount / unit);
                rest = join(&[sl(&rest, 0, cut), &cs(&ins), sl(&rest, cut, usize::MAX)]);
            }
            let new = join(&[&head, &text, &rest]);
            out.push((cs("cursor_offset_base_read"), whole(&new)));
        }
    }
    out.truncate(8);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_offset_rebase.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
