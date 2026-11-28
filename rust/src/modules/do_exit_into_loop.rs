//! do_exit_into_loop.py: the code after a `do`/`while` walk, written inside the loop on its exit.
//! Complete for every argument of `variants(source, name)`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, re, slice, Edit};
use super::wave3_m_util::{find_ch, fullmatch, grp, rstrip, strip};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "do_exit_into_loop";
const LIMIT: usize = 6;

fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}

fn count_sub(t: &[char], needle: &str) -> usize {
    let n = cs(needle);
    let (mut i, mut k) = (0, 0);
    while i + n.len() <= t.len() {
        if t[i..i + n.len()] == *n {
            k += 1;
            i += n.len();
        } else {
            i += 1;
        }
    }
    k
}

fn match_at(r: &crate::pyre::Regex, t: &[char], pos: usize) -> Option<Vec<Option<usize>>> {
    if pos > t.len() {
        return None;
    }
    r.match_at(t, pos)
}

/// `_statement_end(clean, start, end)`.
fn statement_end(clean: &[char], start: usize, end: usize) -> Option<usize> {
    let (mut pos, mut depth) = (start, 0i64);
    let stop;
    loop {
        if pos >= end {
            return None;
        }
        let c = clean[pos];
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
        } else if depth == 0 && c == ';' {
            stop = pos + 1;
            break;
        } else if depth == 0 && c == '{' {
            let closing = close(clean, pos, '{', '}')?;
            stop = if clean[closing - 1] == '}' { closing } else { closing + 1 };
            break;
        }
        pos += 1;
    }
    match match_at(&re(r"\s*else\b"), clean, stop) {
        Some(o) => statement_end(clean, o[1].unwrap(), end),
        None => Some(stop),
    }
}

fn negated(condition: &[char]) -> Text {
    if let Some(f) = fullmatch(&[&cs(r"\s*([\w.\[\]>-]+)\s*(==|!=)\s*([\w.\[\]>-]+)\s*")], 0, condition) {
        let (a, op, c) = (grp(condition, &f, 1).unwrap(), grp(condition, &f, 2).unwrap(), grp(condition, &f, 3).unwrap());
        if count(a, '>') == count_sub(a, "->") && count(c, '>') == count_sub(c, "->") {
            let mut t = a.to_vec();
            t.extend_from_slice(&cs(if op == cs("!=").as_slice() { " == " } else { " != " }));
            t.extend_from_slice(c);
            return t;
        }
    }
    let mut t = cs("!(");
    t.extend_from_slice(strip(condition));
    t.push(')');
    t
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let do_rx = re(r"\bdo\s*\{");
    let while_rx = re(r"\s*while\s*\(");
    let jumps = re(r"\b(?:break|continue)\b");
    let call = re(&format!(r"\b(?!(?:if|while|for|switch|return|sizeof)\b){IDENT}\s*\("));
    let stop_rx = re(&format!(r"\s*(?:\}}|return\b|case\b|default\b|goto\b|{IDENT}\s*:(?!:))"));
    let mut result = vec![];
    for lp in finditer(&do_rx, clean, part.opening, part.end) {
        let brace = lp[1].unwrap() - 1;
        let Some(mut body_end) = close(clean, brace, '{', '}') else { continue };
        if clean[body_end - 1] != '}' {
            body_end += 1;
        }
        let Some(test) = match_at(&while_rx, clean, body_end) else { continue };
        let test_end = test[1].unwrap();
        let Some(mut paren) = close(clean, test_end - 1, '(', ')') else { continue };
        if clean[paren - 1] != ')' {
            paren += 1;
        }
        let semi = find_ch(clean, ';', paren, clean.len());
        let condition = slice(source, test_end, paren - 1);
        let body = slice(clean, brace + 1, body_end - 1);
        let Some(semi) = semi else { continue };
        if !strip(slice(clean, paren, semi)).is_empty() || matches!(strip(condition).iter().collect::<String>().as_str(), "0" | "1")
            || jumps.search(body, 0).is_some()
        {
            continue;
        }
        let (mut pos, mut stop) = (semi + 1, semi + 1);
        while pos < part.end && match_at(&stop_rx, clean, pos).is_none() {
            match statement_end(clean, pos, part.end) {
                Some(p) => {
                    pos = p;
                    stop = p;
                }
                None => break,
            }
        }
        let tail = slice(clean, semi + 1, stop);
        if call.search(tail, 0).is_none() || jumps.search(tail, 0).is_some() {
            continue;
        }
        let inside = rstrip(slice(source, brace + 1, body_end - 1));
        let moved = strip(slice(source, semi + 1, stop));
        let mut text = cs("for (;;) {");
        text.extend_from_slice(inside);
        text.extend_from_slice(&cs("\nif ("));
        text.extend(negated(condition));
        text.extend_from_slice(&cs(") {\n"));
        text.extend_from_slice(moved);
        text.extend_from_slice(&cs("\nbreak;\n}\n}"));
        let es: Vec<Edit> = vec![(lp[0].unwrap(), stop, text)];
        result.push((cs(FAMILY), edit(source, &es)));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "do_exit_into_loop.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
