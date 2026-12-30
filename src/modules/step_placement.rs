//! step_placement.py: hoist a one-step update earlier or split a post-incremented index out of a statement.
use super::c_scan::enclosing_block;
use super::csource::{find_char, rfind_char, strip};
use super::integer_repair_support::{address_taken, edit, split_args, view, View, IDENT, INTEGER};
use super::pattern_repairs::{close_paren, finditer, lstrip, re, re_m, rstrip};
use super::wave10_p_util::{gn, gspan};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY_HOIST: &str = "local_step_hoist";
const FAMILY_SPLIT: &str = "index_postinc_statement";
const LIMIT: usize = 12;
const POSITIONS: usize = 4;
const KEYWORDS: [&str; 9] = ["if", "else", "for", "while", "do", "return", "switch", "case", "sizeof"];

fn esc(t: &[char]) -> String {
    escape(t).into_iter().collect()
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// A parameter or a local of the function itself: a global, stepped early or in place of a value, is another program.
fn local(part: &View, name: &[char]) -> bool {
    let en = esc(name);
    let declared = re(&format!(r"(?<![\w.>]){INTEGER}\s+{en}\s*[;,=)]"));
    // the function's own header starts after the last `;` or `}` before its brace
    let header = part.clean[..part.opening].iter().rposition(|&c| c == ';' || c == '}').map_or(0, |p| p + 1);
    let outer = re(&format!(r"(?<![\w.>])(?:extern|static)\b[^;{{}}]*\b{en}\b"));
    declared.search(&part.clean[header..part.end], 0).is_some()
        && outer.search(&part.clean[header..part.end], 0).is_none()
        && !address_taken(part.body(), name)
}

fn boundaries(clean: &[char], opening: usize, stop: usize) -> Vec<usize> {
    let mut found = vec![opening + 1];
    let (mut braces, mut parens) = (0i64, 0i64);
    let punct_re = re(r"[(){};]");
    let tail_re = re(r"\s*(?:else|while)\b");
    for mark in finditer(&punct_re, clean, opening + 1, stop) {
        let ch = clean[mark[0].unwrap()];
        parens += (ch == '(') as i64 - (ch == ')') as i64;
        braces += (ch == '{') as i64 - (ch == '}') as i64;
        let end = mark[1].unwrap();
        if (ch == ';' || ch == '}') && braces == 0 && parens == 0 && tail_re.match_at(&clean[end..], 0).is_none() {
            found.push(end);
        }
    }
    found
}

fn positions(source: &[char], part: &View, statement: usize, name: &[char]) -> Vec<usize> {
    let clean = &part.clean;
    let Some(opening) = enclosing_block(clean, statement as isize, part.opening as isize) else {
        return vec![];
    };
    if opening < part.opening as isize {
        return vec![];
    }
    let en = esc(name);
    let name_re = re(&format!(r"(?<![\w.>]){en}\b"));
    let leaves_re = re(r"\b(?:return|goto|break|continue|case|default)\b|(?m:^[ \t]*\w+\s*:(?!:))");
    let mut found = Vec::new();
    for at in boundaries(clean, opening as usize, statement).into_iter().rev() {
        let passed = &clean[at..statement];
        if strip(passed).is_empty() {
            continue;
        }
        if name_re.search(passed, 0).is_some() || leaves_re.search(passed, 0).is_some() {
            break;
        }
        let line = (find_char(source, '\n', at) + 1) as usize;
        if 0 < line && line <= statement && strip(&source[at..line]).is_empty() {
            found.push(line);
        }
    }
    found.truncate(POSITIONS);
    found
}

fn hoists(source: &[char], part: &View) -> Vec<Text> {
    let clean = &part.clean;
    let mut out = Vec::new();
    let step_re = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<text>(?P<var>{IDENT})\s*(?:\+\+|--|[-+]=\s*(?:0[xX][0-9a-fA-F]+|\d+))\s*;)[ \t]*\n"
    ));
    for step in finditer(&step_re, clean, part.opening, part.end) {
        let name = gn(clean, &step, &step_re, "var");
        if !matches!(rstrip(&clean[..step[0].unwrap()]).last(), Some(';' | '{' | '}')) || !local(part, &name) {
            continue;
        }
        let indent = gn(clean, &step, &step_re, "indent");
        let (ts, te) = gspan(&step, &step_re, "text").unwrap();
        let mut line = indent;
        line.extend_from_slice(&source[ts..te]);
        line.push('\n');
        for at in positions(source, part, step[0].unwrap(), &name) {
            out.push(edit(source, &[(at, at, line.clone()), (step[0].unwrap(), step[1].unwrap(), vec![])]));
        }
    }
    if re(r"\b(?:for|while|do|goto)\b").search(part.body(), 0).is_some() {
        return out;
    }
    let call_re = re(&format!(r"(?<![\w.>])(?P<callee>{IDENT})\s*\("));
    let arg_pat = cs(&format!(r"(?P<var>{IDENT})\s*(?P<op>[-+])\s*(?P<amount>0[xX][0-9a-fA-F]+|\d+)[uUlL]*"));
    let arg_re = re(&format!(r"(?P<var>{IDENT})\s*(?P<op>[-+])\s*(?P<amount>0[xX][0-9a-fA-F]+|\d+)[uUlL]*"));
    let indent_re = re(r"[ \t]*");
    for call in finditer(&call_re, clean, part.opening, part.end) {
        let callee = gn(clean, &call, &call_re, "callee");
        let call_start = call[0].unwrap();
        let call_end = call[1].unwrap();
        let Some(end) = close_paren(clean, call_end - 1).filter(|&e| e != 0) else { continue };
        if KEYWORDS.iter().any(|k| cs(k) == callee) {
            continue;
        }
        let start = (rfind_char(source, '\n', call_start) + 1) as usize;
        if !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}')) {
            continue;
        }
        for (first, last) in split_args(&clean[call_end..end - 1]) {
            let text = &clean[call_end + first..call_end + last];
            let stripped = strip(text);
            let Some(argument) = fullmatch(&[&arg_pat], 0, stripped) else { continue };
            let name = gn(stripped, &argument, &arg_re, "var");
            let en = esc(&name);
            let name_re = re(&format!(r"(?<![\w.>]){en}\b"));
            if !local(part, &name)
                || name_re.search(&clean[end..part.end], 0).is_some()
                || name_re.find_all(&clean[start..end]).len() != 1
            {
                continue;
            }
            let op = gn(stripped, &argument, &arg_re, "op");
            let amount = gn(stripped, &argument, &arg_re, "amount");
            let where_pos = call_end + first + text.len() - lstrip(text).len();
            let ind_m = indent_re.match_at(&source[start..], 0).unwrap();
            let indent = st(&source[start..start + ind_m[1].unwrap()]);
            let line = cs(&format!("{indent}{} {}= {};\n", st(&name), st(&op), st(&amount)));
            let mut pos_list = vec![start];
            pos_list.extend(positions(source, part, start, &name));
            for at in pos_list {
                out.push(edit(
                    source,
                    &[(at, at, line.clone()), (where_pos, where_pos + stripped.len(), name.clone())],
                ));
            }
        }
    }
    out
}

