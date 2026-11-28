//! folded_zero_flag.py: m2c's `(0 & 0x10)`: a flag the game held in a register, set to zero and tested later.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "folded_zero_flag";
const NAME: &str = "zero_flag";

fn re(s: &str, flags: u32) -> Regex {
    rx(&[&cs(s)], flags)
}

fn starts_with_at(t: &[char], i: usize, p: &str) -> bool {
    let p = cs(p);
    i + p.len() <= t.len() && t[i..i + p.len()] == p[..]
}

/// The offsets where the statements of the block holding `at` begin, up to the one holding `at`.
fn statements(body: &[char], at: usize) -> Vec<usize> {
    let (mut depth, mut opening) = (0i32, None);
    for i in (0..=at).rev() {
        if body[i] == '}' {
            depth += 1;
        } else if body[i] == '{' {
            if depth == 0 {
                opening = Some(i);
                break;
            }
            depth -= 1;
        }
    }
    let opening = match opening {
        Some(o) => o,
        None => return vec![],
    };
    let (mut starts, mut depth, mut begin) = (vec![], 0i32, true);
    for i in opening + 1..=at {
        let ch = body[i];
        if begin && !py_isspace(ch) && depth == 0 {
            if !starts_with_at(body, i, "else") {
                starts.push(i);
            }
            begin = false;
        }
        if matches!(ch, '(' | '{' | '[') {
            depth += 1;
        } else if matches!(ch, ')' | '}' | ']') {
            depth -= 1;
            begin = begin || (ch == '}' && depth == 0);
        } else if (ch == ';' || ch == ':') && depth == 0 {
            begin = true;
        }
    }
    starts
}

fn find_nl(t: &[char], from: isize) -> isize {
    let from = from.max(0) as usize;
    (from..t.len()).find(|&i| t[i] == '\n').map_or(-1, |i| i as isize)
}

/// `variants(source, name)`: [(family, child)].
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let span = match find(source, name) {
        Some(s) => s,
        None => return vec![],
    };
    if re(&format!(r"\b{NAME}\b"), 0).search(source, 0).is_some() {
        return vec![];
    }
    let body = blank(&source[span.0..span.1]);
    let use_re = re(r"\(\s*0\s*&\s*(0[xX][0-9A-Fa-f]+|[1-9]\d*)\s*\)", 0);
    let uses = use_re.find_all(&body);
    let opening = body.iter().position(|&c| c == '{');
    let opening = match (uses.is_empty(), opening) {
        (false, Some(o)) => o,
        _ => return vec![],
    };
    let label_re = re(r"^[ \t]*(?:case\b[^:\n]*|default[ \t]*):[ \t]*\n", MULTILINE);
    let mut placements: [Vec<usize>; 3] = [vec![], vec![], vec![]];
    for u in &uses {
        let starts = statements(&body, u[0].unwrap());
        if starts.is_empty() {
            return vec![];
        }
        let test = *starts.last().unwrap();
        let labels: Vec<usize> = label_re.find_all(&body[..test]).iter().map(|m| m[1].unwrap()).collect();
        let mut earlier = if starts.len() > 1 { starts[starts.len() - 2] } else { test };
        if let Some(&l) = labels.last() {
            if l > earlier {
                earlier = l;
            }
        }
        placements[0].push(earlier);
        placements[1].push(test);
    }
    let mut head = opening + 1;
    let decl = re(r"\s*(?:(?!return\b)[A-Za-z_]\w*[\s*]+)+[A-Za-z_]\w*\s*(?:\[[^\]\n]*\]\s*)*;", 0);
    while let Some(f) = decl.match_at(&body, head) {
        head = f[1].unwrap();
    }
    placements[2].push(head);
    let original = &source[span.0..span.1];
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    for places in &placements {
        let mut edits: Vec<(usize, usize, Text)> = uses
            .iter()
            .map(|m| {
                let mut r = cs(&format!("({NAME} & "));
                r.extend_from_slice(&body[m[2].unwrap()..m[3].unwrap()]);
                r.push(')');
                (m[0].unwrap(), m[1].unwrap(), r)
            })
            .collect();
        let mut ats = places.clone();
        ats.sort();
        ats.dedup();
        for at in ats {
            let line = original[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let prefix = &original[line..at];
            if prefix.iter().any(|&c| !py_isspace(c)) {
                let at_line = if original[at - 1] != '\n' { (find_nl(original, at as isize - 1) + 1) as usize } else { at };
                edits.push((at_line, at_line, cs(&format!("    {NAME} = 0;\n"))));
            } else {
                let indent: Text = original[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
                let mut r = indent;
                r.extend(cs(&format!("{NAME} = 0;\n")));
                edits.push((line, line, r));
            }
        }
        edits.push((opening + 1, opening + 1, cs(&format!("\n    s32 {NAME};"))));
        edits.sort();
        edits.reverse();
        let mut text = original.to_vec();
        for (a, b, r) in edits {
            let mut t = text[..a].to_vec();
            t.extend(r);
            t.extend_from_slice(&text[b..]);
            text = t;
        }
        if !seen.contains(&text) {
            seen.push(text.clone());
            let mut child = source[..span.0].to_vec();
            child.extend(text);
            child.extend_from_slice(&source[span.1..]);
            out.push((cs(FAMILY), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "folded_zero_flag.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
