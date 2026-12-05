//! table_slot_self_stage.py: a pointer read from a table of pointers, with the slot's address staged in the pointer itself.
//! `None` (keep the Python): never.
use super::{cs, escape, rx};
use crate::modules::csource::{blank, find, strip};
use crate::pyre::{Regex, DOTALL, MULTILINE};

type Text = Vec<char>;
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";

fn re(p: &str, flags: u32) -> Regex {
    rx(&[&cs(p)], flags)
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// `_bracket(text, at)`: the index of the `]` closing the `[` at `at`, or -1.
fn bracket(text: &[char], at: usize) -> isize {
    let mut depth = 0;
    for i in at..text.len() {
        match text[i] {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return i as isize;
                }
            }
            ';' | '{' | '}' => return -1,
            _ => {}
        }
    }
    -1
}

fn named(var: &[char]) -> Regex {
    rx(&[&cs(r"(?<![\w.>])"), &escape(var), &cs(r"\b")], 0)
}

/// `_plain(expr, var)`.
fn plain(expr: &[char], var: &[char]) -> bool {
    named(var).search(expr, 0).is_none()
        && re(&format!(r"{IDENT}\s*\("), 0).search(expr, 0).is_none()
        && re(r"(?<![=!<>])=(?!=)|\+\+|--", 0).search(expr, 0).is_none()
}

/// `stages(source, name)`.
pub fn stages(source: &[char], name: &[char]) -> Option<Vec<Text>> {
    let clean = blank(source);
    let Some((start, end)) = find(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b", 0).search(sl(&clean, start, end), 0).is_some() {
        return Some(vec![]);
    }
    let Some(opening) = sl(&clean, start, end).iter().position(|&c| c == '{').map(|p| p + start) else { return Some(vec![]) };
    let body = &clean[opening..end];
    let mut types: Vec<(Text, Text)> = vec![];
    for hit in re(&format!(r"^\s*(?:const\s+)?({IDENT})\s*\*\s*({IDENT})\s*;"), MULTILINE).find_all(body) {
        let ty = body[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        let var = body[hit[4].unwrap()..hit[5].unwrap()].to_vec();
        let ts = s(&ty);
        if !["return", "goto", "else"].contains(&ts.as_str()) && !types.iter().any(|(v, _)| *v == var) {
            types.push((var, ty));
        }
    }
    let lookup = |v: &[char]| types.iter().find(|(n, _)| n == v).map(|(_, t)| t.clone());
    let element_re = re(r"^\[(.*)\]\Z", DOTALL);
    let nxt_re = |var: &[char]| {
        let _ = var;
        re(&format!(r"([ \t]*)({IDENT})\s*=[^;{{}}]*;[ \t]*\n"), 0)
    };
    let mut result: Vec<Text> = vec![];
    for hit in re(&format!(r"^([ \t]*)({IDENT})\s*=\s*(&\s*)?({IDENT})\s*\["), MULTILINE).find_all(body) {
        let indent = &body[hit[2].unwrap()..hit[3].unwrap()];
        let var = &body[hit[4].unwrap()..hit[5].unwrap()];
        let amp = hit[6].is_some() && hit[7].unwrap() > hit[6].unwrap();
        let sym = &body[hit[8].unwrap()..hit[9].unwrap()];
        let Some(ty) = lookup(var) else { continue };
        if sym == var || lookup(sym).is_some() {
            continue;
        }
        let at = opening + hit[4].unwrap();
        let open_at = opening + hit[1].unwrap() - 1;
        let close = bracket(&clean, open_at);
        if close < 0 {
            continue;
        }
        let close = close as usize;
        let index = strip(&source[open_at + 1..close]);
        let Some(tail_end) = clean[close.min(clean.len())..].iter().position(|&c| c == ';').map(|p| p + close) else { continue };
        if !plain(&clean[open_at + 1..close], var) {
            continue;
        }
        let tail = strip(&clean[close + 1..tail_end]);
        let raw = strip(&source[close + 1..tail_end]);
        let first_stmt;
        let second;
        if amp {
            let Some(e) = element_re.search(tail, 0) else { continue };
            if !plain(&tail[e[2].unwrap()..e[3].unwrap()], var) || bracket(tail, 0) != tail.len() as isize - 1 {
                continue;
            }
            let inner = if raw.len() >= 2 { strip(&raw[1..raw.len() - 1]) } else { &raw[0..0] };
            first_stmt = join(&[var, &cs(" = ("), &ty, &cs(" *) &"), sym, &cs("["), index, &cs("];")]);
            second = join(&[var, &cs(" = &(*("), &ty, &cs(" **) "), var, &cs(")["), inner, &cs("];")]);
        } else if tail.is_empty() {
            first_stmt = join(&[var, &cs(" = ("), &ty, &cs(" *) &"), sym, &cs("["), index, &cs("];")]);
            second = join(&[var, &cs(" = *("), &ty, &cs(" **) "), var, &cs(";")]);
        } else if (tail[0] == '+' || tail[0] == '-')
            && !tail[1..].iter().any(|&c| c == '?' || c == ':')
            && plain(&tail[1..], var)
            && tail.iter().filter(|&&c| c == '[').count() == tail.iter().filter(|&&c| c == ']').count()
        {
            first_stmt = join(&[var, &cs(" = ("), &ty, &cs(" *) &"), sym, &cs("["), index, &cs("];")]);
            second = join(&[var, &cs(" = *("), &ty, &cs(" **) "), var, &cs(" "), raw, &cs(";")]);
        } else {
            continue;
        }
        let stmt_end = tail_end + 1;
        let after = sl(source, stmt_end, source.len());
        let mut k = 0;
        while k < after.len() && (after[k] == ' ' || after[k] == '\t') {
            k += 1;
        }
        if k < after.len() && after[k] == '\n' {
            k += 1;
        }
        let line_end = stmt_end + k;
        let nl = cs("\n");
        let mut texts = vec![join(&[&source[..at], &first_stmt, &nl, indent, &second, &source[stmt_end..]])];
        let rest = &source[line_end.min(source.len())..];
        if let Some(n) = nxt_re(var).match_at(rest, 0) {
            let whole = &rest[..n[1].unwrap()];
            let ident = &rest[n[4].unwrap()..n[5].unwrap()];
            if named(var).search(whole, 0).is_none() && ident != var {
                let line_start = at - indent.len();
                texts.push(join(&[&source[..line_start], whole, indent, &first_stmt, &nl, indent, &second, &nl, &rest[n[1].unwrap()..]]));
            }
        }
        for text in texts {
            if text != source && !result.contains(&text) {
                result.push(text);
            }
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    Some(stages(source, name)?.into_iter().map(|t| (cs("table_slot_self_stage"), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_slot_self_stage.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s_(f), s_(t)])))
        }
        "table_slot_self_stage.stages" => {
            let r = stages(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |t| s_(t)))
        }
        _ => None,
    }
}
fn s_(v: &[char]) -> String {
    super::fmt::s(v)
}