fn splits(source: &[char], part: &View) -> Vec<Text> {
    let clean = &part.clean;
    let mut out = Vec::new();
    let indexed_re = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<text>[^\n;{{}}]*\[\s*(?P<var>{IDENT})(?P<op>\+\+|--)\s*\][^\n;{{}}]*;)[ \t]*$"
    ));
    let eq_re = re(r"(?<![=!<>])=(?!=)");
    let call_re = re(&format!(r"(?<![\w.>])(?P<callee>{IDENT})\s*\("));
    let ret_re = re(r"\s*return\b");
    for hit in finditer(&indexed_re, clean, part.opening, part.end) {
        let name = gn(clean, &hit, &indexed_re, "var");
        let (ts, te) = gspan(&hit, &indexed_re, "text").unwrap();
        let text = &clean[ts..te];
        let en = esc(&name);
        if !matches!(rstrip(&clean[..hit[0].unwrap()]).last(), Some(';' | '{' | '}'))
            || eq_re.search(text, 0).is_none()
            || re(&format!(r"(?<![\w.>]){en}\b")).find_all(text).len() != 1
            || finditer(&call_re, text, 0, text.len()).iter().any(|c| {
                let callee = gn(text, c, &call_re, "callee");
                !KEYWORDS.iter().any(|k| cs(k) == callee)
            })
            || ret_re.match_at(text, 0).is_some()
        {
            continue;
        }
        let operator = gspan(&hit, &indexed_re, "op").unwrap().0;
        let op = gn(clean, &hit, &indexed_re, "op");
        let indent = gn(clean, &hit, &indexed_re, "indent");
        out.push(edit(
            source,
            &[
                (operator, operator + 2, vec![]),
                (te, te, cs(&format!("\n{}{}{};", st(&indent), st(&name), st(&op)))),
            ],
        ));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|volatile)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut out: Vec<(String, Text)> = Vec::new();
    for child in splits(source, &part) {
        let pair = (FAMILY_SPLIT.to_string(), child);
        if !out.contains(&pair) {
            out.push(pair);
        }
    }
    for child in hoists(source, &part) {
        let pair = (FAMILY_HOIST.to_string(), child);
        if !out.contains(&pair) {
            out.push(pair);
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "step_placement.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}
