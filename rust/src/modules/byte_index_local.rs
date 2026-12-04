//! byte_index_local.py: a scaled slot index read by several array lookups, kept in a local. Complete
//! (`None` only when Python would raise on a subscript scale too large to be one of 2, 4, 8, 16: never, handled).
use super::integer_repair_support::{edit, view, IDENT};
use super::line_scan::lines;
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::grp;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "byte_index_local";
const LIMIT: usize = 6;
const KEYWORDS: &[&str] = &["return", "if", "else", "for", "while", "do", "switch", "goto", "break", "continue", "case", "default"];

fn num(t: &[char]) -> Option<u128> {
    let s: String = t.iter().collect();
    s.parse::<u128>().ok()
}

fn is_ws(c: char) -> bool {
    crate::scan::py_isspace(c)
}

fn split_last(t: &[char]) -> Option<&[char]> {
    t.split(|&c| is_ws(c)).filter(|p| !p.is_empty()).last()
}

fn trim(t: &[char]) -> Text {
    let a = t.iter().take_while(|&&c| is_ws(c)).count();
    let b = t.len() - t[a..].iter().rev().take_while(|&&c| is_ws(c)).count();
    t[a..b.max(a)].to_vec()
}

fn kw(t: &[char]) -> bool {
    KEYWORDS.iter().any(|k| t == &cs(k)[..])
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let ty = format!(r"(?:(?:unsigned|signed|const|register)\s+)*{IDENT}");
    let decl_init = re(&format!(r"^([ \t]*)({ty})([ \t]*\*+[ \t]*|[ \t]+)({IDENT})[ \t]*=[ \t]*([^;{{}}]+);[ \t]*$"));
    let decl_plain = re(&format!(r"^([ \t]*)({ty})([ \t]*\*+[ \t]*|[ \t]+)({IDENT})[ \t]*;[ \t]*$"));
    let assign = re(&format!(r"^([ \t]*)({IDENT})[ \t]*=[ \t]*([^;{{}}]+);[ \t]*$"));
    let call = re(&format!(
        r"(?<![(\w])(?!(?:s|u)(?:8|16|32|64)\b|int\b|char\b|short\b|long\b|unsigned\b)({IDENT})\s*\("
    ));
    let scaled_re = re(&format!(r"\[\s*({IDENT})\s*(?:\*\s*(\d+)|<<\s*(\d+))\s*\]"));
    let body = lines(&part, source);
    let mut found: Vec<((Text, u128), Vec<(usize, usize)>)> = vec![];
    for hit in finditer(&scaled_re, &part.clean, part.opening, part.end) {
        let k = match (grp(&part.clean, &hit, 2), grp(&part.clean, &hit, 3)) {
            (Some(k), _) => num(k),
            (None, Some(n)) => num(n).and_then(|n| if n < 8 { Some(1u128 << n) } else { Some(1 << 8) }),
            _ => None,
        };
        let Some(k) = k else { continue };
        if ![2, 4, 8, 16].contains(&k) {
            continue;
        }
        let v = grp(&part.clean, &hit, 1).unwrap().to_vec();
        let span = (hit[0].unwrap(), hit[1].unwrap());
        match found.iter_mut().find(|(key, _)| key.0 == v && key.1 == k) {
            Some(e) => e.1.push(span),
            None => found.push(((v, k), vec![span])),
        }
    }
    let mut out = vec![];
    for ((var, k), hits) in &found {
        if hits.len() < 2 {
            continue;
        }
        let e: String = escape(var).iter().collect();
        let assigns = re(&format!(
            r"(?<![\w.]){e}\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|(?<![\w.])(?:\+\+|--)\s*{e}\b|\b{e}\s*(?:\+\+|--)"
        ))
        .find_all(slice(&part.clean, part.opening, part.end))
        .len();
        let (mut at, mut decl_type, mut plain_decl): (Option<usize>, Option<Text>, Option<usize>) = (None, None, None);
        for (n, line) in body.iter().enumerate() {
            if let Some(m) = decl_init.match_at(&line.text, 0) {
                if grp(&line.text, &m, 4).unwrap() == &var[..] && !split_last(grp(&line.text, &m, 2).unwrap()).map_or(false, |w| kw(w)) && assigns == 1 {
                    at = Some(n);
                    decl_type = Some(trim(grp(&line.text, &m, 2).unwrap()));
                    break;
                }
            }
            if let Some(m) = decl_plain.match_at(&line.text, 0) {
                if grp(&line.text, &m, 4).unwrap() == &var[..] && assigns == 1 {
                    plain_decl = Some(n);
                    decl_type = Some(trim(grp(&line.text, &m, 2).unwrap()));
                }
            }
            if let Some(m) = assign.match_at(&line.text, 0) {
                if grp(&line.text, &m, 2).unwrap() == &var[..] && plain_decl.is_some() && assigns == 1 {
                    at = Some(n);
                    break;
                }
            }
        }
        let (Some(at), Some(decl_type)) = (at, decl_type) else { continue };
        if decl_type.contains(&'*') {
            continue;
        }
        let mut end = at;
        while end + 1 < body.len() {
            let nxt = &body[end + 1].text;
            let (nm, expr) = if let Some(m) = decl_init.match_at(nxt, 0) {
                (grp(nxt, &m, 4).unwrap().to_vec(), grp(nxt, &m, 5).unwrap().to_vec())
            } else if let Some(m) = assign.match_at(nxt, 0) {
                (grp(nxt, &m, 2).unwrap().to_vec(), grp(nxt, &m, 3).unwrap().to_vec())
            } else {
                break;
            };
            if call.search(&expr, 0).is_some() || nm == *var || kw(&nm) {
                break;
            }
            end += 1;
        }
        let mut scaled = var.clone();
        scaled.extend(cs("_scaled"));
        let se: String = escape(&scaled).iter().collect();
        if re(&format!(r"\b{se}\b")).search(&part.clean, 0).is_some() {
            continue;
        }
        let indent: Text = body[at].text.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let kn = k.to_string();
        let mut edits: Vec<Edit> = vec![];
        let mut insert = indent.clone();
        if let Some(p) = plain_decl {
            insert.extend_from_slice(&scaled);
            insert.extend(cs(" = "));
            insert.extend_from_slice(var);
            insert.extend(cs(" * "));
            insert.extend(cs(&kn));
            insert.extend(cs(";\n"));
            let mut d = indent.clone();
            d.extend_from_slice(&decl_type);
            d.push(' ');
            d.extend_from_slice(&scaled);
            d.extend(cs(";\n"));
            edits.push((body[p].end, body[p].end, d));
        } else {
            insert.extend_from_slice(&decl_type);
            insert.push(' ');
            insert.extend_from_slice(&scaled);
            insert.extend(cs(" = "));
            insert.extend_from_slice(var);
            insert.extend(cs(" * "));
            insert.extend(cs(&kn));
            insert.extend(cs(";\n"));
        }
        edits.push((body[end].end, body[end].end, insert));
        let after = body[end].end;
        let mut count = 0;
        for &(s, e) in hits {
            if s >= after {
                let mut r = vec!['['];
                r.extend_from_slice(&scaled);
                r.push(']');
                edits.push((s, e, r));
                count += 1;
            }
        }
        if count < 2 {
            continue;
        }
        out.push((FAMILY.to_string(), edit(source, &edits)));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_index_local.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
