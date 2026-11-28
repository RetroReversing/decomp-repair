//! call_span_locals.py: a call's span of two arguments (`i * W`, `i * W + W - 1`) staged in halfword locals.
//! `variants` answers `None` (keep the Python) only when `int(text, 0)` of a width literal would raise (a decimal literal
//! with a leading zero) or the number does not fit an `i128`.
use super::csource::{blank, find};
use super::pattern_repairs::{close_paren, finditer, group, re, rstrip, slice, slice_from, span};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "call_span_locals";
const LIMIT: usize = 8;
const TYPES: [&str; 3] = ["s16", "u16", "s32"];
const KEYWORDS: [&str; 6] = ["if", "while", "for", "switch", "return", "sizeof"];
const NUMBER: &str = r"(?:0[xX][\da-fA-F]+|\d+)";

/// `int(text, 0)` for the literals `_NUMBER` admits.
fn int0(t: &[char]) -> Option<i128> {
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return super::pattern_repairs::py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    super::pattern_repairs::py_int(t, 10)
}

/// `_arguments(clean, opening, stop)`.
fn arguments(clean: &[char], opening: usize, stop: usize) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut last) = (vec![], 0i64, opening + 1);
    for at in opening + 1..stop.saturating_sub(1) {
        match clean[at] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                spans.push((last, at));
                last = at + 1;
            }
            _ => {}
        }
    }
    spans.push((last, stop - 1));
    spans
}

/// `_plain(text)`: `re.sub(r'\s+', '', text)`.
fn plain(text: &[char]) -> Text {
    text.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

/// `text.strip()`.
fn strip(t: &[char]) -> Text {
    super::csource::strip(t).to_vec()
}

fn far_forms(index: &[char], width: i128, near: &[char]) -> BTreeSet<Text> {
    let base: String = plain(near).iter().collect();
    let idx: String = index.iter().collect();
    [
        format!("{base}+{}", width - 1),
        format!("({base})+{}", width - 1),
        format!("{base}+{width}-1"),
        format!("({base}+{width})-1"),
        format!("(({idx}+1)*{width})-1"),
        format!("({idx}+1)*{width}-1"),
    ]
    .iter()
    .map(|s| cs(s))
    .collect()
}

struct Pair { i: usize, j: usize, near: Text, width: i128 }

/// `_pairs(arguments)`; `Err` when `int(.., 0)` raises.
fn pairs(arguments: &[Text]) -> Option<Vec<Pair>> {
    let near_re = re(&format!(r"([A-Za-z_]\w*)\s*(?:\*\s*({NUMBER})|<<\s*({NUMBER}))\Z"));
    let (mut found, mut used) = (vec![], BTreeSet::new());
    for (i, text) in arguments.iter().enumerate() {
        let t = strip(text);
        let Some(m) = near_re.match_at(&t, 0)else { continue };
        let width = if m[4].is_some() {
            int0(group(&t, &m, 2))?
        } else if m[6].is_some() {
            let sh = int0(group(&t, &m, 3))?;
            if sh >= 120 || sh < 0 { return None; }
            1i128 << sh
        } else {
            continue;
        };
        if width < 2 {
            continue;
        }
        let forms = far_forms(group(&t, &m, 1), width, &t);
        for (j, other) in arguments.iter().enumerate() {
            if j != i && !used.contains(&j) && forms.contains(&plain(other)) {
                found.push(Pair { i, j, near: t.clone(), width });
                used.insert(j);
                break;
            }
        }
    }
    Some(found)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let mut out: Vec<(Text, Text)> = vec![];
    let region = slice(&clean, sp.0, sp.1);
    let call_re = re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\(");
    let span_re = re(r"\bspan0\b|\bend0\b");
    let indent_re = re(r"[ \t]*$");
    for call in call_re.find_all(region) {
        let start = sp.0 + call[0].unwrap();
        let opening = sp.0 + call[1].unwrap() - 1;
        let id: String = group(region, &call, 1).iter().collect();
        let before = rstrip(slice(&clean, 0, start));
        let last = before.last().copied();
        if KEYWORDS.contains(&id.as_str()) || !matches!(last, Some(';' | '{' | '}' | ':')) {
            continue;
        }
        let Some(stop) = close_paren(&clean, opening) else { continue };
        if !super::pattern_repairs::lstrip(slice_from(&clean, stop)).starts_with(&[';']) {
            continue;
        }
        let end = stop + clean[stop..].iter().position(|&c| c == ';').unwrap() + 1;
        let spans = arguments(&clean, opening, stop);
        let texts: Vec<Text> = spans.iter().map(|&(a, b)| slice(source, a, b).to_vec()).collect();
        let prs = pairs(&texts)?;
        if prs.is_empty() || span_re.search(&clean, 0).is_some() {
            continue;
        }
        let ind = indent_re.search(slice(source, 0, start), 0).unwrap();
        let before_src = slice(source, 0, start);
        let indent: Text = before_src[ind[0].unwrap()..ind[1].unwrap()].to_vec();
        let one = &prs[..1];
        let choices: Vec<&[Pair]> = if prs.len() > 1 { vec![&prs[..], one] } else { vec![&prs[..]] };
        for chosen in choices {
            for kind in TYPES {
                let mut statement: Text = source[start..end].to_vec();
                let mut edits: Vec<((usize, usize), Text)> = vec![];
                for (k, p) in chosen.iter().enumerate() {
                    edits.push((spans[p.i], cs(&format!("span{k}"))));
                    edits.push((spans[p.j], cs(&format!("end{k} - 1"))));
                }
                edits.sort();
                for ((a, b), text) in edits.into_iter().rev() {
                    let seg = slice(source, a, b);
                    let lead = seg.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
                    let mut ns: Text = slice(&statement, 0, a - start).to_vec();
                    ns.extend_from_slice(&seg[..lead]);
                    ns.extend(text);
                    ns.extend_from_slice(slice_from(&statement, b - start));
                    statement = ns;
                }
                let mut lines: Vec<String> = chosen.iter().enumerate().map(|(k, p)| format!("{kind} span{k} = {};", p.near.iter().collect::<String>())).collect();
                lines.extend(chosen.iter().enumerate().map(|(k, p)| format!("{kind} end{k} = span{k} + {};", p.width)));
                let ind_s: String = indent.iter().collect();
                let mut body: Text = vec![];
                for line in &lines {
                    body.extend(cs(&format!("\n{ind_s}    {line}")));
                }
                body.extend(cs(&format!("\n{ind_s}    ")));
                body.extend(statement);
                let mut text: Text = slice(source, 0, start).to_vec();
                text.push('{');
                text.extend(body);
                text.extend(cs(&format!("\n{ind_s}}}")));
                text.extend_from_slice(slice_from(source, end));
                out.push((cs(FAMILY), text));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    let _ = span;
    let _ = finditer;
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_span_locals.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
