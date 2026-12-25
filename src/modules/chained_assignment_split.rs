//! chained_assignment_split.py: a chained assignment `a = b = t;` written as separate statements, and two adjacent ones joined into a chain.
//! `Err(())` (the dispatch answers `ni`): Python raises an `IndexError` on an empty assignment target (`"= b = c;"`).
use super::csource::unbraced_body;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m};
use super::wave3_m_util::{fullmatch, grp, sub};
use super::cs;

const FAMILY: &str = "chained_assignment_split";
const LIMIT: usize = 8;
type Text = Vec<char>;
const NOT_STATEMENT: [&str; 9] = ["if", "while", "for", "switch", "return", "case", "else", "do", "goto"];

fn tx(t: &[char]) -> String {
    t.iter().collect()
}

fn strip(t: &[char]) -> Text {
    super::csource::strip(t).to_vec()
}

/// `_assignments(text)`: the stripped parts of `text` split at its top-level plain `=` signs; `None` for `==` after one.
fn assignments(text: &[char]) -> Option<Vec<Text>> {
    let (mut parts, mut depth, mut last) = (vec![], 0i64, 0usize);
    for (i, &c) in text.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == '=' && depth == 0 {
            let before = if i > 0 { Some(text[i - 1]) } else { None };
            let after = text.get(i + 1).copied();
            if before.map_or(false, |b| "=!<>+-*/%&|^".contains(b)) || after == Some('=') {
                if after == Some('=') {
                    return None;
                }
                continue;
            }
            parts.push(text[last..i].to_vec());
            last = i + 1;
        }
    }
    parts.push(text[last..].to_vec());
    Some(parts.iter().map(|p| strip(p)).collect())
}

fn free(expr: &[char]) -> bool {
    re(&format!(r"{IDENT}\s*\(|\+\+|--|[^=!<>]=[^=]")).search(expr, 0).is_none()
}

fn literal(t: &[char]) -> bool {
    re(r"-?(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d*)?[fF]?)$").match_at(t, 0).is_some()
}

fn plain(expr: &[char]) -> bool {
    let e = strip(expr);
    fullmatch(&[&cs(&format!(r"-?{IDENT}(?:\s*(?:->|\.)\s*{IDENT})*"))], 0, &e).is_some() || literal(&e)
}

fn lvalue(t: &[char]) -> bool {
    fullmatch(&[&cs(&format!(r"\*?\s*\(?\s*{IDENT}(?:\s*(?:->|\.)\s*{IDENT}|\s*\[[^\[\]=;]*\])*\s*\)?"))], 0, t).is_some()
}

/// `first word of text in _NOT_STATEMENT`; `Err`: the text has no word (Python's `split()[0]` raises).
fn not_statement(t: &[char]) -> Result<bool, ()> {
    let w = t.split(|&c| crate::scan::py_isspace(c)).find(|w| !w.is_empty()).ok_or(())?;
    Ok(NOT_STATEMENT.contains(&tx(w).as_str()))
}

