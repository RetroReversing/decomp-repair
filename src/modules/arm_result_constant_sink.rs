//! arm_result_constant_sink.py: a switch arm's constant result written at the arm's `break`, in every arm at once.
//! Complete.
use super::csource::{find_char, rfind_char};
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{rstrip, strip};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "arm_result_constant_sink";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn value_pattern() -> String {
    format!(r"(?:-?\s*{NUMBER}|NULL|\(\s*void\s*\*\s*\)\s*0)")
}

fn no_space(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn is_word(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// `_arms(clean, opening, end)`: `(start, stop)` of each top-level `case`/`default` arm's statements.
fn arms(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut labels: Vec<(usize, usize)> = vec![];
    let mut depth = 0i64;
    let mut at = opening + 1;
    let label = re(r"(?:case\b[^:;{}]*|default\s*):(?!:)");
    while at + 1 < end {
        let c = clean[at];
        if c == '{' || c == '(' {
            depth += 1;
        } else if c == '}' || c == ')' {
            depth -= 1;
        } else if depth == 0 && !crate::scan::py_isalnum(clean[at - 1]) && clean[at - 1] != '_' && !is_word(clean[at - 1]) {
            if let Some(h) = label.match_at(slice(clean, at, end), 0) {
                let e = h[1].unwrap();
                labels.push((at, at + e));
                at += e;
                continue;
            }
        }
        at += 1;
    }
    labels
        .iter()
        .enumerate()
        .map(|(n, &(_, body))| (body, if n + 1 < labels.len() { labels[n + 1].0 } else { end - 1 }))
        .collect()
}

/// `_python_top_statements(clean, start, stop)`.
fn top_statements(clean: &[char], start: usize, stop: usize) -> Vec<usize> {
    let (mut starts, mut depth, mut fresh, mut at) = (vec![], 0i64, true, start);
    while at < stop {
        let c = clean[at];
        if fresh && !py_isspace(c) {
            if depth == 0 {
                starts.push(at);
            }
            fresh = false;
        }
        if "({[".contains(c) {
            depth += 1;
        } else if ")]}".contains(c) {
            depth -= 1;
            if c == '}' && depth == 0 {
                fresh = true;
            }
        } else if c == ';' && depth == 0 {
            fresh = true;
        }
        at += 1;
    }
    starts
}

/// `_nested(text, at)`.
fn nested(text: &[char], at: usize) -> bool {
    let mut depth = 0i64;
    let do_end = re(r"\bdo$");
    let kw_end = re(r"\b(?:switch|for|while)\s*$");
    for pos in (0..at).rev() {
        if text[pos] == '}' {
            depth += 1;
        } else if text[pos] == '{' {
            if depth > 0 {
                depth -= 1;
                continue;
            }
            let head = rstrip(&text[..pos]);
            if do_end.search(head, 0).is_some() {
                return true;
            }
            if head.last() == Some(&')') {
                let mut level = 0i64;
                for back in (0..head.len()).rev() {
                    level += (head[back] == ')') as i64 - (head[back] == '(') as i64;
                    if level == 0 {
                        if kw_end.search(&head[..back], 0).is_some() {
                            return true;
                        }
                        break;
                    }
                }
            }
        }
    }
    false
}

struct Move {
    start: usize,
    stop: usize,
    final_at: usize,
    statement: Text,
}

fn moves(clean: &[char], part: &super::integer_repair_support::View, opening: usize, end: usize) -> Vec<Move> {
    let mut out = vec![];
    let body = slice(clean, part.opening, part.end);
    let value_re = value_pattern();
    let assign = re(&format!(r"({IDENT})\s*=\s*({value_re})\s*;"));
    let final_re = re(r"\bbreak\s*;$");
    let label_re = re_m(&format!(r"(?:^|[;{{}}])\s*(?!default\b){IDENT}\s*:(?!:)"));
    for (start, stop) in arms(clean, opening, end) {
        let text = rstrip(slice(clean, start, stop));
        let Some(fin) = final_re.search(text, 0) else { continue };
        let final_at = start + fin[0].unwrap();
        for at in top_statements(clean, start, final_at) {
            let region = slice(clean, at, final_at);
            let Some(hit) = assign.match_at(region, 0) else { continue };
            let name = &region[hit[2].unwrap()..hit[3].unwrap()];
            let vtext = &region[hit[4].unwrap()..hit[5].unwrap()];
            let value = no_space(vtext);
            let rest = slice(clean, at + hit[1].unwrap(), final_at);
            if strip(rest).is_empty() {
                continue;
            }
            // a global or a member is read by a callee or through a pointer on the way down
            let local = re(&format!(r"(?<![\w.>])(?!(?:return|extern)\b)[A-Za-z_]\w*[ \t*]+{}\s*;", st(&escape(name)))).search(body, 0).is_some();
            if !local && re(r"->|\*\s*\(|M2C_FIELD|(?<!\w)(?!(?:sizeof|if|while|for|switch)\b)[A-Za-z_]\w*\s*\(").search(rest, 0).is_some() {
                continue;
            }
            let eq = re(r"\s*=(?!=)");
            let reads = re(&format!(r"\b{}\b", st(&escape(name))))
                .find_all(rest)
                .iter()
                .any(|m| eq.match_at(slice_from(rest, m[1].unwrap()), 0).is_none());
            if reads
                || re(r"\breturn\b").search(rest, 0).is_some()
                || label_re.search(rest, 0).is_some()
                || re(r"\b(?:case|default)\b").search(rest, 0).is_some()
                || re(r"\b(?:continue)\b").search(rest, 0).is_some()
            {
                continue;
            }
            if re(r"\bbreak\b").find_all(rest).iter().any(|m| !nested(rest, m[0].unwrap())) {
                continue;
            }
            let mut safe = true;
            for goto in re(&format!(r"\bgoto\s+({IDENT})\s*;")).find_all(rest) {
                let target_label = &rest[goto[2].unwrap()..goto[3].unwrap()];
                let pat = re(&format!(
                    r"\b{}\s*:(?!:)((?:\s*{IDENT}\s*:(?!:))*)\s*{}\s*=\s*({value_re})\s*;",
                    st(&escape(target_label)),
                    st(&escape(name))
                ));
                match pat.search(body, 0) {
                    Some(t) if no_space(&body[t[4].unwrap()..t[5].unwrap()]) == value => {}
                    _ => {
                        safe = false;
                        break;
                    }
                }
            }
            if !safe {
                continue;
            }
            let mut statement = name.to_vec();
            statement.extend(cs(" = "));
            statement.extend_from_slice(strip(vtext));
            statement.push(';');
            out.push(Move { start: at, stop: at + hit[1].unwrap(), final_at, statement });
            break;
        }
    }
    out
}

fn apply(source: &[char], chosen: &[&Move]) -> Text {
    let mut edits: Vec<Edit> = vec![];
    for m in chosen {
        let line = (rfind_char(source, '\n', m.start) + 1) as usize;
        let line_end = find_char(source, '\n', m.stop);
        // `source[stop:line_end]` with `line_end == -1` runs to the last character but one
        let tail: &[char] = if line_end >= 0 {
            slice(source, m.stop, line_end as usize)
        } else {
            slice(source, m.stop, source.len().saturating_sub(1))
        };
        if strip(slice(source, line, m.start)).is_empty() && strip(tail).is_empty() {
            edits.push((line, (line_end + 1) as usize, vec![]));
        } else {
            edits.push((m.start, m.stop, vec![]));
        }
        let ls = (rfind_char(source, '\n', m.final_at) + 1) as usize;
        let rest = slice_from(source, ls);
        let indent = st(&rest[..rest.iter().take_while(|&&c| c == ' ' || c == '\t').count()]);
        let mut ins = m.statement.clone();
        ins.push('\n');
        ins.extend(indent.chars());
        edits.push((m.final_at, m.final_at, ins));
    }
    edit(source, &edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut groups: Vec<Vec<Move>> = vec![];
    let brace = re(r"\s*\{");
    for sw in re(r"\bswitch\s*\(").find_all(slice(clean, part.opening, part.end)) {
        let paren = part.opening + sw[1].unwrap() - 1;
        let Some(after) = close(clean, paren, '(', ')') else { continue };
        let Some(b) = brace.match_at(slice_from(clean, after), 0) else { continue };
        let opening = after + b[1].unwrap() - 1;
        if let Some(end) = close(clean, opening, '{', '}') {
            groups.push(moves(clean, &part, opening, end));
        }
    }
    let mut results = vec![];
    for mv in &groups {
        if mv.is_empty() {
            continue;
        }
        results.push((FAMILY.to_string(), apply(source, &mv.iter().collect::<Vec<_>>())));
        if mv.len() > 1 {
            for m in mv.iter().take(LIMIT) {
                results.push((FAMILY.to_string(), apply(source, &[m])));
            }
        }
    }
    let _ = finditer;
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_result_constant_sink.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "arm_result_constant_sink._nested" => {
            let (t, at) = (text(a[0]), int(a[1]));
            if at < 0 || at as usize > t.len() { return Some("ni".into()); }
            Some(b(nested(&t, at as usize)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_global_is_not_moved_past_a_call() {
        let src = |decl: &str| format!("void f(s32 x) {{\n{decl}    switch (x) {{\n    case 1:\n        G = 2;\n        h();\n        break;\n    }}\n}}\n");
        assert!(variants(&cs(&src("")), &cs("f")).is_empty());
        assert!(!variants(&cs(&src("    s32 G;\n")), &cs("f")).is_empty());
    }
}
