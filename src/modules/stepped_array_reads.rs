//! stepped_array_reads.py: a loop's reads through m2c's stepped cursors into a local array, written as indices by the
//! loop counter. `variants(source, name)` answers `Err(())` (`ni`) where the Python raises (`int(text, 0)` on a
//! leading-zero decimal, or a number beyond 128 bits).
use super::frame_view_locals;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, Edit};
use super::wave3_m_util::{fullmatch, int0, strip};
use super::{cs, rx};
use crate::pyre::Regex;
use std::collections::BTreeMap;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "stepped_array_reads";
const LIMIT: usize = 6;
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn size_of(t: &str) -> Option<i128> {
    Some(match t {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" => 2,
        "s32" | "u32" | "int" | "f32" => 4,
        _ => return None,
    })
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn number(t: &[char]) -> R<i128> {
    match int0(t)? {
        Some(v) => i128::try_from(v).map_err(|_| ()),
        None => Err(()),
    }
}
fn ng<'a>(r: &Regex, t: &'a [char], m: &[Option<usize>], n: &str) -> Option<&'a [char]> {
    let i = r.names[n];
    m[2 * i].map(|a| &t[a..m[2 * i + 1].unwrap()])
}

/// (start, body start, body end, condition, header) of a loop.
type Loop = (usize, usize, usize, Text, Text);

fn loops(clean: &[char], lo: usize, hi: usize) -> Vec<Loop> {
    let mut out = vec![];
    let region = slice(clean, lo, hi);
    for hit in re(r"\bdo\s*\{").find_all(region) {
        let opening = lo + hit[1].unwrap() - 1;
        let end = close(clean, opening, '{', '}');
        let Some(end) = end else { continue };
        if let Some(tail) = re(r"\s*while\s*\(").match_at(slice(clean, end, hi), 0) {
            if let Some(after) = close(clean, end + tail[1].unwrap() - 1, '(', ')') {
                out.push((lo + hit[0].unwrap(), opening + 1, end - 1, slice(clean, end + tail[1].unwrap(), after - 1).to_vec(), vec![]));
            }
        }
    }
    for hit in re(r"\bfor\s*\(").find_all(region) {
        let Some(header) = close(clean, lo + hit[1].unwrap() - 1, '(', ')') else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice(clean, header, hi), 0) else { continue };
        let opening = header + brace[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}') else { continue };
        let inner = slice(clean, lo + hit[1].unwrap(), header - 1);
        let parts: Vec<&[char]> = inner.split(|&c| c == ';').collect();
        if parts.len() == 3 {
            out.push((lo + hit[0].unwrap(), opening + 1, end - 1, parts[1].to_vec(), parts[2].to_vec()));
        }
    }
    out
}

fn step_re(name: &[char]) -> Regex {
    let n = st(name);
    re(&format!(
        r"(?<![\w.>])(?:{n}\s*\+=\s*(?P<by>{NUM})\s*;|{n}\s*\+\+\s*;|\+\+\s*{n}\s*;|{n}\s*=\s*{n}\s*\+\s*(?P<add>{NUM})\s*;)"
    ))
}

fn removal(clean: &[char], a: usize, b: usize) -> (usize, usize) {
    let line = clean[..a].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let tail = re(r"[ \t]*\n").match_at(slice_from(clean, b), 0);
    match tail {
        Some(t) if strip(slice(clean, line, a)).is_empty() => (line, b + t[1].unwrap()),
        _ => (a, b),
    }
}

/// (name, position of its step in the body or the body's end).
fn counter(clean: &[char], lo: usize, lp: &Loop) -> Option<(Text, usize)> {
    let (_, body, body_end, condition, header) = lp;
    let test = re(&format!(r"\s*(?:\(\s*\w+\s*\)\s*)?(?P<name>{ID})\s*<"));
    let m = test.match_at(condition, 0)?;
    let name = ng(&test, condition, &m, "name").unwrap().to_vec();
    let n = st(&name);
    let init = re(&format!(r"(?<![\w.>]){n}\s*=\s*(?P<value>[^;=(){{}}]+);"));
    let region = slice(clean, lo, *body);
    let inits = init.find_all(region);
    let last = inits.last()?;
    if strip(ng(&init, region, last, "value").unwrap()) != ['0'] {
        return None;
    }
    let sre = step_re(&name);
    let steps = finditer(&sre, clean, *body, *body_end);
    let in_header = fullmatch(&[&cs(&format!(r"\s*(?:{n}\s*\+\+|\+\+\s*{n}|{n}\s*\+=\s*1)\s*"))], 0, header).is_some();
    if in_header {
        return if steps.is_empty() { Some((name, *body_end)) } else { None };
    }
    if steps.len() != 1 {
        return None;
    }
    let by = ng(&sre, clean, &steps[0], "by").or(ng(&sre, clean, &steps[0], "add"));
    if by.map_or(cs("1"), |b| b.to_vec()) != cs("1") {
        return None;
    }
    if re(r"\bcontinue\b").search(slice(clean, *body, *body_end), 0).is_some() {
        return None;
    }
    Some((name, steps[0][0].unwrap()))
}

