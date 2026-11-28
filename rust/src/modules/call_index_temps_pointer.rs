//! call_index_temps_pointer.py: m2c's index temporaries for one call written back into it, the record read through a typed pointer.
//! `None` (keep the Python): a numeric literal Python's `int(x, 0)` rejects (leading zero decimal), a number too large for u128 math, or a
//! non-ASCII digit; no `{` in the function (Python then raises on nothing: it answers `[]`, handled).
use super::{cs, escape, rx};
use crate::modules::csource;
use crate::pyre::Regex;

type Text = Vec<char>;
const I: &str = r"[A-Za-z_]\w*";

fn pat(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    csource::sl(t, a, b)
}
fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn size(k: &str) -> u128 {
    match k {
        "u8" | "s8" => 1,
        "u16" | "s16" => 2,
        _ => 4,
    }
}

/// `int(text, 0)` for the literals `0x[0-9A-Fa-f]+|\d+`; `Err` where Python raises or the value is out of range here.
fn int0(t: &[char]) -> Result<u128, ()> {
    let s = st(t);
    if !s.is_ascii() || s.len() > 30 {
        return Err(());
    }
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u128::from_str_radix(h, 16).map_err(|_| ());
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return Err(());
    }
    s.parse().map_err(|_| ())
}

fn expr_end(text: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    for k in start..text.len() {
        match text[k] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ';' if depth == 0 => return Some(k),
            _ => {}
        }
    }
    None
}

fn assignments(line: &[char]) -> Option<Vec<(Text, Text)>> {
    let re = pat(&format!(r"\s*({I})\s*=(?!=)\s*"));
    let mut out = vec![];
    let mut k = 0;
    while k <= line.len() {
        let Some(m) = re.match_at(line, k) else { break };
        let end = expr_end(line, m[1].unwrap())?;
        out.push((g(line, &m, 1).unwrap().to_vec(), csource::strip(&line[m[1].unwrap()..end]).to_vec()));
        k = end + 1;
    }
    if !out.is_empty() && csource::strip(sl(line, k, usize::MAX)).is_empty() { Some(out) } else { None }
}

struct ReadItem {
    span: (usize, usize),
    kind: String,
    base: Text,
    offset: u128,
}

fn record_reads(text: &[char]) -> Result<Vec<ReadItem>, ()> {
    let mut out = vec![];
    let head = pat(r"\*\(\(\s*(u8|s8|u16|s16|u32|s32)\s*\*\s*\)\s*\(\(\(\s*char\s*\*\s*\)\s*\(");
    let tail_re = pat(r"\s*\)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*\)");
    for m in head.find_all(text) {
        let base_open = m[1].unwrap() - 1;
        let mut depth = 0i64;
        let mut k = text.len() - 1;
        for j in base_open..text.len() {
            k = j;
            if text[j] == '(' {
                depth += 1;
            } else if text[j] == ')' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
        }
        let Some(tail) = tail_re.match_at(text, k + 1) else { continue };
        let offset = int0(g(text, &tail, 1).unwrap())?;
        out.push(ReadItem {
            span: (m[0].unwrap(), tail[1].unwrap()),
            kind: st(g(text, &m, 1).unwrap()),
            base: sl(text, base_open + 1, k).to_vec(),
            offset,
        });
    }
    Ok(out)
}

