//! narrow_call_result_stage.py: a narrow call result used in an argument's arithmetic, staged in a word local first.
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use crate::scan::py_isspace;
use std::collections::HashSet;

type Text = Vec<char>;

const LOCAL: &str = "staged_result";
const MAX_SITES: usize = 6;

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn closing(text: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i32;
    for at in start..text.len() {
        match text[at] {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some(at);
        }
    }
    None
}

fn arguments(text: &[char]) -> Vec<Text> {
    let (mut parts, mut depth, mut last) = (vec![], 0i32, 0usize);
    for (at, &c) in text.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if c == ',' && depth == 0 {
            parts.push(strip(&text[last..at]).to_vec());
            last = at + 1;
        }
    }
    parts.push(strip(&text[last..]).to_vec());
    parts
}

struct Pats {
    call: Regex,
    cast: Regex,
    assigns: Regex,
}

fn pats() -> Pats {
    Pats {
        call: rx(&[&cs(r"(?<![\w.>])(?!(?:sizeof|if|while|for|switch|return)\b)[A-Za-z_]\w*\s*\(|\)\s*\(")], 0),
        cast: rx(
            &[&cs(r"\(\s*(?:(?:const|volatile|unsigned|signed|struct)\s+)*(?:(?:s8|u8|s16|u16|s32|u32|f32|char|short|int|long|void)(?:\s*\*+)?|[A-Za-z_]\w*\s*\*+)\s*\)")],
            0,
        ),
        assigns: rx(&[&cs(r"\+\+|--|(?<![=!<>])=(?!=)")], 0),
    }
}

fn calls(p: &Pats, text: &[char]) -> bool {
    let mut out = vec![];
    let mut at = 0;
    for m in p.cast.find_all(text) {
        out.extend_from_slice(&text[at..m[0].unwrap()]);
        out.push(' ');
        at = m[1].unwrap();
    }
    out.extend_from_slice(&text[at..]);
    p.call.search(&out, 0).is_some()
}

fn unwrapped(mut text: &[char]) -> &[char] {
    while text.first() == Some(&'(') && closing(text, 0) == Some(text.len() - 1) {
        text = strip(&text[1..text.len() - 1]);
    }
    text
}

struct Parts {
    cast: Text,
    call: Text,
    op: Text,
    rest: Text,
}

