//! switch_arm_tail_calls.py: a call after a switch whose arguments the arms assigned, written as one call at the end of
//! each arm. Public Python-named function: `variants(source, name)`. The typed `_scan` kernels (`top_pieces`,
//! `top_level_flags`) answer as the pure Python loops do, so the loops are ported.
use super::cs;
use super::csource::{strip, sub};
use super::escape;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, slice_from};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Edit = (usize, usize, Text);

const FAMILY: &str = "switch_arm_tail_calls";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn t_of(s: &str) -> Text {
    s.chars().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn fullmatch(pattern: &str, text: &[char]) -> bool {
    re(&format!(r"(?:{pattern})\Z")).match_at(text, 0).is_some()
}
fn count(pattern: &str, text: &[char]) -> usize {
    re(pattern).find_all(text).len()
}
fn blank(t: &[char]) -> bool {
    t.iter().all(|c| py_isspace(*c))
}

/// `_split(text)`: the top-level comma pieces, stripped.
fn split(text: &[char]) -> Vec<Text> {
    let (mut parts, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (at, &c) in text.iter().enumerate() {
        depth += "([{".contains(c) as i64 - ")]}".contains(c) as i64;
        if c == ',' && depth == 0 {
            parts.push(strip(&text[start..at]).to_vec());
            start = at + 1;
        }
    }
    parts.push(strip(&text[start..]).to_vec());
    parts
}

/// `_top_level(text, 0)`: whether each offset is outside every bracket (after its own character).
fn top_level(text: &[char]) -> Vec<bool> {
    let mut depth = 0i64;
    text.iter()
        .map(|&c| {
            if "([{".contains(c) {
                depth += 1;
            } else if ")]}".contains(c) {
                depth -= 1;
            }
            depth == 0
        })
        .collect()
}

/// `_arms(clean, body_start, body_end)`.
fn arms(clean: &[char], body_start: usize, body_end: usize) -> Vec<(usize, usize)> {
    let label = re(r"\b(?:case\b[^:;{}?]*|default)\s*:");
    let word = re(r"\w");
    let mut labels: Vec<(usize, usize)> = vec![];
    let mut depth = 0i64;
    for at in body_start..body_end {
        let c = clean[at];
        if "([{".contains(c) {
            depth += 1;
        } else if ")]}".contains(c) {
            depth -= 1;
        } else if depth == 0 && (starts(clean, at, "case") || starts(clean, at, "default")) {
            if let Some(hit) = label.match_at(clean, at) {
                if at == body_start || word.match_at(&clean[at - 1..at], 0).is_none() {
                    labels.push((hit[0].unwrap(), hit[1].unwrap()));
                }
            }
        }
    }
    // stacked labels (`case 1: case 2:`) share one arm: a label with nothing before the next one has none of its own
    (0..labels.len())
        .map(|k| (labels[k].1, if k + 1 < labels.len() { labels[k + 1].0 } else { body_end }))
        .filter(|&(start, stop)| stop == body_end || !blank(&clean[start..stop]))
        .collect()
}

fn starts(t: &[char], at: usize, p: &str) -> bool {
    let n = p.chars().count();
    at + n <= t.len() && t[at..at + n].iter().copied().eq(p.chars())
}

fn decl_pattern(var: &str) -> String {
    format!(r"^\s*(?:register\s+|volatile\s+|unsigned\s+|signed\s+)*\w+[\s*]+{var}\s*;")
}

/// `_inline_byte_temps(source, name)`.
fn inline_byte_temps(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let temp = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*({IDENT}\s*&\s*0[xX][0-9A-Fa-f]+)\s*;"));
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(&re(r"\bswitch\s*\("), clean, part.opening + 1, part.end) {
        let Some(shut) = close_paren(clean, hit[1].unwrap() - 1) else { continue };
        let Some(block) = re(r"\s*\{").match_at(slice_from(clean, shut), 0) else { continue };
        let Some(end) = close(clean, shut + block[1].unwrap() - 1, '{', '}') else { continue };
        for (start, stop) in arms(clean, shut + block[1].unwrap(), end - 1) {
            let text = slice(clean, start, stop);
            let flat = top_level(text);
            for assign in temp.find_all(text) {
                let var = group(text, &assign, 1).to_vec();
                let expr = sub(&re(r"\s+"), group(text, &assign, 2), &[' ']);
                let v = esc(&var);
                let word = format!(r"(?<![\w.>]){v}\b");
                let everywhere = count(&word, body);
                let declared = re_m(&decl_pattern(&v)).find_all(slice(clean, 0, part.end)).len();
                let here = count(&word, text);
                let sets = count(&format!(r"(?<![\w.>]){v}\s*=(?!=)"), body);
                let (a0, a1) = (assign[0].unwrap(), assign[1].unwrap());
                if !flat[a0] || everywhere - declared != here || sets != 1 {
                    continue;
                }
                edits.push((start + a0, start + a1, vec![]));
                for u in re(&word).find_all(text) {
                    if !(a0 <= u[0].unwrap() && u[0].unwrap() < a1) {
                        edits.push((start + u[0].unwrap(), start + u[1].unwrap(), t_of(&format!("({})", st(&expr)))));
                    }
                }
            }
        }
    }
    if edits.is_empty() { None } else { Some(edit(source, &edits)) }
}

struct Arm {
    start: usize,
    stop: usize,
    tail: Option<usize>,
    values: Vec<(Text, Text)>,
    sequence: Vec<(usize, usize, Text, Text)>,
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out: Vec<(String, Text)> = vec![];
    let assign_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*([^;=][^;]*);"));
    for hit in finditer(&re(r"\bswitch\s*\("), clean, part.opening + 1, part.end) {
        let Some(shut) = close_paren(clean, hit[1].unwrap() - 1) else { continue };
        let Some(block) = re(r"\s*\{").match_at(slice_from(clean, shut), 0) else { continue };
        let open_at = shut + block[1].unwrap() - 1;
        let end = close(clean, open_at, '{', '}');
        let call = end.and_then(|e| re(&format!(r"\s*(({IDENT})\s*\(([^;]*)\)\s*;)")).match_at(slice_from(clean, e), 0));
        let (Some(call), Some(end)) = (call, end) else { continue };
        let tailtext = slice_from(clean, end);
        let func = group(tailtext, &call, 2).to_vec();
        if ["if", "while", "for", "switch", "return"].iter().any(|k| func == t_of(k)) {
            continue;
        }
        let args = split(group(tailtext, &call, 3));
        let names: Vec<&Text> = args.iter().filter(|a| fullmatch(IDENT, a)).collect();
        let arm_spans = arms(clean, open_at + 1, end - 1);
        if names.is_empty() || arm_spans.len() < 2 {
            continue;
        }
        let mut per_arm: Vec<Arm> = vec![];
        let mut usable = true;
        for &(start, stop) in &arm_spans {
            let text = slice(clean, start, stop);
            if re(r"\b(?:return|goto|continue)\b").search(text, 0).is_some() || count(r"\bbreak\b", text) > 1 {
                usable = false;
                break;
            }
            let tail = re(r"\bbreak\s*;\s*\Z").search(text, 0).map(|m| m[0].unwrap());
            // an arm that runs on into the next would make the call there too
            if (count(r"\bbreak\b", text) == 1 && tail.is_none()) || (tail.is_none() && stop != end - 1) {
                usable = false;
                break;
            }
            let flat = top_level(text);
            let mut values: Vec<(Text, Text)> = vec![];
            let mut sequence = vec![];
            for assign in assign_re.find_all(text) {
                let v = group(text, &assign, 1).to_vec();
                let a0 = assign[0].unwrap();
                if flat[a0] && names.contains(&&v) && rstrip(&text[..a0]).last() != Some(&'=') {
                    let (e0, e1) = (assign[4].unwrap(), assign[5].unwrap());
                    let expr = strip(slice(source, start + e0, start + e1)).to_vec();
                    match values.iter_mut().find(|(k, _)| *k == v) {
                        Some(slot) => slot.1 = expr.clone(),
                        None => values.push((v.clone(), expr.clone())),
                    }
                    sequence.push((a0, assign[1].unwrap(), v, expr));
                }
            }
            per_arm.push(Arm { start, stop, tail, values, sequence });
        }
        if !usable || !per_arm.iter().any(|a| !a.values.is_empty()) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(end, end + call[3].unwrap(), vec![])];
        let mut removed: Vec<(Text, Vec<(usize, usize)>)> = vec![];
        let body = slice(clean, part.opening, part.end);
        let mut replaced: Vec<(Text, usize)> = vec![];
        let bump = |replaced: &mut Vec<(Text, usize)>, var: &Text| match replaced.iter_mut().find(|(k, _)| k == var) {
            Some(s) => s.1 += 1,
            None => replaced.push((var.clone(), 1)),
        };
        for arm in &per_arm {
            let (start, stop) = (arm.start, arm.stop);
            let mut new_args: Vec<String> = vec![];
            for arg in &args {
                let got = if fullmatch(IDENT, arg) { arm.values.iter().find(|(k, _)| k == arg).map(|(_, v)| v.clone()) } else { None };
                let mut value = got.clone().unwrap_or_else(|| arg.clone());
                if got.is_some() && !fullmatch(r"[\w.]+|\(\s*\w[\w\s*]*\)\s*[\w.&]+|&\s*\w+", &value) {
                    value = t_of(&format!("({})", st(&value)));
                }
                new_args.push(st(&value));
            }
            let copy = format!("{}({});", st(&func), new_args.join(", "));
            let mut at = match arm.tail {
                Some(t) => start + t,
                None => stop,
            };
            let rfind = |upto: usize| source[..upto].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
            let line_start = rfind(at);
            let lead = &source[line_start..at];
            let standalone = arm.tail.is_some() && blank(lead);
            let indent: String = if standalone {
                st(lead)
            } else {
                let line = &source[rfind(start)..];
                let n = line.iter().take_while(|c| **c == ' ' || **c == '\t').count();
                format!("{}  ", st(&line[..n]))
            };
            if standalone {
                at = line_start;
            }
            let insert = if standalone {
                format!("{indent}{copy}\n")
            } else if arm.tail.is_some() {
                format!("{copy}\n{indent}")
            } else {
                format!("\n{indent}{copy}")
            };
            edits.push((at, at, t_of(&insert)));
            let text = slice(clean, start, stop);
            let vars: BTreeSet<&Text> = arm.sequence.iter().map(|i| &i.2).collect();
            for var in vars {
                for read in re(&format!(r"(?<![\w.>]){}\b(?!\s*=(?!=))", esc(var))).find_all(text) {
                    let rs = read[0].unwrap();
                    let before: Vec<&(usize, usize, Text, Text)> = arm.sequence.iter().filter(|i| i.1 <= rs && i.2 == *var).collect();
                    if !before.is_empty() && !arm.sequence.iter().any(|i| i.0 <= rs && rs < i.1) {
                        let mut value = before.last().unwrap().3.clone();
                        if !fullmatch(r"[\w.]+|&\s*\w+", &value) {
                            value = t_of(&format!("({})", st(&value)));
                        }
                        edits.push((start + rs, start + read[1].unwrap(), value));
                        bump(&mut replaced, var);
                    }
                }
            }
            for (x, y, var, _) in &arm.sequence {
                match removed.iter_mut().find(|(k, _)| k == var) {
                    Some(s) => s.1.push((start + x, start + y)),
                    None => removed.push((var.clone(), vec![(start + x, start + y)])),
                }
            }
        }
        for (var, spans) in &removed {
            let v = esc(var);
            let seen = count(&format!(r"(?<![\w.>]){v}\b"), body);
            let written = count(&format!(r"(?<![\w.>]){v}\s*=(?!=)"), body);
            let declared = re_m(&decl_pattern(&v)).find_all(slice(clean, 0, part.end)).len();
            let rep = replaced.iter().find(|(k, _)| k == var).map_or(0, |s| s.1) as i64;
            if seen as i64 - rep - written as i64 - declared as i64 - 1 <= 0 {
                for &(x, y) in spans {
                    edits.push((x, y, vec![]));
                }
            }
        }
        let tailed = edit(source, &edits);
        out.push((FAMILY.to_string(), tailed.clone()));
        if let Some(inlined) = inline_byte_temps(&tailed, name) {
            if inlined != tailed {
                out.push((FAMILY.to_string(), inlined));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_arm_tail_calls.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacked_labels_get_the_call_once() {
        let source = t_of("void f(int k) {\n    int a;\n    switch (k) {\n    case 1:\n    case 2:\n        a = 3;\n        break;\n    default:\n        a = 4;\n        break;\n    }\n    g(a);\n}\n");
        let got = st(&variants(&source, &t_of("f"))[0].1);
        assert_eq!(got.matches("g(").count(), 2, "{got}");
        assert!(got.contains("g(3);") && got.contains("g(4);"), "{got}");
    }

    #[test]
    fn an_arm_that_runs_on_gets_no_child() {
        let source = t_of("void f(int k) {\n    int a;\n    switch (k) {\n    case 1:\n        a = 3;\n    default:\n        a = 4;\n        break;\n    }\n    g(a);\n}\n");
        assert!(variants(&source, &t_of("f")).is_empty());
    }
}
