//! call_arg_register_locals.py: a loop's call arguments carried by the locals m2c named after argument registers.
//! Complete; `variants` answers `None` (ni) only where Python's `clean.find(';')` fails and its `-1` slice is used.
use super::integer_repair_support::{edit, split_args, view};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice};
use super::wave3_m_util::grp;
use super::cs;
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "call_arg_register_locals";

fn declared_re(name: &[char]) -> Regex {
    re_m(&format!(r"^[ \t]*(?:s32|int|u32|long)\s+{}\s*;[ \t]*\n", name.iter().collect::<String>()))
}

fn word_re(name: &[char]) -> Regex {
    re(&format!(r"\b{}\b", name.iter().collect::<String>()))
}

fn declared(body: &[char], name: &[char]) -> Option<(usize, usize)> {
    declared_re(name).search(body, 0).map(|m| (m[0].unwrap(), m[1].unwrap()))
}

fn declared_off(body: &[char], name: &[char]) -> Text {
    match declared(body, name) {
        Some((a, b)) => {
            let mut t = body[..a].to_vec();
            t.extend_from_slice(&body[b..]);
            t
        }
        None => body.to_vec(),
    }
}

/// `_python_block(clean, pos, lo, hi)`: the innermost braces around `pos` as `(open, close)`.
fn block(clean: &[char], pos: usize, lo: usize, hi: usize) -> Option<(usize, usize)> {
    let (mut depth, mut i) = (0i64, pos);
    while i > lo {
        i -= 1;
        if clean[i] == '}' {
            depth += 1;
        } else if clean[i] == '{' {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
    }
    let start = i;
    depth = 0;
    for j in pos..hi.min(clean.len()) {
        if clean[j] == '{' {
            depth += 1;
        } else if clean[j] == '}' {
            if depth == 0 {
                return Some((start, j));
            }
            depth -= 1;
        }
    }
    None
}

fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let body: Text = slice(clean, lo, hi).to_vec();
    let scale_re = re_m(r"^([ \t]*)([A-Za-z_]\w*)\s*=\s*((?:var|temp)_a([0-3]))\s*\*\s*(\d+|0[xX][0-9a-fA-F]+)\s*;[ \t]*$");
    let sum_re = re(r"^\(?\s*([A-Za-z_]\w*)\s*\+\s*([A-Za-z_]\w*)\s*\)?$");
    let call_re = re_m(r"^([ \t]*)([A-Za-z_]\w*)\s*\(");
    for scale in finditer(&scale_re, clean, lo, hi) {
        let (sstart, send) = (scale[0].unwrap(), scale[1].unwrap());
        let indent = grp(clean, &scale, 1).unwrap();
        let temp = grp(clean, &scale, 2).unwrap().to_vec();
        let var = grp(clean, &scale, 3).unwrap().to_vec();
        let number = grp(clean, &scale, 4).unwrap();
        let factor = grp(clean, &scale, 5).unwrap();
        let Some(call) = call_re.match_at(clean, send + 1) else { continue };
        let callee = grp(clean, &call, 2).unwrap();
        if ["if", "while", "for", "switch", "return", "sizeof"].iter().any(|k| callee == &cs(k)[..]) {
            continue;
        }
        let cend = call[1].unwrap();
        let Some(rel) = clean.iter().skip(cend).position(|&c| c == ';') else { return None };
        let semi = cend + rel;
        let text = &clean[cend..semi];
        let mut args = text;
        while let Some(&c) = args.last() { if py_isspace(c) { args = &args[..args.len() - 1] } else { break } }
        while let Some(&c) = args.last() { if c == ')' { args = &args[..args.len() - 1] } else { break } }
        let parts: Vec<&[char]> = split_args(args).into_iter().map(|(a, b)| strip(&args[a..b])).collect();
        if parts.len() < 4 || number != &cs("3")[..] || temp == var {
            continue;
        }
        let wr = word_re(&temp);
        let total: usize = parts.iter().map(|p| wr.find_all(p).len()).sum();
        if wr.find_all(&declared_off(&body, &temp)).len() != 1 + total {
            continue;
        }
        let sums: Vec<Option<Vec<Option<usize>>>> = parts[1..4].iter().map(|p| sum_re.match_at(p, 0)).collect();
        if !sums.iter().all(|m| m.is_some()) {
            continue;
        }
        let sums: Vec<(Text, Text)> = sums.iter().zip(&parts[1..4]).map(|(m, p)| {
            let m = m.as_ref().unwrap();
            (grp(p, m, 1).unwrap().to_vec(), grp(p, m, 2).unwrap().to_vec())
        }).collect();
        if sums.iter().any(|(_, b)| *b != temp) {
            continue;
        }
        let Some(blk) = block(clean, sstart, lo, hi) else { continue };
        let inside = slice(clean, blk.0, blk.1);
        let var_s: String = var.iter().collect();
        let sibling = cs(if var_s.starts_with("var_") { "temp_a3" } else { "var_a3" });
        if sibling == var || declared(&body, &sibling).is_none() || word_re(&sibling).search(inside, 0).is_some() {
            continue;
        }
        let mut carriers: Vec<Text> = vec![];
        for k in ["1", "2"] {
            for prefix in ["temp_a", "var_a"] {
                let local = cs(&format!("{prefix}{k}"));
                if declared(&body, &local).is_some() && word_re(&local).search(inside, 0).is_none() && local != var {
                    carriers.push(local);
                    break;
                }
            }
        }
        if carriers.len() != 2 {
            continue;
        }
        let j = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
        let mut lines: Vec<Text> = vec![j(&[indent, &var, &cs(" = "), &var, &cs(" * "), factor, &cs(";")])];
        let mut newargs: Vec<Text> = vec![parts[0].to_vec()];
        for (local, m) in carriers.iter().zip(&sums[..2]) {
            lines.push(j(&[indent, local, &cs(" = (s32)("), &m.0, &cs(" + "), &var, &cs(");")]));
            newargs.push(j(&[&cs("(void *)"), local]));
        }
        newargs.push(j(&[&sums[2].0, &cs(" + "), &var]));
        let joined = |items: &[Text], sep: &str| -> Text {
            let mut out = vec![];
            for (i, t) in items.iter().enumerate() {
                if i > 0 { out.extend(cs(sep)); }
                out.extend_from_slice(t);
            }
            out
        };
        let mut call_text = joined(&newargs, ", ");
        call_text.push(')');
        let mut edits: Vec<(usize, usize, Text)> = vec![(sstart, send, joined(&lines, "\n")), (cend, semi, call_text)];
        let (da, db) = declared(&body, &sibling).unwrap();
        edits.push((lo + da, lo + db, vec![]));
        for m in word_re(&sibling).find_all(slice(clean, lo, hi)) {
            let at = lo + m[0].unwrap();
            if !(lo + da <= at && at < lo + db) {
                edits.push((at, at + sibling.len(), var.clone()));
            }
        }
        let _ = rstrip;
        return Some(vec![(FAMILY.to_string(), edit(source, &edits))]);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_arg_register_locals.variants" => {
            let r = match variants(&text(a[0]), &text(a[1])) {
                Some(r) => r,
                None => return Some("ni".to_string()),
            };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
