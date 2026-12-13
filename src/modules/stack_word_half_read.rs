//! stack_word_half_read.py: a halfword (or byte) read from inside a stack word that was stored whole.
//! Domain: an asm load offset such as `010(` (Python's `int(text, 0)` raises) answers `ni`; numbers beyond 2^100 saturate.
use super::csource::{blank, find, rfind_char, strip, sub};
use super::{cs, rx};
use crate::pyre::MULTILINE;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "stack_word_half_read";
const FAMILY_VIEW: &str = "stack_word_half_view";
const BIG: i128 = 1 << 100;

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn num(t: &[char], radix: u32) -> i128 {
    let mut v: i128 = 0;
    for c in t {
        v = v.saturating_mul(radix as i128).saturating_add(c.to_digit(radix).unwrap_or(0) as i128).min(BIG);
    }
    v
}

/// `int(text, 0)` of `0x..` or decimal digits; `None` when Python raises.
fn int0(t: &[char]) -> Option<i128> {
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return Some(num(&t[2..], 16));
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    Some(num(t, 10))
}

fn loads(asm: &[char]) -> Option<Vec<(i128, (Text, i128))>> {
    let re = rx(&[&cs(r"\b(lhu|lh|lbu|lb)\s+\$\w+,\s*(0x[0-9A-Fa-f]+|\d+)\(\$sp\)")], 0);
    let mut out: Vec<(i128, (Text, i128))> = vec![];
    for m in re.find_all(asm) {
        let kind: String = asm[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let v = match kind.as_str() { "lhu" => ("u16", 2), "lh" => ("s16", 2), "lbu" => ("u8", 1), _ => ("s8", 1) };
        let off = int0(&asm[m[4].unwrap()..m[5].unwrap()])?;
        put(&mut out, off, (cs(v.0), v.1));
    }
    Some(out)
}

/// A Python dict write: replace the value in place, else append.
fn put<V>(map: &mut Vec<(i128, V)>, k: i128, v: V) {
    if let Some(e) = map.iter_mut().find(|e| e.0 == k) {
        e.1 = v;
    } else {
        map.push((k, v));
    }
}
fn get<V>(map: &[(i128, V)], k: i128) -> Option<&V> {
    map.iter().find(|e| e.0 == k).map(|e| &e.1)
}

fn narrow(t: &[char]) -> Option<(Text, i128)> {
    let s: String = t.iter().collect();
    Some(match s.as_str() {
        "s16" | "M2C_UNK16" => (cs("s16"), 2),
        "u16" => (cs("u16"), 2),
        "s8" | "M2C_UNK8" => (cs("s8"), 1),
        "u8" => (cs("u8"), 1),
        _ => return None,
    })
}

fn width(declared: &[char], statement: &[char], name: &[char], loads: &[(i128, (Text, i128))], offset: i128) -> Option<(Text, i128)> {
    if let Some(l) = get(loads, offset) {
        return Some(l.clone());
    }
    if let Some(n) = narrow(declared) {
        return Some(n);
    }
    let found = rx(&[&cs(r"\b(u16|s16|u8|s8)\s*\*")], 0).search(statement, 0);
    let whole = rx(&[&cs(r"=\s*(?:\([^()]*\)\s*)?"), name, &cs(r"\s*;")], 0).search(statement, 0).is_some();
    let ty = found.as_ref().map(|f| statement[f[2].unwrap()..f[3].unwrap()].to_vec());
    let is16 = ty.as_ref().map(|t| t[1..] == cs("16")[..]);
    if let (Some(t), true) = (&ty, whole) {
        return Some((t.clone(), if is16 == Some(true) { 2 } else { 1 }));
    }
    if whole || (ty.is_some() && is16 == Some(false)) { None } else { Some((cs("u16"), 2)) }
}

fn statement(body: &[char], at: usize) -> &[char] {
    let start = (rfind_char(body, ';', at).max(rfind_char(body, '{', at)).max(rfind_char(body, '}', at)) + 1) as usize;
    let end = (at..body.len()).find(|&i| body[i] == ';');
    &body[start.min(body.len())..end.map_or(body.len(), |e| e + 1)]
}

fn read(expr: &[char], kind: &[char], size: i128, rem: i128) -> Text {
    let shift = 8 * (4 - size - rem);
    let inner = if shift == 0 { expr.to_vec() } else { cat(&[&cs("("), expr, &cs(&format!(" >> {shift})"))]) };
    cat(&[&cs("("), kind, &cs(") "), &inner])
}

struct Decl {
    start: usize,
    end: usize,
    indent: Text,
    off: Text,
}

fn slice(t: &[char], a: usize, b: usize) -> &[char] {
    &t[a.min(t.len())..b.min(t.len())]
}

/// `variants(source, name, asm='')`: `[(family, new_source)]`; `None` when Python raises on the asm's numbers.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let loads = loads(asm)?;
    let none = Some(vec![]);
    let Some(span) = find(source, name) else { return none };
    let clean = blank(source);
    let end = span.1.min(clean.len());
    let Some(op) = clean[span.0.min(end)..end].iter().position(|&c| c == '{') else { return none };
    let opening = span.0 + op;
    let body = &clean[opening..span.1.min(clean.len())];
    let decl_re = rx(
        &[&cs(r"^([ \t]+)([A-Za-z_]\w*(?:[ \t]+\w+)?)[ \t]+((?:unksp|sp)([0-9A-F]+))(?:\[(\d+)\])?;[^\n]*\n")],
        MULTILINE,
    );
    let mut words: Vec<(i128, (Decl, i128))> = vec![];
    let mut unks: Vec<(i128, (Decl, Text))> = vec![];
    let word_types = ["s32", "u32", "M2C_UNK", "M2C_UNK32", "int"];
    for m in decl_re.find_all(body) {
        let g = |n: usize| body[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].to_vec();
        let off = num(&g(4), 16);
        let ty: Vec<char> = g(2).split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ');
        let tys: String = ty.iter().collect();
        let nm = g(3);
        let count = m[10].map(|_| num(&g(5), 10));
        let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), indent: g(1), off: g(4) };
        if nm.starts_with(&['s', 'p']) && word_types.contains(&tys.as_str()) {
            put(&mut words, off, (d, count.unwrap_or(0)));
        } else if nm.starts_with(&cs("unksp")) && count.is_none() {
            put(&mut unks, off, (d, ty));
        }
    }
    let mut reads: Vec<(usize, usize, (i128, i128), (Text, i128), i128)> = vec![];
    let mut done: Vec<i128> = vec![];
    for (off, (m, typ)) in &unks {
        let uname = cat(&[&cs("unksp"), &m.off]);
        let uses: Vec<_> = rx(&[&cs(r"(?<![\w.>])"), &uname, &cs(r"\b")], 0)
            .find_all(body)
            .into_iter()
            .map(|u| (u[0].unwrap(), u[1].unwrap()))
            .filter(|u| !(m.start <= u.0 && u.0 < m.end))
            .collect();
        let assign = rx(&[&cs(r"\s*(?:=(?!=)|[-+*/|&^]=|<<=|>>=|\+\+|--)")], 0);
        if uses.is_empty() || uses.iter().any(|u| assign.match_at(body, u.1).is_some()) {
            continue;
        }
        let base = off & !3;
        let slot = words.iter().find_map(|(o, (_, c))| {
            let d = base - o;
            if d >= 0 && d % 4 == 0 && d / 4 < (*c).max(1) { Some((*o, d / 4)) } else { None }
        });
        let Some(slot) = slot else { continue };
        let mut found = vec![];
        for u in &uses {
            let Some(wide) = width(typ, statement(body, u.0), &uname, &loads, *off) else { return none };
            if off % wide.1 != 0 {
                return none;
            }
            found.push((u.0, u.1, slot, wide, off - base));
        }
        reads.extend(found);
        if !done.contains(off) {
            done.push(*off);
        }
    }
    if reads.is_empty() {
        return none;
    }
    let mut assigned: Vec<i128> = vec![];
    let stripped = sub(&decl_re, body, &[]);
    for (off, (m, count)) in &words {
        let nm = cat(&[&cs(r"(?<![\w.>])sp"), &m.off, &cs(r"\b")]);
        let s1 = rx(&[&nm, &cs(r"(?:\[[^\]]*\])?\s*=(?!=)")], 0).search(body, 0).is_some();
        let s2 = rx(&[&cs(r"(?&)\s*"), &nm], 0).search(body, 0).is_some();
        let s3 = *count != 0 && rx(&[&nm, &cs(r"(?!\s*\[)")], 0).search(&stripped, 0).is_some();
        if s1 || s2 || s3 {
            assigned.push(*off);
        }
    }
    if assigned.is_empty() {
        return none;
    }
    let mut used: Vec<i128> = reads.iter().map(|r| r.2 .0).collect();
    used.sort();
    used.dedup();
    let mut scalars: Vec<i128> = words.iter().filter(|(_, (_, c))| *c == 0).map(|(o, _)| *o).collect();
    scalars.sort();
    let mut run: Vec<i128> = vec![];
    let count_of = |o: i128| get(&words, o).unwrap().1;
    if used.iter().any(|&o| count_of(o) == 0) {
        let (mut lo, mut hi) = (used[0], *used.last().unwrap());
        while scalars.contains(&(lo - 4)) { lo -= 4; }
        while scalars.contains(&(hi + 4)) { hi += 4; }
        let mut o = lo;
        while o <= hi {
            if scalars.contains(&o) { run.push(o); }
            o += 4;
        }
        if used.iter().any(|o| run.contains(o) && count_of(*o) != 0) {
            return none;
        }
    }
    if !run.iter().chain(used.iter()).any(|o| assigned.contains(o)) {
        return none;
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for (style, family) in [("cast", FAMILY), ("view", FAMILY_VIEW)] {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut elem: Vec<(i128, (Text, usize))> = vec![];
        if !run.is_empty() {
            let buf = cs(&format!("sp{:X}", run[0]));
            for (i, o) in run.iter().enumerate() {
                elem.push((*o, (buf.clone(), i)));
            }
            for o in &run {
                let m = &get(&words, *o).unwrap().0;
                let rep = if *o == run[0] {
                    cat(&[&m.indent, &cs(&format!("s32 ")), &buf, &cs(&format!("[{}];\n", run.len()))])
                } else {
                    vec![]
                };
                edits.push((opening + m.start, opening + m.end, rep));
            }
            for o in &run {
                let m = &get(&words, *o).unwrap().0;
                let idx = get(&elem, *o).unwrap();
                for u in rx(&[&cs(r"(?<![\w.>])sp"), &m.off, &cs(r"\b(?!\s*\[)")], 0).find_all(body) {
                    let (us, ue) = (u[0].unwrap(), u[1].unwrap());
                    if !(m.start <= us && us < m.end) {
                        edits.push((opening + us, opening + ue, cat(&[&idx.0, &cs(&format!("[{}]", idx.1))])));
                    }
                }
            }
        }
        for o in &done {
            let m = &get(&unks, *o).unwrap().0;
            edits.push((opening + m.start, opening + m.end, vec![]));
        }
        let mut aborted = false;
        for (us, ue, (o, i), (kind, size), rem) in &reads {
            let (m, count) = get(&words, *o).map(|w| (&w.0, w.1)).unwrap();
            let (buf, idx, word);
            if let (Some(e), true) = (get(&elem, *o), count == 0) {
                buf = e.0.clone();
                idx = e.1 as i128;
                word = cat(&[&buf, &cs(&format!("[{idx}]"))]);
            } else if count != 0 {
                buf = cat(&[&cs("sp"), &m.off]);
                idx = *i;
                word = cat(&[&buf, &cs(&format!("[{i}]"))]);
            } else {
                return none;
            }
            let text = if style == "view" {
                if *size != 2 || rem & 1 != 0 {
                    aborted = true;
                    break;
                }
                cat(&[&cs("(("), kind, &cs(" *) "), &buf, &cs(&format!(")[{}]", 2 * idx + rem / 2))])
            } else {
                read(&word, kind, *size, *rem)
            };
            edits.push((opening + us, opening + ue, text));
        }
        if aborted {
            continue;
        }
        edits.sort();
        edits.dedup();
        let mut text = source.to_vec();
        for (a, b, rep) in edits.iter().rev() {
            text = cat(&[slice(&text, 0, *a), rep, slice(&text, *b, text.len())]);
        }
        if text != source && out.iter().all(|(_, t)| *t != text) {
            out.push((cs(family), text));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_word_half_read.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(variants(&text(a[0]), &text(a[1]), &asm).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
#[allow(dead_code)]
fn _s(x: &[char]) -> &[char] {
    strip(x)
}