fn fanout(source: &[char], clean: &[char], opening: usize, pend: usize) -> Vec<(Text, Text)> {
    let rx = re_m(&format!(
        r"^([ \t]*)(?P<t>{IDENT})\s*=(?!=)\s*(?P<src>[^;=\n]+);[ \t]*\n[ \t]*(?P<a>[^;=\n]+?)\s*=(?!=)\s*(?P=t)\s*;[ \t]*\n[ \t]*(?P<b>[^;=\n]+?)\s*=(?!=)\s*(?P=t)\s*;[ \t]*$"
    ));
    let n = &rx.names;
    let mut out = vec![];
    for hit in finditer(&rx, clean, opening + 1, pend) {
        let g = |k: usize| -> Text { grp(clean, &hit, k).unwrap().to_vec() };
        let (t, src, a, b) = (tx(&g(n["t"])), strip(&g(n["src"])), strip(&g(n["a"])), strip(&g(n["b"])));
        let mut ab = a.clone();
        ab.extend_from_slice(&b);
        if NOT_STATEMENT.contains(&t.as_str())
            || unbraced_body(clean, hit[3].unwrap())
            || !free(&src)
            || a == b
            || re(&format!(r"\b{t}\b")).search(&ab, 0).is_some()
            || re(r"->|\*|\[").search(&src, 0).is_none()
        {
            continue;
        }
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let rest = &clean[he..pend.max(he)];
        let mut window_end = 0usize;
        for _ in 0..5 {
            match (window_end..rest.len()).find(|&i| rest[i] == '\n') {
                Some(p) => window_end = p + 1,
                None => {
                    window_end = rest.len();
                    break;
                }
            }
        }
        let word = re(&format!(r"(?<![\w.>]){t}\b"));
        let later: Vec<usize> = word.find_all(rest).iter().map(|m| m[0].unwrap()).collect();
        if later.is_empty() || later.iter().any(|&at| at >= window_end) {
            continue;
        }
        let indent = g(1);
        let paren_src = if src.contains(&'*') {
            let mut o = vec!['('];
            o.extend_from_slice(&src);
            o.push(')');
            o
        } else {
            src.clone()
        };
        for u in [&b, &a, &paren_src] {
            let tail = sub(&word, u, &rest[..window_end], 0);
            let mut text = indent.clone();
            text.extend_from_slice(&a);
            text.extend(cs(" = "));
            text.extend_from_slice(&src);
            text.extend(cs(";\n"));
            text.extend_from_slice(&indent);
            text.extend_from_slice(&b);
            text.extend(cs(" = "));
            text.extend_from_slice(&src);
            text.push(';');
            let mut o = source[..hs].to_vec();
            o.extend(text);
            o.extend(tail);
            o.extend_from_slice(&source[(he + window_end).min(source.len())..]);
            out.push((cs(FAMILY), o));
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let body = &clean[part.opening..part.end];
    if re_m(r"\b(?:volatile|asm|__asm__)\b|^\s*#").search(body, 0).is_some() {
        return Ok(vec![]);
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let line = re_m(r"^([ \t]*)([^\n;{}]+);[ \t]*$");
    let lines: Vec<(Vec<Option<usize>>, Option<Vec<Text>>)> = finditer(&line, clean, part.opening + 1, part.end)
        .into_iter()
        .map(|m| {
            let p = assignments(&clean[m[4].unwrap()..m[5].unwrap()]);
            (m, p)
        })
        .collect();
    for (hit, parts) in &lines {
        let Some(parts) = parts else { continue };
        if parts.len() != 3 {
            continue;
        }
        let (a, b, e) = (&parts[0], &parts[1], &parts[2]);
        if not_statement(a)? || !free(e) || !lvalue(a) || !lvalue(b) || e.is_empty() {
            continue;
        }
        let indent = clean[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        let mut forms: Vec<Text> = vec![];
        let mut f = b.clone();
        f.extend(cs(" = "));
        f.extend_from_slice(e);
        f.extend(cs(";\n"));
        f.extend_from_slice(&indent);
        f.extend_from_slice(a);
        f.extend(cs(" = "));
        f.extend_from_slice(b);
        f.push(';');
        forms.push(f);
        if plain(e) && !literal(e) {
            let mut f = b.clone();
            f.extend(cs(" = "));
            f.extend_from_slice(e);
            f.extend(cs(";\n"));
            f.extend_from_slice(&indent);
            f.extend_from_slice(a);
            f.extend(cs(" = "));
            f.extend_from_slice(e);
            f.push(';');
            forms.push(f);
        }
        let alone = unbraced_body(clean, hit[4].unwrap());
        for mut text in forms {
            if alone {
                text = cs(&format!("{{ {} }}", tx(&text)));
            }
            out.push((cs(FAMILY), edit(source, &[(hit[4].unwrap(), hit[1].unwrap(), text)])));
        }
    }
    for pair in lines.windows(2) {
        let ((first, one), (second, two)) = (&pair[0], &pair[1]);
        let (Some(one), Some(two)) = (one, two) else { continue };
        if one.len() != 2 || two.len() != 2 {
            continue;
        }
        if !strip(&source[first[1].unwrap().min(source.len())..second[0].unwrap().min(source.len())]).is_empty() {
            continue;
        }
        let (b, e) = (&one[0], &one[1]);
        let (a, again) = (&two[0], &two[1]);
        if unbraced_body(clean, first[4].unwrap()) || not_statement(b)? || a == b || again != b || e.is_empty() || !free(e) {
            continue;
        }
        if !lvalue(a) || !lvalue(b) {
            continue;
        }
        let mut text = a.clone();
        text.extend(cs(" = "));
        text.extend_from_slice(b);
        text.extend(cs(" = "));
        text.extend_from_slice(e);
        text.push(';');
        out.push((cs(FAMILY), edit(source, &[(first[4].unwrap(), second[1].unwrap(), text)])));
    }
    out.extend(fanout(source, clean, part.opening, part.end));
    let mut uniq: Vec<(Text, Text)> = vec![];
    for o in out {
        if !uniq.contains(&o) {
            uniq.push(o);
        }
    }
    uniq.truncate(LIMIT);
    Ok(uniq)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "chained_assignment_split.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).unwrap().into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn an_unbraced_body_keeps_its_own_statement() {
        let src = "void f(s32 p, s32 q, s32 *v) {\n    s32 a;\n    if (p)\n        a = q + 1;\n    v[1] = a;\n}\n";
        assert!(run_all(src).is_empty());
        assert!(run_all(&src.replace("    if (p)\n", "")).iter().any(|t| t.contains("v[1] = a = q + 1;")));
        let split = run_all(&src.replace("a = q + 1;", "v[2] = a = q;"));
        assert!(!split.is_empty() && split.iter().all(|t| t.contains("{ a = q;")), "{split:?}");
    }
}