fn cursor(
    clean: &[char],
    part: &View,
    lp: &Loop,
    ctr: &(Text, usize),
    name: &[char],
    arrays: &BTreeMap<Text, String>,
    pointees: &BTreeMap<Text, i128>,
) -> R<Option<Vec<Edit>>> {
    let (start, body, body_end, _, _) = lp;
    let n = st(name);
    let sre = step_re(name);
    let steps = finditer(&sre, clean, *body, *body_end);
    if steps.len() != 1 || name == &ctr.0[..] {
        return Ok(None);
    }
    let init_re = re(&format!(r"(?<![\w.>]){n}\s*=(?!=)\s*(?P<value>[^;{{}}]+);"));
    let region = slice(clean, part.opening, *start);
    let inits = init_re.find_all(region);
    let writes = re(&format!(
        r"(?<![\w.>]){n}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{n}\b"
    ))
    .find_all(slice(clean, part.opening, part.end));
    if inits.len() != 1 || writes.len() != 2 {
        return Ok(None);
    }
    let init = &inits[0];
    let step = &steps[0];
    let by = ng(&sre, clean, step, "by").or(ng(&sre, clean, step, "add")).map_or(cs("1"), |b| b.to_vec());
    let stride = number(&by)? * pointees.get(name).copied().unwrap_or(1);
    let value = strip(ng(&init_re, region, init, "value").unwrap()).to_vec();
    let pointer_re = rx(&[&cs(&format!(r"(?&)?\s*(?P<base>{ID})(?:\s*\[\s*0\s*\])?"))], 0);
    let pointer = fullmatch(&[&cs(&format!(r"(?&)?\s*(?P<base>{ID})(?:\s*\[\s*0\s*\])?"))], 0, &value);
    let offset = fullmatch(&[&cs(NUM)], 0, &value).is_some();
    let _ = pointer_re.groups;
    let body_text = slice(clean, *body, *body_end);
    let mut reads: Vec<(usize, usize, Text, Text)> = vec![];
    let first: i128;
    let mut done = false;
    first = {
        let mut f = 0;
        if let Some(p) = &pointer {
            let base = ng(&pointer_re, &value, p, "base").unwrap().to_vec();
            if arrays.contains_key(&base) && pointees.contains_key(name) {
                done = true;
                let r = re(&format!(r"\*\s*\(\s*(?P<type>{ID})\s*\*\s*\)\s*{n}\b"));
                for hit in r.find_all(body_text) {
                    reads.push((body + hit[0].unwrap(), body + hit[1].unwrap(), base.clone(), ng(&r, body_text, &hit, "type").unwrap().to_vec()));
                }
            }
        }
        if !done {
            if offset && !pointees.contains_key(name) {
                done = true;
                f = number(&value)?;
                let r = re(&format!(
                    r"\*\s*\(\s*(?P<type>{ID})\s*\*\s*\)\s*\(\s*\(\s*(?:char|u8|s8)\s*\*\s*\)\s*(?P<base>{ID})\s*\+\s*{n}\s*\)|\*\s*\(\s*(?P<plain>{ID})\s*\+\s*{n}\s*\)"
                ));
                for hit in r.find_all(body_text) {
                    let base = ng(&r, body_text, &hit, "base").or(ng(&r, body_text, &hit, "plain")).unwrap().to_vec();
                    if arrays.contains_key(&base) {
                        let kind = ng(&r, body_text, &hit, "type").map_or(cs(&arrays[&base]), |t| t.to_vec());
                        reads.push((body + hit[0].unwrap(), body + hit[1].unwrap(), base, kind));
                    }
                }
            }
        }
        f
    };
    if !done || reads.is_empty() {
        return Ok(None);
    }
    let word = re(&format!(r"(?<![\w.>]){n}\b"));
    let mentions = word.find_all(slice(clean, part.opening, part.end)).len();
    let named_in_step = word.find_all(slice(clean, step[0].unwrap(), step[1].unwrap())).len();
    if mentions != 2 + named_in_step + reads.len() {
        return Ok(None);
    }
    let follow = re(r"\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)");
    let mut edits: Vec<Edit> = vec![];
    for (a, b, base, kind) in &reads {
        let size = size_of(&arrays[base]);
        let Some(size) = size else { return Ok(None) };
        if size_of(&st(kind)) != Some(size) || stride % size != 0 || first % size != 0 || stride < size {
            return Ok(None);
        }
        if *a > step[0].unwrap() || *a > ctr.1 || follow.match_at(slice_from(clean, *b), 0).is_some() {
            return Ok(None);
        }
        let (scale, ahead) = (stride / size, first / size);
        let mut index = if scale == 1 { st(&ctr.0) } else { format!("{} * {}", st(&ctr.0), scale) };
        if ahead != 0 {
            index += &format!(" + {ahead}");
        }
        let mut read = format!("{}[{}]", st(base), index);
        if st(kind) != arrays[base] {
            read = format!("(({}) {})", st(kind), read);
        }
        edits.push((*a, *b, cs(&read)));
    }
    let (ra, rb) = removal(clean, step[0].unwrap(), step[1].unwrap());
    edits.push((ra, rb, vec![]));
    let a = part.opening + init[0].unwrap();
    let (ra, rb) = removal(clean, a, part.opening + init[1].unwrap());
    edits.push((ra, rb, vec![]));
    Ok(Some(edits))
}

