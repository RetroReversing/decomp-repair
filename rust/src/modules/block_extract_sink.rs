//! block_extract_sink.py: a load-and-store scope with other statements inside it, opened after them. Complete for
//! every argument (`arch` is `None` when the Python's argument is `None`; anything but `mips` answers nothing).
use super::csource::find;
use super::integer_repair_support::view;
use super::pattern_repairs::{close, finditer, re, slice};
use super::wave3_m_util::{fullmatch, grp, rstrip, strip, sub};
use super::{cs, escape};

const FAMILY: &str = "block_extract_sink";
const LIMIT: usize = 9;
const ID: &str = r"[A-Za-z_]\w*";
const TYPE: &str = r"(?:(?:unsigned|signed|const)\s+)*[A-Za-z_]\w*(?:\s*\*+)?";

type Span = (usize, usize);

fn statements(clean: &[char], start: usize, end: usize) -> Option<Vec<Span>> {
    let (mut spans, mut at) = (vec![], start);
    while at < end {
        if strip(slice(clean, at, end)).is_empty() {
            break;
        }
        let semicolon = (at..end.min(clean.len())).find(|&i| clean[i] == ';')?;
        if slice(clean, at, semicolon).iter().any(|&c| c == '{' || c == '}') {
            return None;
        }
        spans.push((at, semicolon + 1));
        at = semicolon + 1;
    }
    Some(spans)
}

/// `_plain(statement)`: the statement is `name = value;` with no dereference or call in the value.
fn plain(statement: &[char]) -> bool {
    let Some(hit) = fullmatch(&[&cs(&format!(r"\s*({ID})\s*=(?!=)\s*([^;]+);\s*"))], 0, statement) else { return false };
    let value = grp(statement, &hit, 2).unwrap();
    let squeezed = sub(&re(r"\s+"), &[], value, 0);
    if re(r"(?:^|[^\w)\]])\*|->|\[").search(&squeezed, 0).is_some() {
        return false;
    }
    let stripped = sub(&re(r"\([^()]*\)\s*(?=[\w(])"), &[], value, 0);
    re(&format!(r"\b{ID}\s*\(\s*[^)]*\)")).search(&stripped, 0).is_none()
}

fn word(w: &[char]) -> crate::pyre::Regex {
    re(&format!(r"\b{}\b", w.iter().collect::<String>()))
}

pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>) -> Vec<(String, Vec<char>)> {
    let part = if find(source, name).is_some() && arch == Some(&cs("mips")[..]) { view(source, name) } else { None };
    let Some(part) = part else { return vec![] };
    let clean = &part.clean;
    let mut out: Vec<(String, Vec<char>)> = vec![];
    let region = slice(clean, part.opening + 1, part.end.saturating_sub(1));
    for brace in finditer(&re(r"\{"), region, 0, region.len()) {
        let opening = part.opening + 1 + brace[0].unwrap();
        let before = rstrip(&clean[..opening]);
        if before.is_empty() || !";{}".contains(*before.last().unwrap()) {
            continue;
        }
        let closing = match close(clean, opening, '{', '}') {
            Some(c) if c != 0 => c,
            _ => continue,
        };
        let Some(spans) = statements(clean, opening + 1, closing - 1) else { continue };
        if spans.len() < 2 {
            continue;
        }
        let first_text = slice(clean, spans[0].0, spans[0].1);
        let last_text = slice(clean, spans[spans.len() - 1].0, spans[spans.len() - 1].1);
        let first = fullmatch(&[&cs(&format!(r"\s*({TYPE})\s+({ID})\s*=(?!=)\s*([^;]+);\s*"))], 0, first_text);
        let last = fullmatch(&[&cs(&format!(r"\s*([^;=]+?)\s*=(?!=)\s*({ID})\s*;\s*"))], 0, last_text);
        let (Some(first), Some(last)) = (first, last) else { continue };
        if grp(last_text, &last, 2) != grp(first_text, &first, 2) {
            continue;
        }
        let local = grp(first_text, &first, 2).unwrap().to_vec();
        let lw = word(&local);
        let middle = &spans[1..spans.len() - 1];
        if middle.iter().any(|&(a, b)| !plain(slice(clean, a, b)) || lw.search(slice(clean, a, b), 0).is_some()) {
            continue;
        }
        let target = grp(last_text, &last, 1).unwrap();
        let root = re(&format!(r"\s*\*?\s*\(*\s*(?:\([^)]*\)\s*)?\(*\s*({ID})")).match_at(target, 0);
        // the statements after the scope, up to the end of the block that holds it
        let mut stop = opening;
        let mut depth = 0i64;
        for at in closing..part.end {
            if clean[at] == '{' {
                depth += 1;
            } else if clean[at] == '}' {
                if depth == 0 {
                    stop = at;
                    break;
                }
                depth -= 1;
            }
        }
        let after = if stop > opening { statements(clean, closing, stop) } else { None }.unwrap_or_default();
        let mut taken: Vec<Span> = vec![];
        for &(a, b) in &after {
            let st = slice(clean, a, b);
            let root_hit = match &root {
                Some(r) => {
                    let rt: String = escape(grp(target, r, 1).unwrap()).iter().collect();
                    re(&format!(r"\b{rt}\b")).search(st, 0).is_some()
                }
                None => false,
            };
            if !plain(st) || lw.search(st, 0).is_some() || root_hit || taken.len() >= 3 {
                break;
            }
            taken.push((a, b));
        }
        let indent = re(r"[ \t]*$").search(&source[..opening], 0).map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).unwrap();
        let mut pad = indent.clone();
        pad.extend(cs("  "));
        let text = |spans_: &[Span]| -> Vec<char> {
            let mut t = vec![];
            for &(a, b) in spans_ {
                t.push('\n');
                t.extend_from_slice(&indent);
                t.extend_from_slice(strip(&source[a..b]));
            }
            t
        };
        let mut scope_only = cs("\n");
        scope_only.extend_from_slice(&indent);
        scope_only.extend(cs("{\n"));
        scope_only.extend_from_slice(&pad);
        scope_only.extend_from_slice(strip(&source[spans[0].0..spans[0].1]));
        scope_only.push('\n');
        scope_only.extend_from_slice(&pad);
        let ll = spans[spans.len() - 1];
        scope_only.extend_from_slice(strip(&source[ll.0..ll.1]));
        scope_only.push('\n');
        scope_only.extend_from_slice(&indent);
        scope_only.push('}');
        let block = &source[opening..closing];
        let head_len = source[..opening].iter().rposition(|&c| c != ' ' && c != '\t').map_or(0, |p| p + 1);
        let head = &source[..head_len];
        let mut children: Vec<(Vec<char>, usize)> = vec![];
        if !middle.is_empty() && !taken.is_empty() {
            let mut b = text(middle);
            b.extend(text(&taken));
            b.extend_from_slice(&scope_only);
            children.push((b, taken[taken.len() - 1].1));
        }
        if !taken.is_empty() {
            let mut b = text(&taken);
            b.push('\n');
            b.extend_from_slice(&indent);
            b.extend_from_slice(block);
            children.push((b, taken[taken.len() - 1].1));
        }
        if !middle.is_empty() {
            let mut b = text(middle);
            b.extend_from_slice(&scope_only);
            children.push((b, closing));
        }
        for (body, end_of) in children {
            let mut t = head.to_vec();
            let skip = body.iter().position(|&c| c != '\n').unwrap_or(body.len());
            t.extend_from_slice(&body[skip..]);
            t.extend_from_slice(slice(source, end_of, source.len()));
            out.push((FAMILY.to_string(), t));
        }
        out.retain(|(_, c)| c != source);
        if out.len() >= LIMIT {
            break;
        }
    }
    let mut dedup: Vec<(String, Vec<char>)> = vec![];
    for o in out {
        if !dedup.contains(&o) {
            dedup.push(o);
        }
    }
    dedup.truncate(LIMIT);
    dedup
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "block_extract_sink.variants" => {
            let arch = match a.get(2) {
                None => Some(cs("mips")),
                Some(&"none") => None,
                Some(x) => Some(text(x)),
            };
            Some(list(&variants(&text(a[0]), &text(a[1]), arch.as_deref()), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