fn split(p: &Pats, argument: &[char], narrow: &HashSet<Text>) -> Option<Parts> {
    let mut cast: Text = vec![];
    let mut argument = argument;
    let cre = rx(&[&cs(r"\(\s*(?:s16|u16|s8|u8|s32|u32)\s*\)\s*(?=\()")], 0);
    if let Some(f) = cre.match_at(argument, 0) {
        let fe = f[1].unwrap();
        if closing(argument, fe) == Some(argument.len().wrapping_sub(1)) && !argument.is_empty() {
            cast = strip(&argument[..fe]).to_vec();
            cast.push(' ');
            argument = &argument[fe..];
        }
    }
    let expression = unwrapped(argument);
    let head = rx(&[&cs(r"([A-Za-z_]\w*)\s*\(")], 0).match_at(expression, 0)?;
    if !narrow.contains(grp(expression, &head, 1)) {
        return None;
    }
    let he = head[1].unwrap();
    let end = closing(expression, he - 1)?;
    let after = &expression[end + 1..];
    let tail = rx(&[&cs(r"\s*([-+&|^])(?![-+&|=>])\s*(.+)")], DOTALL).match_at(after, 0)?;
    if tail[1] != Some(after.len()) {
        return None;
    }
    let rest = strip(grp(after, &tail, 2));
    if calls(p, rest) || p.assigns.search(rest, 0).is_some() || calls(p, &expression[he..end]) {
        return None;
    }
    let mut depth = 0i32;
    for (at, &c) in rest.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 && "+-*/&|^<>?".contains(c) && at > 0 && rest[at - 1] == ' ' {
            return None;
        }
    }
    Some(Parts { cast, call: expression[..end + 1].to_vec(), op: grp(after, &tail, 1).to_vec(), rest: rest.to_vec() })
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if rx(&[&cs(r"\b"), &cs(LOCAL), &cs(r"\b")], 0).search(source, 0).is_some() {
        return vec![];
    }
    let p = pats();
    let hs = join(&[header, &cs("\n"), source]);
    let nre = rx(&[&cs(r"\b(?:s8|u8|s16|u16|short|char)\s+([A-Za-z_]\w*)\s*\(")], 0);
    let mut narrow: HashSet<Text> = nre.find_all(&hs).iter().map(|m| grp(&hs, m, 1).to_vec()).collect();
    narrow.remove(name);
    if narrow.is_empty() {
        return vec![];
    }
    struct Site {
        start: usize,
        stop: usize,
        indent: Text,
        callee: Text,
        args: Vec<Text>,
        index: usize,
        parts: Parts,
    }
    let mut sites: Vec<Site> = vec![];
    let stm = rx(&[&cs(r"^([ \t]*)([A-Za-z_]\w*)[ \t]*\(")], MULTILINE);
    for f in stm.find_all(source) {
        let (fs, fe) = (f[0].unwrap(), f[1].unwrap());
        let (indent, callee) = (grp(source, &f, 1), grp(source, &f, 2));
        let Some(end) = closing(source, fe - 1) else { continue };
        let tail = &source[end + 1..];
        let k = tail.iter().position(|&c| c != ' ' && c != '\t').unwrap_or(tail.len());
        let cal: String = callee.iter().collect();
        if tail.get(k) != Some(&';') || ["if", "while", "for", "switch"].contains(&cal.as_str()) {
            continue;
        }
        let before = {
            let b = &source[..fs];
            let e = b.iter().rposition(|&c| !py_isspace(c)).map_or(0, |q| q + 1);
            &b[..e]
        };
        if !matches!(before.last(), Some(';') | Some('{') | Some('}')) {
            continue;
        }
        let args = arguments(&source[fe..end]);
        for index in 0..args.len() {
            if let Some(parts) = split(&p, &args[index], &narrow) {
                if !args.iter().enumerate().any(|(at, o)| at != index && (calls(&p, o) || p.assigns.search(o, 0).is_some())) {
                    let stop = end + source[end..].iter().position(|&c| c == ';').unwrap() + 1;
                    sites.push(Site { start: fs, stop, indent: indent.to_vec(), callee: callee.to_vec(), args: args.clone(), index, parts });
                    break;
                }
            }
        }
    }
    let mut out = vec![];
    for s in sites.iter().take(MAX_SITES) {
        for compound in [true, false] {
            let mut used = s.args.clone();
            let pr = &s.parts;
            used[s.index] = if compound {
                join(&[&pr.cast, &cs(LOCAL)])
            } else {
                join(&[&pr.cast, &cs("("), &cs(LOCAL), &cs(" "), &pr.op, &cs(" "), &pr.rest, &cs(")")])
            };
            let mut lines: Vec<Text> = vec![cs("{"), cs(&format!("    s32 {LOCAL};")), join(&[&cs(&format!("    {LOCAL} = ")), &pr.call, &cs(";")])];
            if compound {
                lines.push(join(&[&cs(&format!("    {LOCAL} ")), &pr.op, &cs("= "), &pr.rest, &cs(";")]));
            }
            lines.push(join(&[&cs("    "), &s.callee, &cs("("), &used.join(&[',', ' '][..]), &cs(");")]));
            lines.push(cs("}"));
            let block: Text = lines.iter().map(|l| join(&[&s.indent, l])).collect::<Vec<_>>().join(&'\n');
            out.push((cs("narrow_call_result_stage"), join(&[&source[..s.start], &block, &source[s.stop..]])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_call_result_stage.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