fn reads_of(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let (clean, lo, hi) = (&part.clean, part.opening, part.end);
    let region = slice(clean, lo, hi);
    let array = re(&format!(r"(?m)^[ \t]*(?P<type>{ID})[ \t]+(?P<name>{ID})\s*\[\s*{NUM}\s*\]\s*;"));
    let mut arrays: BTreeMap<Text, String> = BTreeMap::new();
    for m in array.find_all(region) {
        let t = st(ng(&array, region, &m, "type").unwrap());
        if size_of(&t).is_some() {
            arrays.insert(ng(&array, region, &m, "name").unwrap().to_vec(), t);
        }
    }
    if arrays.is_empty() {
        return Ok(vec![]);
    }
    let decl = re(&format!(r"(?m)^[ \t]*(?P<type>{ID})(?P<stars>[ \t*]+)(?P<name>{ID})\s*;"));
    let mut pointees: BTreeMap<Text, i128> = BTreeMap::new();
    let mut declared: Vec<Text> = vec![];
    for m in decl.find_all(region) {
        let stars = ng(&decl, region, &m, "stars").unwrap().iter().filter(|&&c| c == '*').count();
        let t = st(ng(&decl, region, &m, "type").unwrap());
        let nm = ng(&decl, region, &m, "name").unwrap().to_vec();
        if stars == 1 {
            if let Some(s) = size_of(&t) {
                pointees.insert(nm.clone(), s);
            }
        }
        if size_of(&t).is_some() && stars <= 1 {
            declared.push(nm);
        }
    }
    let mut found: Vec<Vec<Edit>> = vec![];
    for lp in loops(clean, lo, hi) {
        let Some(ctr) = counter(clean, lo, &lp) else { continue };
        for c in &declared {
            if let Some(e) = cursor(clean, &part, &lp, &ctr, c, &arrays, &pointees)? {
                if !e.is_empty() {
                    found.push(e);
                }
            }
        }
    }
    if found.is_empty() {
        return Ok(vec![]);
    }
    let mut groups: Vec<Vec<Edit>> = vec![found.iter().flatten().cloned().collect()];
    if found.len() > 1 {
        groups.extend(found.iter().take(LIMIT - 1).cloned());
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for changes in groups {
        let text = edit(source, &changes);
        if text != source {
            let pair = (cs(FAMILY), text);
            if !out.contains(&pair) {
                out.push(pair);
            }
        }
    }
    Ok(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let mut out = reads_of(source, name)?;
    if st(source).contains("m2c_initial_frame") {
        for (_, split) in frame_view_locals::variants(source, name)? {
            out.extend(reads_of(&split, name)?.into_iter().take(1));
        }
    }
    let mut uniq: Vec<(Text, Text)> = vec![];
    for p in out {
        if !uniq.contains(&p) {
            uniq.push(p);
        }
    }
    uniq.truncate(LIMIT);
    Ok(uniq)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stepped_array_reads.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}
