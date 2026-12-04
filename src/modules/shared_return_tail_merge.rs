//! shared_return_tail_merge.py: an early exit repeating the function's last statements, written once after an inverted test.
//! `variants` is complete for every argument the Python accepts (`arch` `None` is "not mips").
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, lstrip, re, re_m, rstrip, slice, slice_from};
use super::cs;

const FAMILY: &str = "shared_return_tail_merge";
const LIMIT: usize = 6;
type Text = Vec<char>;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_norm`: the text without whitespace, one helper's numbered copies (`inline_fn2`) written as one.
fn norm(text: &[char]) -> Text {
    let squeezed: Text = text.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
    let rx = re(r"\binline_fn\d+");
    let mut out = vec![];
    let mut at = 0;
    for m in finditer(&rx, &squeezed, 0, squeezed.len()) {
        out.extend_from_slice(&squeezed[at..m[0].unwrap()]);
        out.extend(cs("inline_fn"));
        at = m[1].unwrap();
    }
    out.extend_from_slice(&squeezed[at..]);
    out
}

/// `_invert`: the negation of an if-condition.
fn invert(condition: &[char]) -> Text {
    let text = strip(condition);
    let (mut masked, mut depth) = (vec![], 0i64);
    for &ch in text {
        depth += (ch == '(' || ch == '[') as i64;
        masked.push(if depth != 0 { ' ' } else { ch });
        depth -= (ch == ')' || ch == ']') as i64;
    }
    let bang = || {
        let mut o = cs("!(");
        o.extend_from_slice(text);
        o.push(')');
        o
    };
    if re(r"&&|\|\||\?|(?<![=!<>])=(?!=)").search(&masked, 0).is_some() {
        return bang();
    }
    let hits = finditer(&re(r"==|!=|<=|>=|(?<![<>-])<(?![<=])|(?<![<>-])>(?![>=])"), &masked, 0, masked.len());
    if hits.len() != 1 {
        return bang();
    }
    let (s, e) = (hits[0][0].unwrap(), hits[0][1].unwrap());
    let op: String = text[s..e].iter().collect();
    let swap = match op.as_str() {
        "==" => "!=",
        "!=" => "==",
        "<=" => ">",
        ">=" => "<",
        "<" => ">=",
        _ => "<=",
    };
    let mut o = rstrip(&text[..s]).to_vec();
    o.push(' ');
    o.extend(cs(swap));
    o.push(' ');
    o.extend_from_slice(lstrip(&text[e..]));
    o
}

/// `_enclosing_end`.
fn enclosing_end(clean: &[char], start: usize, limit: usize) -> Option<usize> {
    let mut depth = 0;
    for at in start..limit {
        if clean[at] == '{' {
            depth += 1;
        } else if clean[at] == '}' {
            if depth == 0 {
                return Some(at);
            }
            depth -= 1;
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    if arch != Some(&cs("mips")[..]) {
        return vec![];
    }
    let clean = blank(source);
    let Some(opening) = slice(&clean, span.0, span.1).iter().position(|&c| c == '{').map(|p| span.0 + p) else { return vec![] };
    if re_m(r"^\s*#").search(slice(&clean, span.0, span.1), 0).is_some() {
        return vec![];
    }
    let declaration = re_m(
        r"^\s*(?:unsigned|signed|const|static|struct|u8|s8|u16|s16|u32|s32|u64|s64|f32|f64|int|char|short|long|float|double|void)\b",
    );
    let label = re_m(r"^\s*[A-Za-z_]\w*\s*:(?!:)");
    let (guard_rx, brace_rx, else_rx, leave_rx, cut_rx) =
        (re(r"\bif\s*\("), re(r"\s*\{"), re(r"\s*else\b"), re(r"\breturn\b[^;{}]*;\s*$"), re(r"[;}]"));
    let (goto_rx, indent_rx) = (re(r"\bgoto\b"), re(r"[ \t]*$"));
    let mut out: Vec<(String, Text)> = vec![];
    let region = slice(&clean, opening, span.1);
    for guard in finditer(&guard_rx, region, 0, region.len()) {
        let at = opening + guard[0].unwrap();
        let paren = opening + guard[1].unwrap() - 1;
        let Some(paren_end) = close(&clean, paren, '(', ')') else { continue };
        let Some(brace) = brace_rx.match_at(&clean, paren_end) else { continue };
        let bend = brace[1].unwrap();
        let Some(body_end) = close(&clean, bend - 1, '{', '}') else { continue };
        if else_rx.match_at(&clean, body_end).is_some() {
            continue;
        }
        let inner = slice(&clean, bend, body_end - 1);
        let Some(leave) = leave_rx.search(inner, 0) else { continue };
        let before = &inner[..leave[0].unwrap()];
        if strip(before).is_empty() || before.contains(&'{') {
            continue;
        }
        let shared = norm(inner);
        let Some(block_end) = enclosing_end(&clean, body_end, span.1) else { continue };
        let rest = slice(&clean, body_end, block_end);
        let cuts: Vec<usize> = finditer(&cut_rx, rest, 0, rest.len()).iter().map(|m| m[1].unwrap()).collect();
        for cut in cuts {
            if norm(&rest[cut..]) != shared {
                continue;
            }
            let middle = slice(source, body_end, body_end + cut);
            let cleaned = slice(&clean, body_end, body_end + cut);
            if strip(middle).is_empty()
                || goto_rx.search(middle, 0).is_some()
                || label.search(cleaned, 0).is_some()
                || declaration.search(cleaned, 0).is_some()
            {
                break;
            }
            let condition = slice(source, paren + 1, paren_end - 1);
            let tail = slice(source, body_end + cut, block_end);
            let head = slice(source, 0, at);
            let ip = indent_rx.search(head, 0).unwrap();
            let indent = &head[ip[0].unwrap()..ip[1].unwrap()];
            let mut text = cs("if (");
            text.extend(invert(condition));
            text.extend(cs(")\n"));
            text.extend_from_slice(indent);
            text.push('{');
            text.extend_from_slice(rstrip(middle));
            text.push('\n');
            text.extend_from_slice(indent);
            text.extend(cs("}\n"));
            text.extend_from_slice(indent);
            text.extend_from_slice(lstrip(tail));
            let mut whole = head.to_vec();
            whole.extend(text);
            whole.extend_from_slice(slice_from(source, block_end));
            out.push((FAMILY.to_string(), whole));
            break;
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for x in out {
        if !seen.contains(&x) {
            seen.push(x);
        }
    }
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_return_tail_merge.variants" => {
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
