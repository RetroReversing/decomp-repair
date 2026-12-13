//! frame_tail_spill_unwrap.py: the trailing scalar members of a hand-built frame struct, written as plain locals.
//! `variants` answers `None` (keep the Python) only when a pad array's count does not fit 128 bits.
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

const FAMILY: &str = "frame_tail_spill_unwrap";
const LIMIT: usize = 12;
const REACH: usize = 4;
const ID: &str = r"[A-Za-z_]\w*";

fn struct_rx() -> Regex {
    rx(&[&cs(&format!(r"^(?P<indent>[ \t]*)struct \{{[ \t]*\n(?P<body>(?:[^{{}}]*\n)*?)(?P=indent)\}} (?P<name>{ID});[ \t]*\n")),], MULTILINE)
}

fn member_rx() -> Regex {
    rx(&[&cs(&format!(
        r"^(?P<indent>[ \t]*)(?P<type>(?:unsigned |signed )?{ID}(?:\s*\*+)?)\s*(?P<field>{ID})(?P<array>\s*\[\s*(?P<count>\d+)\s*\])?\s*;[ \t]*$"
    ))], 0)
}

struct Member {
    line: Vec<char>,
    indent: String,
    typ: String,
    field: String,
    array: bool,
    count: Vec<char>,
}

fn grp(t: &[char], c: &[Option<usize>], n: usize) -> Option<Vec<char>> {
    match (c[2 * n], c[2 * n + 1]) { (Some(a), Some(b)) => Some(t[a..b].to_vec()), _ => None }
}
fn st(v: &[char]) -> String { v.iter().collect() }

fn members(body: &[char], mrx: &Regex) -> Option<Vec<Member>> {
    let mut end = body.len();
    while end > 0 && body[end - 1] == '\n' { end -= 1; }
    let mut out = vec![];
    for line in body[..end].split(|c| *c == '\n') {
        let c = mrx.match_at(line, 0)?;
        let typ = st(&grp(line, &c, 2)?);
        if typ.starts_with("struct") || typ == "union" { return None; }
        out.push(Member {
            line: line.to_vec(),
            indent: st(&grp(line, &c, 1)?),
            typ,
            field: st(&grp(line, &c, 3)?),
            array: c[8].is_some(),
            count: grp(line, &c, 5).unwrap_or_default(),
        });
    }
    Some(out)
}


fn rstrip(s: &str) -> &str { s.trim_end_matches(|c: char| crate::scan::py_isspace(c)) }

/// `None`: a pad count too large for 128 bits.
pub fn variants(source: &[char], _name: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let mrx = member_rx();
    let mut result: Vec<(String, Vec<char>)> = vec![];
    for fc in struct_rx().find_all(source) {
        let ms = match members(&grp(source, &fc, 2).unwrap(), &mrx) {
            Some(m) if !m.is_empty() => m,
            _ => continue,
        };
        let (fstart, fend) = (fc[0].unwrap(), fc[1].unwrap());
        let finder = st(&grp(source, &fc, 1).unwrap());
        let name = grp(source, &fc, 3).unwrap();
        let rest = &source[fend..];
        let ne = escape(&name);
        let mut tail: Vec<usize> = vec![];
        let mut k = ms.len() as isize - 1;
        while k >= 0 && tail.len() < REACH {
            let m = &ms[k as usize];
            if m.array {
                if !m.field.starts_with("pad") { break; }
                k -= 1;
                continue;
            }
            let addr = rx(&[&cs(r"(?&)\s*\(?\s*"), &ne, &cs(r"\."), &escape(&cs(&m.field)), &cs(r"\b")], 0);
            if addr.search(rest, 0).is_some() { break; }
            tail.push(k as usize);
            k -= 1;
        }
        for count in 1..=tail.len() {
            let first = tail[count - 1];
            let keep = &ms[..first];
            let moved: Vec<&Member> = ms[first..].iter().filter(|m| !m.array).collect();
            let pad_at: isize = match keep.last() {
                Some(l) if l.array && l.field.starts_with("pad") => keep.len() as isize - 1,
                _ => -1,
            };
            let mut hay: Vec<char> = source[..fstart].to_vec();
            hay.extend_from_slice(rest);
            let used = moved.iter().any(|m| {
                rx(&[&cs(r"(?<![.\w])"), &escape(&cs(&m.field)), &cs(r"\b")], 0).search(&hay, 0).is_some()
            });
            if used { continue; }
            for shrink in [0i128, 4, 8] {
                let mut lines: Vec<Vec<char>> = keep.iter().map(|m| m.line.clone()).collect();
                if shrink != 0 {
                    if pad_at < 0 { continue; }
                    let pad = &keep[pad_at as usize];
                    let n: i128 = st(&pad.count).parse().ok()?;
                    let size = n - shrink;
                    if size <= 0 { continue; }
                    lines[pad_at as usize] = cs(&format!("{}{} {}[{}];", pad.indent, pad.typ, pad.field, size));
                }
                let mut declared = String::new();
                for m in &moved {
                    if !m.typ.ends_with('*') {
                        declared.push_str(&format!("{finder}{} {};\n", rstrip(&m.typ), m.field));
                    } else {
                        declared.push_str(&format!("{finder}{}{};\n", rstrip(&m.typ), m.field));
                    }
                }
                let mut head = format!("{finder}struct {{\n");
                for l in &lines { head.push_str(&st(l)); head.push('\n'); }
                head.push_str(&format!("{finder}}} {};\n", st(&name)));
                head.push_str(&declared);
                let mut body: Vec<char> = rest.to_vec();
                for m in &moved {
                    let r = rx(&[&cs(r"\b"), &ne, &cs(r"\."), &escape(&cs(&m.field)), &cs(r"\b")], 0);
                    let mut out = vec![];
                    let mut last = 0;
                    for c in r.find_all(&body) {
                        out.extend_from_slice(&body[last..c[0].unwrap()]);
                        out.extend(m.field.chars());
                        last = c[1].unwrap();
                    }
                    out.extend_from_slice(&body[last..]);
                    body = out;
                }
                let mut text: Vec<char> = source[..fstart].to_vec();
                text.extend(head.chars());
                text.extend(body);
                result.push((FAMILY.to_string(), text));
            }
        }
        break;
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_tail_spill_unwrap.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
