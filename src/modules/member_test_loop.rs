//! member_test_loop.py: a loop that tests a byte local reloaded from a member at its bottom, the member itself as the test.
//! Complete for every argument.
use super::cs;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, slice, slice_from, Edit};
use super::wave3_m_util::{fullmatch, grp, rstrip, span, strip, sub};
use super::escape;
use crate::scan::py_isspace;

const FAMILY: &str = "member_test_loop";
const FAMILY_SWAP: &str = "member_test_loop_swap";
const LIMIT: usize = 4;

type Text = Vec<char>;

fn esc(x: &[char]) -> String {
    String::from_iter(escape(x))
}

/// `_names(text, name)`: spans of `\bname\b` not preceded by `->` or `.`.
fn names(text: &[char], name: &[char]) -> Vec<(usize, usize)> {
    let word = re(&format!(r"\b{}\b", esc(name)));
    let before = re(r"(?:->|\.)\s*$");
    finditer(&word, text, 0, text.len())
        .iter()
        .map(|m| span(m, 0))
        .filter(|&(s, _)| before.search(&text[..s], 0).is_none())
        .collect()
}

fn enclosing_blocks(text: &[char], position: usize) -> Vec<(usize, usize)> {
    let mut stack: Vec<usize> = vec![];
    for (i, &c) in text[..position].iter().enumerate() {
        if c == '{' {
            stack.push(i);
        } else if c == '}' {
            stack.pop();
        }
    }
    let mut spans = vec![];
    for &start in stack.iter().rev() {
        if let Some(stop) = close(text, start, '{', '}') {
            spans.push((start, stop));
        }
    }
    spans
}

fn arm(body: &[char], mut at: usize) -> Option<(usize, usize)> {
    while at < body.len() && py_isspace(body[at]) {
        at += 1;
    }
    if body.get(at) == Some(&'{') {
        return close(body, at, '{', '}').filter(|&s| s != 0).map(|s| (at, s));
    }
    let found = re(r"[^;{}]*;").match_at(body, at)?;
    if re(r"\s*(?:if|else)\b").match_at(slice_from(body, at), 0).is_some() {
        return None;
    }
    Some((at, found[1].unwrap()))
}

