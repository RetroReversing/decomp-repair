//! m2c_cursor_chain.py: m2c's chain of byte-stepped temporaries off one cursor, written as the cursor's post-incremented
//! reads. `variants(source, name)`; `Err(())` where `int(s, 0)` raises on a literal (leading zeros), handed back as `ni`.
use super::integer_repair_support::{address_taken, edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, int0, lstrip, strip};
use super::cs;
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "m2c_cursor_chain";
const LIMIT: usize = 8;
const WORD: &str = r"(?:s32|u32|int|f32|M2C_UNK|M2C_UNK32)";

fn read_rx() -> String {
    format!(r"({IDENT})\s*=\s*(?:M2C_FIELD\(\s*({IDENT})\s*,\s*{WORD}\s*\*\s*,\s*({NUMBER})\s*\)|\*\s*({IDENT}))")
}

fn move_rx() -> String {
    format!(r"({IDENT})\s*=\s*({IDENT})((?:\s*\+\s*{NUMBER})+)")
}

/// `_number(text)`: `int(text.rstrip('uUlL'), 0)`.
fn number(t: &[char]) -> Result<i128, ()> {
    let mut e = t.len();
    while e > 0 && "uUlL".contains(t[e - 1]) {
        e -= 1;
    }
    match int0(&t[..e]) {
        Ok(Some(v)) if v <= i64::MAX as u128 => Ok(v as i128),
        _ => Err(()),
    }
}

fn pointee(clean: &[char], name: &[char]) -> Option<Text> {
    let n: String = name.iter().collect();
    let m = re(&format!(r"\b({IDENT})\s*\*\s*{n}\s*;")).search(clean, 0)?;
    Some(grp(clean, &m, 1).unwrap().to_vec())
}

fn count_word(t: &[char], w: &[char]) -> usize {
    let n: String = w.iter().collect();
    re(&format!(r"\b{n}\b")).find_all(t).len()
}

type Found = (Text, Vec<Text>, Vec<Text>, usize);

fn run(statements: &[Text], at: usize) -> Result<Option<Found>, ()> {
    let (rr, mr) = (cs(&read_rx()), cs(&move_rx()));
    let Some(first) = fullmatch(&[&rr], 0, &statements[at]) else { return Ok(None) };
    let who = |m: &Vec<Option<usize>>, t: &[char]| grp(t, m, 2).or_else(|| grp(t, m, 4)).map(|x| x.to_vec());
    let cursor = who(&first, &statements[at]).unwrap();
    let mut offsets: BTreeMap<Text, i128> = BTreeMap::new();
    offsets.insert(cursor.clone(), 0);
    let mut reads: Vec<(Text, i128)> = vec![];
    let mut temporaries: Vec<Text> = vec![];
    for index in at..statements.len() {
        let text = &statements[index];
        let (read, mv) = (fullmatch(&[&rr], 0, text), fullmatch(&[&mr], 0, text));
        if let Some(read) = &read {
            let src = who(read, text).unwrap();
            if offsets.contains_key(&src) {
                let x = grp(text, read, 1).unwrap().to_vec();
                if offsets.contains_key(&x) {
                    return Ok(None);
                }
                let extra = match grp(text, read, 3) {
                    Some(k) => number(k)?,
                    None => 0,
                };
                reads.push((x, offsets[&src] + extra));
                continue;
            }
        }
        let Some(mv) = mv else { return Ok(None) };
        let q = grp(text, &mv, 2).unwrap();
        if !offsets.contains_key(q) {
            return Ok(None);
        }
        let mut total = offsets[q];
        let sum = grp(text, &mv, 3).unwrap();
        for v in re(NUMBER).find_all(sum) {
            total += number(grp(sum, &v, 0).unwrap())?;
        }
        let t = grp(text, &mv, 1).unwrap().to_vec();
        if t == cursor {
            let ordered = reads.iter().enumerate().all(|(n, (_, o))| *o == 4 * n as i128);
            if reads.len() < 2 || temporaries.is_empty() || !ordered || total != 4 * reads.len() as i128 {
                return Ok(None);
            }
            return Ok(Some((cursor, reads.into_iter().map(|(x, _)| x).collect(), temporaries, index)));
        }
        if offsets.contains_key(&t) || reads.iter().any(|(x, _)| *x == t) {
            return Ok(None);
        }
        offsets.insert(t.clone(), total);
        temporaries.push(t);
    }
    Ok(None)
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let stmt = re(r"[^;{}]+;");
    let spans: Vec<(usize, usize)> = finditer(&stmt, clean, part.opening + 1, part.end.saturating_sub(1))
        .iter()
        .map(|m| {
            let g = &clean[m[0].unwrap()..m[1].unwrap()];
            (m[0].unwrap() + g.len() - lstrip(g).len(), m[1].unwrap())
        })
        .collect();
    let statements: Vec<Text> = spans.iter().map(|&(a, b)| strip(slice(clean, a, b - 1)).to_vec()).collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let mut at = 0;
    let word_full = cs(WORD);
    while at < statements.len() && out.len() < LIMIT {
        let Some((cursor, targets, temporaries, last)) = run(&statements, at)? else {
            at += 1;
            continue;
        };
        let first = at;
        at = last + 1;
        let adjacent = (first..last).all(|n| strip(slice(clean, spans[n].1, spans[n + 1].0)).is_empty());
        let Some(pt) = pointee(clean, &cursor) else { continue };
        if !adjacent || fullmatch(&[&word_full], 0, &pt).is_none() {
            continue;
        }
        let body = slice(clean, part.opening, part.end);
        let run_text = slice(clean, spans[first].0, spans[last].1);
        if temporaries.iter().any(|t| {
            pointee(clean, t).as_deref() != Some(cs("void").as_slice()) || address_taken(body, t)
                || count_word(body, t) != count_word(run_text, t) + 1
        }) || address_taken(body, &cursor)
        {
            continue;
        }
        let sol = spans[first].0;
        let ls = clean_rfind_nl(source, sol);
        let mut indent = source[ls..sol].to_vec();
        if !strip(&indent).is_empty() {
            indent = vec![];
        }
        let mut sep = cs("\n");
        sep.extend_from_slice(&indent);
        let mut text: Text = vec![];
        for (n, x) in targets.iter().enumerate() {
            if n > 0 {
                text.extend_from_slice(&sep);
            }
            text.extend_from_slice(x);
            text.extend_from_slice(&cs(" = *"));
            text.extend_from_slice(&cursor);
            text.extend_from_slice(&cs("++;"));
        }
        let es: Vec<Edit> = vec![(spans[first].0, spans[last].1, text)];
        out.push((cs(FAMILY), edit(source, &es)));
    }
    Ok(out)
}

/// `source.rfind('\n', 0, end) + 1`.
fn clean_rfind_nl(source: &[char], end: usize) -> usize {
    (0..end.min(source.len())).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_cursor_chain.variants" => match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => Some(list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            Err(()) => Some("ni".into()),
        },
        _ => None,
    }
}
