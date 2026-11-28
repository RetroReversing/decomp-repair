//! comma_temporary_repairs.py: m2c's temporary assigned inside a condition with a comma, written where it's used.
//! `variants` answers `None` (keep the Python) when the temporary's value holds a backslash: Python passes it to
//! `re.sub` as a replacement template, which reads escapes in it.
use super::csource::{blank, find, strip, sub};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m};
use super::{cs, escape};

const FAMILY: &str = "comma_temporary_inline";
const IDENT: &str = r"[A-Za-z_]\w*";
type S = Vec<char>;

fn assigned(name: &[char], text: &[char]) -> bool {
    let n: String = escape(name).iter().collect();
    re(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)")).search(text, 0).is_some()
}

fn word_use(name: &[char], text: &[char]) -> bool {
    let n: String = escape(name).iter().collect();
    re(&format!(r"(?<![\w.>]){n}\b")).search(text, 0).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(S, S)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let hi = span.1.min(clean.len());
    let opening = clean[span.0.min(hi)..hi].iter().position(|&c| c == '{').map(|p| p + span.0);
    let end = match opening {
        Some(o) => close(&clean, o, '{', '}'),
        None => None,
    };
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let body = &clean[opening..end];
    let declared: Vec<S> = finditer(&re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+({IDENT})\s*;")), body, 0, usize::MAX)
        .iter()
        .map(|m| body[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    let mut result: Vec<(S, S)> = vec![];
    let head = re(&format!(r"\(\s*({IDENT})\s*=(?!=)\s*"));
    let idr = re(&format!(r"(?<![\w.]){IDENT}"));
    let hex = re(r"\b0[xX][0-9a-fA-F]+\b");
    let call = re(&format!(r"{IDENT}\s*\("));
    let effect = re(r"\+\+|--|(?<![=!<>])=(?!=)");
    for hit in finditer(&head, body, 0, usize::MAX) {
        let var = body[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        if !declared.contains(&var) {
            continue;
        }
        let group_open = opening + hit[0].unwrap();
        let Some(group_close) = close_paren(&clean, group_open) else { continue };
        let (mut depth, mut comma) = (0i64, None);
        let from = opening + hit[1].unwrap();
        let to = group_close.saturating_sub(1);
        let mut i = from;
        while i < to {
            let ch = clean[i];
            depth += (ch == '(' || ch == '[') as i64 - (ch == ')' || ch == ']') as i64;
            if depth == 0 && ch == ',' {
                comma = Some(i);
                break;
            }
            if depth < 0 {
                break;
            }
            i += 1;
        }
        let Some(comma) = comma else { continue };
        let value: S = strip(&source[from..comma]).to_vec();
        if call.search(&value, 0).is_some() || effect.search(&value, 0).is_some() {
            continue;
        }
        let rest = &clean[comma + 1..end];
        let before = &clean[opening..group_open];
        let v: String = escape(&var).iter().collect();
        let decl_var = re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+{v}\s*;"));
        let mut both = before.to_vec();
        both.extend_from_slice(rest);
        if assigned(&var, &both) || word_use(&var, &sub(&decl_var, before, &[])) {
            continue;
        }
        let stripped = sub(&hex, &value, &[]);
        let names: Vec<S> = finditer(&idr, &stripped, 0, usize::MAX).iter().map(|m| stripped[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        if names.iter().any(|n| assigned(n, rest)) {
            continue;
        }
        if value.contains(&'\\') {
            return None;
        }
        let tail_src = &source[comma + 1..end];
        let lead = tail_src.iter().position(|&c| !crate::scan::py_isspace(c)).unwrap_or(tail_src.len());
        let mut repl = cs("(");
        repl.extend(&value);
        repl.push(')');
        let tail = sub(&re(&format!(r"(?<![\w.>]){v}\b")), &tail_src[lead..], &repl);
        let mut text: S = source[..group_open + 1].to_vec();
        text.extend(tail);
        text.extend_from_slice(&source[end..]);
        let declaration = re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+{v}\s*;[ \t]*\n"));
        if !word_use(&var, &sub(&declaration, &blank(&text), &[])) {
            if let Some(m) = declaration.search(&text, 0) {
                let mut t2 = text[..m[0].unwrap()].to_vec();
                t2.extend_from_slice(&text[m[1].unwrap()..]);
                text = t2;
            }
        }
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((cs(FAMILY), text));
        }
    }
    result.truncate(4);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "comma_temporary_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}