fn swap_arms(body: &[char], offset: usize) -> Option<(usize, usize, Text)> {
    let sign_re = cs(&format!(r"({IDENT})\s*(<|>=)\s*0"));
    for head in finditer(&re(r"\bif\s*\("), body, 0, body.len()) {
        let (hs, he) = span(&head, 0);
        let Some(stop) = close_paren(body, he - 1) else { continue };
        let cond = strip(slice(body, he, stop - 1));
        let Some(sign) = fullmatch(&[&sign_re], 0, cond) else { continue };
        let Some(first) = arm(body, stop) else { continue };
        let Some(other) = re(r"\s*else\b\s*").match_at(body, first.1) else { continue };
        let Some(second) = arm(body, other[1].unwrap()) else { continue };
        let x = grp(cond, &sign, 1).unwrap();
        let flipped = if grp(cond, &sign, 2).unwrap() == ['<'] { ">=" } else { "<" };
        let mut text = cs("if (");
        text.extend_from_slice(x);
        text.push(' ');
        text.extend(cs(flipped));
        text.extend(cs(" 0) "));
        text.extend_from_slice(strip(slice(body, second.0, second.1)));
        text.extend(cs(" else "));
        text.extend_from_slice(strip(slice(body, first.0, first.1)));
        return Some((offset + hs, offset + second.1, text));
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut result: Vec<(String, Text)> = vec![];
    let lp = re(&format!(
        r"((?P<v>{IDENT})\s*=\s*({IDENT}\s*->\s*{IDENT})\s*;)\s*(?P<counter>{IDENT})\s*=\s*0\s*;\s*(\{{\s*)?while\s*\(\s*(?P=counter)\s*(<=|<)\s*(?P=v)\s*\)\s*\{{"
    ));
    let any_assign = |inner: &[char], list: &[(usize, usize)]| {
        let pat = re(r"\s*(?:\+\+|--|[-+*/&|^]?=(?!=))");
        list.iter().any(|&(_, e)| pat.match_at(slice_from(inner, e), 0).is_some())
    };
    for l in finditer(&lp, clean, part.opening + 1, part.end) {
        let (ls, le) = span(&l, 0);
        let v = grp(clean, &l, 2).unwrap();
        let member_raw = grp(clean, &l, 3).unwrap();
        let counter = grp(clean, &l, 4).unwrap();
        let member = sub(&re(r"\s+"), &[], member_raw, 0);
        let open_at = le - 1;
        let Some(stop) = close(clean, open_at, '{', '}') else { continue };
        let body = slice(clean, open_at + 1, stop - 1);
        let t1 = re(&format!(r"\+\+\s*{}\s*;\s*{}\s*=\s*{}\s*;\s*$", esc(counter), esc(v), esc(member_raw))).search(body, 0);
        let tail = t1.or_else(|| {
            re(&format!(r"{}\s*\+\+\s*;\s*{}\s*=\s*{}\s*;\s*$", esc(counter), esc(v), esc(member_raw))).search(body, 0)
        });
        let Some(tail) = tail else { continue };
        let inner = &body[..tail[0].unwrap()];
        if any_assign(inner, &names(inner, counter)) || any_assign(inner, &names(inner, v)) {
            continue;
        }
        let mut sp = member.splitn(2, |&c| c == '-');
        let first_part = sp.next().unwrap().to_vec();
        let second_part = sp.next().unwrap()[1..].to_vec();
        let base = format!(r"{}\s*->\s*{}", esc(&first_part), esc(&second_part));
        let stores = finditer(&re(&format!(r"\b{base}\s*(?:[-+*/&|^]?=(?!=)|\+\+|--)")), inner, 0, inner.len());
        let ends = finditer(&re(r"\bbreak\s*;"), inner, 0, inner.len());
        let bad = stores.iter().any(|s| {
            !enclosing_blocks(inner, s[0].unwrap()).iter().any(|&(a, b)| {
                let t = rstrip(slice(inner, a + 1, b - 1));
                t.ends_with(&cs("break;"))
            })
        });
        if bad || (!stores.is_empty() && ends.is_empty()) {
            continue;
        }
        let after = slice(clean, stop, part.end);
        let eq = re(r"\s*=(?!=)");
        if names(after, v).iter().any(|&(_, e)| eq.match_at(slice_from(after, e), 0).is_none()) {
            continue;
        }
        let base_at = open_at + 1;
        let mut new_inner = inner.to_vec();
        for &(s, e) in names(inner, v).iter().rev() {
            let mut n = new_inner[..s].to_vec();
            n.extend_from_slice(&member);
            n.extend_from_slice(&new_inner[e..]);
            new_inner = n;
        }
        let wrap = if l[10].is_some() { cs("{\n    ") } else { vec![] };
        let op = grp(clean, &l, 6).unwrap();
        let mut head = counter.to_vec();
        head.extend(cs(" = 0;\n    "));
        head.extend_from_slice(&wrap);
        head.extend(cs("while ("));
        head.extend_from_slice(counter);
        head.push(' ');
        head.extend_from_slice(op);
        head.push(' ');
        head.extend_from_slice(&member);
        head.extend(cs(") {"));
        let tail_text = slice(body, tail[0].unwrap(), tail[1].unwrap());
        let mut step = strip(tail_text.split(|&c| c == ';').next().unwrap()).to_vec();
        step.push(';');
        let removal: Edit = (ls, le, head);
        let finish = |t: &[char]| -> Text {
            let mut n = rstrip(t).to_vec();
            n.extend(cs("\n    "));
            n.extend_from_slice(&step);
            n.push('\n');
            n
        };
        result.push((FAMILY.to_string(), edit(source, &[removal.clone(), (base_at, stop - 1, finish(&new_inner))])));
        if let Some((s, e, text)) = swap_arms(&new_inner, base_at) {
            let (r0, r1) = (s - base_at, e - base_at);
            let mut swapped = new_inner[..r0].to_vec();
            swapped.extend_from_slice(&text);
            swapped.extend_from_slice(slice_from(&new_inner, r1));
            result.push((FAMILY_SWAP.to_string(), edit(source, &[removal, (base_at, stop - 1, finish(&swapped))])));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_test_loop.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(&cs(f)), s(x)]))),
        _ => None,
    }
}
