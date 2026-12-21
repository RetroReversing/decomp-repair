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
    let mut result = nested(source, name);
    let Some(span) = find(source, name) else { return Some(result) };
    let clean = blank(source);
    let hi = span.1.min(clean.len());
    let opening = clean[span.0.min(hi)..hi].iter().position(|&c| c == '{').map(|p| p + span.0);
    let end = match opening {
        Some(o) => close(&clean, o, '{', '}'),
        None => None,
    };
    let (Some(opening), Some(end)) = (opening, end) else { return Some(result) };
    let body = &clean[opening..end];
    let declared: Vec<S> = finditer(&re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+({IDENT})\s*;")), body, 0, usize::MAX)
        .iter()
        .map(|m| body[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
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
    result.truncate(6);
    Some(result)
}

/// The pieces of `t[from..to]` between the operators `op` at parenthesis depth 0.
fn split_top(t: &[char], from: usize, to: usize, op: &str) -> Vec<(usize, usize)> {
    let op: S = cs(op);
    let (mut out, mut depth, mut start, mut i) = (vec![], 0i64, from, from);
    while i < to {
        depth += matches!(t[i], '(' | '[') as i64 - matches!(t[i], ')' | ']') as i64;
        if depth == 0 && i + op.len() <= to && t[i..i + op.len()] == op[..] {
            out.push((start, i));
            i += op.len();
            start = i;
            continue;
        }
        i += 1;
    }
    out.push((start, to));
    out
}

/// `(from, to)` without the blanks around it and the parentheses that wrap all of it.
fn unwrapped(t: &[char], mut from: usize, mut to: usize) -> (usize, usize) {
    loop {
        while from < to && t[from].is_whitespace() {
            from += 1;
        }
        while from < to && t[to - 1].is_whitespace() {
            to -= 1;
        }
        if from >= to || t[from] != '(' || close_paren(t, from) != Some(to) {
            return (from, to);
        }
        from += 1;
        to -= 1;
    }
}

/// `if (A && ((X = f(), t = X, t == K1) || t == K2)) { B }` as `if (A) { X = f(); if (X == K1 || X == K2) { B } }`:
/// m2c's inside-out spelling of a nested test that reads the stored value back (a 108-instruction N64 loader,
/// 160 -> 0 under IDO -O1). One child drops the temporary, one keeps it.
pub fn nested(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = span.1.min(clean.len());
    let Some(opening) = clean[span.0.min(hi)..hi].iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let mut out: Vec<(S, S)> = vec![];
    for hit in finditer(&re_m(r"^([ \t]*)if\s*\("), &clean, opening, end) {
        let (start, paren) = (hit[0].unwrap(), hit[1].unwrap() - 1);
        let Some(after) = close_paren(&clean, paren) else { continue };
        if split_top(&clean, paren + 1, after - 1, "||").len() > 1 {
            continue;
        }
        let parts = split_top(&clean, paren + 1, after - 1, "&&");
        if parts.len() < 2 {
            continue;
        }
        let last = parts[parts.len() - 1];
        let (from, to) = unwrapped(&clean, last.0, last.1);
        let alternatives = split_top(&clean, from, to, "||");
        let (a, b) = unwrapped(&clean, alternatives[0].0, alternatives[0].1);
        let items = split_top(&clean, a, b, ",");
        if items.len() < 2 {
            continue;
        }
        let Some(brace) = re(r"\s*\{").match_at(&clean[after..end], 0) else { continue };
        let body_open = after + brace[1].unwrap() - 1;
        let Some(body_end) = close(&clean, body_open, '{', '}') else { continue };
        if re(r"\s*else\b").match_at(&clean[body_end..end], 0).is_some() {
            continue;
        }
        let indent: String = clean[start..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
        let text = |x: usize, y: usize| -> String { strip(&source[x..y]).iter().collect() };
        let guard: Vec<String> = parts[..parts.len() - 1].iter().map(|&(x, y)| text(x, y)).collect();
        let statements: Vec<String> = items[..items.len() - 1].iter().map(|&(x, y)| text(x, y)).collect();
        let (test_from, test_to) = items[items.len() - 1];
        let mut tests = vec![text(test_from, test_to)];
        tests.extend(alternatives[1..].iter().map(|&(x, y)| text(x, y)));
        for drop in [true, false] {
            let (mut kept, mut tests, mut dropped) = (statements.clone(), tests.clone(), vec![]);
            if drop {
                // `t = X` after `X = ..;`: read X itself
                for k in (1..kept.len()).rev() {
                    let Some((t, x)) = kept[k].split_once(" = ").map(|(t, x)| (t.to_string(), x.to_string())) else { continue };
                    let stored = kept[..k].iter().any(|s| s.starts_with(&format!("{x} =")));
                    if !stored || re(&format!(r"^{IDENT}$")).search(&cs(&t), 0).is_none() {
                        continue;
                    }
                    let word = re(&format!(r"(?<![\w.>]){t}\b"));
                    for test in &mut tests {
                        *test = sub(&word, &cs(test), &cs(&x)).iter().collect();
                    }
                    kept.remove(k);
                    dropped.push(t);
                }
                if dropped.is_empty() {
                    continue;
                }
            }
            let tests: Vec<String> = tests
                .iter()
                .map(|t| {
                    let t = cs(t);
                    let (x, y) = unwrapped(&t, 0, t.len());
                    format!("({})", t[x..y].iter().collect::<String>())
                })
                .collect();
            let mut block = format!("{indent}if ({}) {{\n", guard.join(" && "));
            for s in &kept {
                block.push_str(&format!("{indent}    {s};\n"));
            }
            block.push_str(&format!("{indent}    if ({}) {{", tests.join(" || ")));
            let body: String = source[body_open + 1..body_end - 1].iter().collect();
            block.push_str(body.trim_end());
            block.push_str(&format!("\n{indent}    }}\n{indent}}}"));
            let mut made: S = source[..start].to_vec();
            made.extend(cs(&block));
            made.extend_from_slice(&source[body_end..]);
            for t in dropped {
                let declaration = re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+{t}\s*;[ \t]*\n"));
                if !word_use(&cs(&t), &sub(&declaration, &blank(&made), &[])) {
                    if let Some(m) = declaration.search(&made, 0) {
                        made.drain(m[0].unwrap()..m[1].unwrap());
                    }
                }
            }
            out.push((cs(FAMILY), made));
        }
    }
    out.truncate(4);
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inside_out_test_becomes_a_nested_if() {
        let src = "void f(void) {\n    s32 t;\n    if ((a & 1) && ((D[0] = g(), t = D[0], (t == 0xA)) || (t == 0xB))) {\n        h();\n    }\n}\n";
        let out = nested(&cs(src), &cs("f"));
        let first: String = out[0].1.iter().collect();
        assert_eq!(first, "void f(void) {\n    if ((a & 1)) {\n        D[0] = g();\n        if ((D[0] == 0xA) || (D[0] == 0xB)) {\n        h();\n        }\n    }\n}\n");
    }
}
