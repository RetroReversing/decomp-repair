//! call_index_staging_repairs.py: a call's `BASE + (INDEX * C)` argument staged as the source did (index, then base).
//! `variants` returns `None` where the Python raises (`int(text, 0)` of a decimal with a leading zero) or the
//! number has more than 128 bits: the caller keeps the Python.
use super::csource::{blank, find};
use super::integer_repair_support::split_args;
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span, splice};
use super::wave3_m_util::int0;
use super::{cs, escape};

const FAMILY: &str = "call_index_staging";
const IDENT: &str = r"[A-Za-z_]\w*";
const WORD: &str = r"(?:s32|u32|int|unsigned int|M2C_UNK|M2C_UNK32)";
type Text = Vec<char>;

fn fresh(clean: &[char], base: &str) -> Text {
    let (mut name, mut n) = (base.to_string(), 1);
    while re(&format!(r"\b{name}\b")).search(clean, 0).is_some() {
        n += 1;
        name = format!("{base}{n}");
    }
    cs(&name)
}

/// `split_sum(text)`: `(A, B)` around the one top-level `+` of `text`, else `None`.
fn split_sum(text: &[char]) -> Option<(Text, Text)> {
    let (mut depth, mut plus) = (0i64, vec![]);
    for (pos, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if c == '+' && depth == 0 {
            plus.push(pos);
        }
    }
    if plus.len() != 1 {
        return None;
    }
    Some((text[..plus[0]].to_vec(), text[plus[0] + 1..].to_vec()))
}

fn replace_all(t: &[char], from: &str, to: &str) -> Text {
    let (f, mut out, mut i) = (cs(from), vec![], 0);
    while i < t.len() {
        if t[i..].starts_with(&f) {
            out.extend(cs(to));
            i += f.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = slice(&clean, sp.0, sp.1).iter().position(|&c| c == '{').map(|p| sp.0 + p);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let base_rx = re(&format!(
        r"\s*(M2C_FIELD\(\s*({IDENT})\s*,\s*({WORD})\s*\*\s*,\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\))\s*$"
    ));
    let index_rx = re(&format!(r"\s*\(?\s*((?:\(\s*u8\s*\)\s*)?{IDENT})\s*\*\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)?\s*$"));
    let stmt_rx = re_m(r"^([ \t]*)(?=\S[^;{}]*;)");
    let others_rx = re(&format!(r"=(?!=)|\+\+|--|\b(?!M2C_FIELD\b|sizeof\b){IDENT}\s*\((?!\s*\*)"));
    let head_rx = re(r"=(?!=)|\b(?:if|while|for|return|switch)\b");
    let region = slice(&clean, opening + 1, end).to_vec();
    let mut result: Vec<(Text, Text)> = vec![];
    for statement in finditer(&stmt_rx, &region, 0, region.len()) {
        let start = opening + 1 + span(&statement, 0).1;
        let semicolon = (start..clean.len()).find(|&i| clean[i] == ';');
        let semicolon = semicolon?;
        let text = slice(&clean, start, semicolon);
        let Some(paren) = text.iter().position(|&c| c == '(') else { continue };
        if head_rx.search(&text[..paren + 1], 0).is_some() {
            continue;
        }
        let args_open = start + rstrip(text).len() - 1;
        if clean[args_open] != ')' {
            continue;
        }
        let (mut depth, mut pos) = (0i64, args_open as isize);
        while pos >= start as isize {
            depth += (clean[pos as usize] == ')') as i64 - (clean[pos as usize] == '(') as i64;
            if depth == 0 {
                break;
            }
            pos -= 1;
        }
        if pos < start as isize {
            continue;
        }
        let pos = pos as usize;
        if close(&clean, pos, '(', ')') != Some(args_open + 1) {
            continue;
        }
        let args: Vec<(usize, usize)> = split_args(slice(&clean, pos + 1, args_open)).iter().map(|&(a, b)| (pos + 1 + a, pos + 1 + b)).collect();
        for (index, &(a, b)) in args.iter().enumerate() {
            let Some((left, right)) = split_sum(slice(&clean, a, b)) else { continue };
            let (Some(base), Some(scaled)) = (base_rx.match_at(&left, 0), index_rx.match_at(&right, 0)) else { continue };
            let factor = match int0(group(&right, &scaled, 2)) {
                Err(()) => return None,
                Ok(None) => return None,
                Ok(Some(f)) => f,
            };
            if factor % 4 != 0 || factor / 4 < 2 {
                continue;
            }
            let mut others = slice(&clean, start, pos).to_vec();
            for (i, &(x, y)) in args.iter().enumerate() {
                if i != index {
                    others.extend_from_slice(slice(&clean, x, y));
                }
            }
            let others = replace_all(&replace_all(&replace_all(&replace_all(&others, "==", ""), "!=", ""), "<=", ""), ">=", "");
            if others_rx.search(&others, 0).is_some() {
                continue;
            }
            let (t, p) = (fresh(&clean, "temp_index"), fresh(&clean, "temp_base"));
            let indent = group(&region, &statement, 1).to_vec();
            let digits = group(&right, &scaled, 2).to_vec();
            let quarter = factor / 4;
            let elements: Text = if digits.len() >= 2 && digits[0] == '0' && (digits[1] == 'x' || digits[1] == 'X') {
                let mut e = digits[..2].to_vec();
                e.extend(cs(&format!("{quarter:X}")));
                e
            } else {
                cs(&quarter.to_string())
            };
            for ptr in [false, true] {
                let word = group(&left, &base, 3).to_vec();
                let mut kind = word.clone();
                kind.extend(cs(if ptr { " *" } else { " " }));
                let field = slice(source, a + span(&base, 1).0, a + span(&base, 1).1).to_vec();
                let value: Text = if ptr {
                    let w: String = escape(&word).iter().collect();
                    let mut repl = word.clone();
                    repl.extend(cs(" **"));
                    let r = re(&format!(r"{w}\s*\*"));
                    match r.search(&field, 0) {
                        Some(m) => {
                            let mut o = field[..m[0].unwrap()].to_vec();
                            o.extend(repl);
                            o.extend_from_slice(&field[m[1].unwrap()..]);
                            o
                        }
                        None => field.clone(),
                    }
                } else {
                    field
                };
                let mut staged = t.clone();
                staged.extend(cs(" = "));
                staged.extend(group(&right, &scaled, 1));
                staged.extend(cs(" * "));
                staged.extend(&elements);
                staged.extend(cs(";\n"));
                staged.extend(&indent);
                staged.extend(&p);
                staged.extend(cs(" = "));
                staged.extend(&value);
                staged.extend(cs(";\n"));
                staged.extend(&indent);
                let mut argument: Text = if clean[a] == ' ' { vec![' '] } else { vec![] };
                argument.extend(&p);
                argument.extend(cs(" + "));
                argument.extend(&t);
                if !ptr {
                    argument.extend(cs(" * 4"));
                }
                let mut decl = cs("\n    s32 ");
                decl.extend(&t);
                decl.extend(cs(";\n    "));
                decl.extend(&kind);
                decl.extend(&p);
                decl.push(';');
                let mut edits = vec![(opening + 1, opening + 1, decl), (start, start, staged), (a, b, argument)];
                edits.sort();
                edits.reverse();
                let mut out = source.to_vec();
                for e in edits {
                    out = splice(out, &[e]);
                }
                result.push((cs(FAMILY), out));
            }
            break;
        }
    }
    result.truncate(4);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_index_staging_repairs.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