/// `Ok(None)` is Python's None; `Err` is out of domain.
fn rewrite(lines: &[Text], i: usize, names: &[Text], rest: &[char]) -> Result<Option<(Vec<Text>, (String, Text))>, ()> {
    let Some(temps) = assignments(&lines[i]) else { return Ok(None) };
    let mut call = lines[i + 1].clone();
    if temps.len() < 2 || pat(&format!(r"\s*{I}\s*\(.*\)\s*;\s*\Z")).match_at(&call, 0).is_none() {
        return Ok(None);
    }
    for (name, expr) in &temps {
        let n = st(name);
        let word = pat(&format!(r"\b{n}\b"));
        if word.find_all(&call).len() != 1 || temps.iter().any(|(_, e)| word.search(e, 0).is_some()) {
            return Ok(None);
        }
        if let Some(later) = word.search(rest, 0) {
            if pat(r"\s*=(?!=)").match_at(rest, later[1].unwrap()).is_none() {
                return Ok(None);
            }
        }
        let scaled = pat(r"(.*\S)\s*\*\s*(0x[0-9A-Fa-f]+|\d+)\Z").match_at(expr, 0);
        let use_ = pat(&format!(r"\(\s*{n}\s*\*\s*(0x[0-9A-Fa-f]+|\d+)\s*\)")).search(&call, 0);
        if let (Some(sc), Some(u)) = (&scaled, &use_) {
            let factor = int0(g(expr, sc, 2).unwrap())?.checked_mul(int0(g(&call, u, 1).unwrap())?).ok_or(())?;
            let rep = format!("({} * 0x{:X})", st(g(expr, sc, 1).unwrap()), factor);
            call = join(&[&call[..u[0].unwrap()], &cs(&rep), &call[u[1].unwrap()..]]);
        } else {
            let plain = pat(&format!(r"{I}\Z")).match_at(expr, 0).is_some();
            let spelled: Text = if plain { expr.clone() } else { join(&[&cs("("), expr, &cs(")")]) };
            let mut out = vec![];
            let mut at = 0;
            for m in word.find_all(&call) {
                out.extend_from_slice(&call[at..m[0].unwrap()]);
                out.extend_from_slice(&spelled);
                at = m[1].unwrap();
            }
            out.extend_from_slice(&call[at..]);
            call = out;
        }
    }
    let reads = record_reads(&call)?;
    let mut groups: Vec<((String, Text), Vec<((usize, usize), u128)>)> = vec![];
    for r in reads {
        let key = (r.kind.clone(), r.base.clone());
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push((r.span, r.offset)),
            None => groups.push((key, vec![(r.span, r.offset)])),
        }
    }
    let mut best: Option<&((String, Text), Vec<((usize, usize), u128)>)> = None;
    for gr in &groups {
        if best.map_or(true, |b| gr.1.len() > b.1.len()) {
            best = Some(gr);
        }
    }
    let ws: Text = lines[i].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
    let Some(best) = best else { return Ok(None) };
    if best.1.len() < 2 {
        return Ok(None);
    }
    let (kind, base) = &best.0;
    let mut pointer = format!("record_{kind}");
    let mut n = 2;
    while names.contains(&cs(&pointer)) {
        pointer = format!("record_{kind}_{n}");
        n += 1;
    }
    let mut items = best.1.clone();
    items.sort_by(|a, b| b.cmp(a));
    for (span, offset) in items {
        if offset % size(kind) != 0 {
            return Ok(None);
        }
        call = join(&[&call[..span.0], &cs(&format!("{pointer}[{}]", offset / size(kind))), sl(&call, span.1, usize::MAX)]);
    }
    let fix = rx(&[&cs(r"\(\s*("), &escape(&cs(&pointer)), &cs(r"\[\d+\])\s*\)")], 0);
    let mut out = vec![];
    let mut at = 0;
    for m in fix.find_all(&call) {
        out.extend_from_slice(&call[at..m[0].unwrap()]);
        out.extend_from_slice(g(&call, &m, 1).unwrap());
        at = m[1].unwrap();
    }
    out.extend_from_slice(&call[at..]);
    let lead = out.iter().position(|&c| !crate::scan::py_isspace(c)).unwrap_or(out.len());
    let first = join(&[&ws, &cs(&format!("{pointer} = ({kind} *) (")), base, &cs(");")]);
    let second = join(&[&ws, &out[lead..]]);
    Ok(Some((vec![first, second], (kind.clone(), cs(&pointer)))))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let Some(opening) = clean[span.0..span.1].iter().position(|&c| c == '{').map(|p| p + span.0) else { return Some(vec![]) };
    let head = &source[..opening + 1];
    let body = sl(source, opening + 1, span.1);
    let lines: Vec<Text> = body.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let mut names: Vec<Text> = vec![];
    for m in pat(&format!(r"\b{I}\b")).find_all(&clean) {
        let w = clean[m[0].unwrap()..m[1].unwrap()].to_vec();
        if !names.contains(&w) {
            names.push(w);
        }
    }
    let (mut out_lines, mut decls, mut changed, mut k): (Vec<Text>, Vec<Text>, usize, usize) = (vec![], vec![], 0, 0);
    while k < lines.len() {
        let new = if k + 1 < lines.len() {
            let rest: Text = lines[(k + 2).min(lines.len())..].join(&'\n');
            rewrite(&lines, k, &names, &rest).ok()?
        } else {
            None
        };
        if let Some((replaced, decl)) = new {
            out_lines.extend(replaced);
            names.push(decl.1.clone());
            decls.push(cs(&format!("  {} *{};", decl.0, st(&decl.1))));
            changed += 1;
            k += 2;
            continue;
        }
        out_lines.push(lines[k].clone());
        k += 1;
    }
    if changed == 0 {
        return Some(vec![]);
    }
    let mut text = head.to_vec();
    if !decls.is_empty() {
        text.push('\n');
        text.extend(decls.join(&'\n'));
    }
    text.extend(out_lines.join(&'\n'));
    text.extend_from_slice(sl(source, span.1, usize::MAX));
    Some(vec![(cs("call_index_temps_pointer"), text)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_index_temps_pointer.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
