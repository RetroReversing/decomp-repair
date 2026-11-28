//! record_field_array.py: parallel `D_XXXXXXXX` tables read through one stepped byte offset, written as one array of
//! records indexed by the counter. `variants` answers `None` ("keep the Python") only where Python raises: a step
//! constant with a leading-zero decimal spelling (`int(k, 0)`) or one over 128 bits.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, py_int, re, re_m, slice, splice, Edit};
use super::wave3_m_util::{find_ch, int0, rfind_ch, strip, sub};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "record_field_array";
const IDENT: &str = r"[A-Za-z_]\w*";
const SIZES: [(&str, usize); 11] = [("s8", 1), ("u8", 1), ("char", 1), ("s16", 2), ("u16", 2), ("short", 2), ("s32", 4), ("u32", 4), ("int", 4), ("f32", 4), ("float", 4)];

fn size_of(t: &str) -> Option<usize> {
    SIZES.iter().find(|(k, _)| *k == t).map(|x| x.1)
}

fn loop_of(clean: &[char], at: usize, start: usize, end: usize) -> Option<(usize, usize, usize)> {
    let mut best: Option<(usize, usize, usize)> = None;
    let region = slice(clean, start, end);
    for m in re(r"\b(for|while|do)\b").find_all(region) {
        let head = start + m[0].unwrap();
        let kind: String = region[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let body;
        if kind == "do" {
            let Some(b) = find_ch(clean, '{', head, clean.len()) else { continue };
            if !strip(slice(clean, head + 2, b)).is_empty() {
                continue;
            }
            body = b;
        } else {
            let Some(paren) = find_ch(clean, '(', head, clean.len()) else { continue };
            let Some(stop) = close(clean, paren, '(', ')').filter(|&s| s != 0) else { continue };
            let mut b = stop;
            while b < end && py_isspace(clean[b]) {
                b += 1;
            }
            if b >= end || clean[b] != '{' {
                continue;
            }
            body = b;
        }
        let tail = close(clean, body, '{', '}').filter(|&t| t != 0);
        if let Some(tail) = tail {
            if body < at && at < tail && best.map_or(true, |b| body > b.1) {
                best = Some((head, body, tail));
            }
        }
    }
    best
}

fn read_pattern(off: &str) -> String {
    format!(
        r"\*\s*\(\(\s*([A-Za-z_]\w*)\s*\*\s*\)\s*\(\(\(\s*char\s*\*\s*\)\s*\(\s*&\s*(D_[0-9A-Fa-f]{{8}})\s*\)\s*\)\s*\+\s*{off}\s*\)\s*\)"
    )
}

fn pyhex(t: &[char]) -> usize {
    py_int(t, 16).unwrap() as usize
}

/// `variants(source, name, header='')`; `None`: Python raises (see the module doc).
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span.0, span.1) else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return Some(vec![]) };
    let mut out = vec![];
    let region = slice(&clean, opening, end);
    let step_re = re_m(&format!(r"^[ \t]*({IDENT})\s*\+=\s*(0[xX][0-9A-Fa-f]+|\d+)\s*;[ \t]*\n"));
    for step in step_re.find_all(region) {
        let off: Text = region[step[2].unwrap()..step[3].unwrap()].to_vec();
        let size = int0(&region[step[4].unwrap()..step[5].unwrap()]).ok()??;
        let size = size as usize;
        let at = opening + step[0].unwrap();
        let Some((head, body, tail)) = loop_of(&clean, at, opening, end) else { continue };
        let o: String = escape(&off).iter().collect();
        let reads = re(&read_pattern(&o)).find_all(region);
        let uses = re(&format!(r"(?<![\w.>]){o}\b")).find_all(region);
        let init = re(&format!(r"(?<![\w.>]){o}\s*=\s*0\s*[;,)]")).find_all(region);
        let decls = re_m(&format!(r"^[ \t]*(?:register[ \t]+)?[A-Za-z_]\w*[ \t]+{o}[ \t]*;")).find_all(region);
        if init.len() != 1 || uses.len() != reads.len() + 2 + decls.len() || reads.len() < 2 {
            continue;
        }
        if !reads.iter().all(|r| body < opening + r[0].unwrap() && opening + r[0].unwrap() < tail) {
            continue;
        }
        // fields: address -> types (insertion order irrelevant: only the sorted layout and single-type check are used)
        let mut fields: Vec<(usize, Vec<Text>)> = vec![];
        for r in &reads {
            let addr = pyhex(&region[r[4].unwrap() + 2..r[5].unwrap()]);
            let ty = region[r[2].unwrap()..r[3].unwrap()].to_vec();
            match fields.iter_mut().find(|f| f.0 == addr) {
                Some(f) => {
                    if !f.1.contains(&ty) {
                        f.1.push(ty)
                    }
                }
                None => fields.push((addr, vec![ty])),
            }
        }
        if fields.len() < 2 || fields.iter().any(|f| f.1.len() != 1) {
            continue;
        }
        let base = fields.iter().map(|f| f.0).min().unwrap();
        let mut layout: Vec<(usize, String)> = fields.iter().map(|f| (f.0 - base, f.1[0].iter().collect())).collect();
        layout.sort();
        if layout.iter().any(|(o, t)| match size_of(t) {
            None => true,
            Some(sz) => o % sz != 0 || o + sz > size,
        }) {
            continue;
        }
        let align = layout.iter().map(|(_, t)| size_of(t).unwrap()).max().unwrap();
        if size % align != 0 {
            continue;
        }
        let head_text = slice(&clean, head, body);
        let mut counter: Option<Text> = None;
        let counter_pat = format!(r"(?:\+\+\s*({IDENT})|({IDENT})\s*(?:\+\+|\+=\s*1[uU]?))\s*");
        let for_pat = format!(r"\s*{counter_pat}");
        if head_text.starts_with(&cs("for")) {
            let open = find_ch(&clean, '(', head, clean.len()).unwrap();
            let inner = slice(&clean, open + 1, body);
            let upto = inner.iter().rposition(|&c| c == ')').unwrap_or(inner.len());
            let parts: Vec<&[char]> = inner[..upto].split(|&c| c == ';').collect();
            if parts.len() == 3 {
                if let Some(m) = super::wave3_m_util::fullmatch(&[&cs(&for_pat)], 0, parts[2]) {
                    let pick = |k: usize| -> Option<Text> { match (m[2 * k], m[2 * k + 1]) { (Some(a), Some(b)) => Some(parts[2][a..b].to_vec()), _ => None } };
                    counter = pick(1).or_else(|| pick(2));
                }
            }
        } else {
            let body_region = slice(&clean, body, tail);
            if let Some(m) = re_m(&format!(r"^[ \t]*{counter_pat};")).find_all(body_region).first() {
                let pick = |k: usize| -> Option<Text> { match (m[2 * k], m[2 * k + 1]) { (Some(a), Some(b)) => Some(body_region[a..b].to_vec()), _ => None } };
                counter = pick(1).or_else(|| pick(2));
            }
        }
        let Some(counter) = counter.filter(|c| !c.is_empty() && *c != off) else { continue };
        let cn: String = escape(&counter).iter().collect();
        if re(&format!(r"(?<![\w.>]){cn}\s*=\s*0\s*[;,]")).search(slice(&clean, opening, body), 0).is_none() {
            continue;
        }
        let symbol = format!("D_{base:08X}");
        if re(&format!(r"\b{symbol}\b")).search(&blank(header), 0).is_some() {
            continue;
        }
        let outside = re(&format!(r"\b{symbol}\b"))
            .find_all(&clean)
            .into_iter()
            .filter(|m| !reads.iter().any(|r| opening + r[0].unwrap() <= m[0].unwrap() && m[0].unwrap() < opening + r[1].unwrap()))
            .count();
        let decl_re = re_m(&format!(r"^[ \t]*extern\s+[A-Za-z_][\w \t]*?\b{symbol}\s*;[ \t]*\n"));
        let declared = decl_re.find_all(&clean);
        if outside != declared.len() || declared.len() > 1 {
            continue;
        }
        let record = format!("Rec_{symbol}");
        let (mut members, mut cursor): (Vec<String>, usize) = (vec![], 0);
        for (o, t) in &layout {
            if *o > cursor {
                members.push(format!("char pad_{cursor:X}[{}];", o - cursor));
            }
            members.push(format!("{t} x_{o:X};"));
            cursor = o + size_of(t).unwrap();
        }
        if cursor < size {
            members.push(format!("char pad_{cursor:X}[{}];", size - cursor));
        }
        let typedef = cs(&format!("typedef struct {{ {} }} {record};\nextern {record} {symbol}[];\n", members.join(" ")));
        let mut edits: Vec<Edit> = reads
            .iter()
            .map(|r| {
                let addr = pyhex(&region[r[4].unwrap() + 2..r[5].unwrap()]);
                (opening + r[0].unwrap(), opening + r[1].unwrap(), cs(&format!("{symbol}[{cn}].x_{:X}", addr - base)))
            })
            .collect();
        edits.push((at, opening + step[1].unwrap(), vec![]));
        let first = &init[0];
        let (a, b) = (opening + first[0].unwrap(), opening + first[1].unwrap());
        let line_start = rfind_ch(&clean, '\n', 0, a).map_or(0, |p| p + 1);
        if clean[b - 1] == ';' && strip(slice(&clean, line_start, a)).is_empty() {
            edits.push((line_start, b + if clean.get(b) == Some(&'\n') { 1 } else { 0 }, vec![]));
        } else if clean[b - 1] == ',' {
            let ws = clean[b..].iter().take_while(|&&c| py_isspace(c)).count();
            edits.push((a, b + ws, vec![]));
        } else {
            let Some(before) = rfind_ch(&clean, ',', 0, a) else { continue };
            if slice(&clean, before, a).iter().any(|&c| !matches!(c, ',' | ' ' | '\t')) {
                continue;
            }
            edits.push((before, b - 1, vec![]));
        }
        edits.sort();
        edits.reverse();
        let mut text = splice(source.to_vec(), &edits);
        if !declared.is_empty() {
            text = sub(&decl_re, &typedef, &text, 1);
        } else {
            let mut t = text[..span.0].to_vec();
            t.extend_from_slice(&typedef);
            t.extend_from_slice(&text[span.0..]);
            text = t;
        }
        out.push((cs(FAMILY), text));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_field_array.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            })
        }
        _ => None,
    }
}
