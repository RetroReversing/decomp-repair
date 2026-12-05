//! call_tail_store_label.py: stores after an arm's last call moved into a block of their own that the arm jumps to.
//! Complete for every argument.
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice, Edit};
use super::wave3_m_util::{grp, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "call_tail_store_label";
const LIMIT: usize = 8;
const MAX_STATEMENTS: usize = 4;

/// `_plain(text)`: a statement that only computes and stores.
fn plain(text: &[char]) -> bool {
    if re(r"\b(?:return|break|continue|case|default|goto|if|else|while|for|do|switch)\b").search(text, 0).is_some()
        || re(&format!(r"\s*{IDENT}\s*:(?!:)")).match_at(text, 0).is_some()
    {
        return false;
    }
    if re(r"\(\s*\*\s*\w+\s*\)\s*\(").search(text, 0).is_some() {
        return false;
    }
    !finditer(&re(&format!(r"(?<![\w.])({IDENT})(?=\s*\()")), text, 0, text.len())
        .iter()
        .any(|m| grp(text, m, 1).unwrap() != cs("sizeof").as_slice())
}

fn lead(t: &[char]) -> Text {
    t.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[lo.min(clean.len())..].iter().position(|&c| c == '{').map(|p| p + lo) else { return vec![] };
    if opening >= hi { return vec![]; }
    let body = &clean[opening..hi.min(clean.len())];
    let mut labels: Vec<(Text, usize)> = vec![];
    for m in finditer(&re_m(&format!(r"^[ \t]*({IDENT})\s*:(?!:)")), body, 0, body.len()) {
        let l = grp(body, &m, 1).unwrap().to_vec();
        if l == cs("default") { continue; }
        let v = opening + m[0].unwrap();
        match labels.iter_mut().find(|x| x.0 == l) {
            Some(x) => x.1 = v,
            None => labels.push((l, v)),
        }
    }
    let used: Vec<Text> = finditer(&re(IDENT), body, 0, body.len()).iter().map(|m| grp(body, m, 0).unwrap().to_vec()).collect();
    let call = re_m(&format!(r"^[ \t]*(?:\(void\)\s*)?{IDENT}\s*\([^;{{}}]*\)\s*;[ \t]*\n"));
    let statement = re(r"[ \t]*([^;{}\n]+;)[ \t]*\n");
    let goto = re(&format!(r"[ \t]*goto\s+({IDENT})\s*;"));
    let mut result: Vec<Text> = vec![];
    let mut out: Vec<(Text, Text)> = vec![];
    for c in finditer(&call, &clean, opening, hi) {
        let mut at = span(&c, 0).1;
        let mut moved: Vec<(usize, usize)> = vec![];
        while moved.len() < MAX_STATEMENTS {
            let Some(stmt) = statement.match_at(&clean, at) else { break };
            if goto.match_at(&clean, at).is_some() || !plain(grp(&clean, &stmt, 1).unwrap()) { break; }
            let (s, e) = span(&stmt, 0);
            moved.push((s, e));
            at = e;
        }
        let Some(jump) = goto.match_at(&clean, at) else { continue };
        if moved.is_empty() { continue; }
        let label = grp(&clean, &jump, 1).unwrap().to_vec();
        let Some(&(_, target)) = labels.iter().find(|x| x.0 == label) else { continue };
        if moved[0].0 <= target && target < at { continue; }
        let lab: String = label.iter().collect();
        let mut fresh = format!("{lab}_tail");
        let mut index = 2;
        while used.contains(&cs(&fresh)) {
            fresh = format!("{lab}_tail{index}");
            index += 1;
        }
        let mut text: Text = vec![];
        for &(s, e) in &moved {
            text.extend_from_slice(strip(slice(source, s, e)));
            text.push(' ');
        }
        let text = rstrip(&text).to_vec();
        let indent = lead(&source[moved[0].0..]);
        let line = source[..target].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let outer = lead(&source[line..]);
        let ind: String = indent.iter().collect();
        let out_s: String = outer.iter().collect();
        let t: String = text.iter().collect();
        let edits: Vec<Edit> = vec![
            (moved[0].0, span(&jump, 0).1, cs(&format!("{ind}goto {fresh};"))),
            (line, line, cs(&format!("{out_s}goto {lab};\n{out_s}{fresh}:\n{ind}{t}\n"))),
        ];
        let child = edit(source, &edits);
        if child != source && !result.contains(&child) {
            result.push(child.clone());
            out.push((cs(FAMILY), child));
        }
        if result.len() >= LIMIT { break; }
    }
    let _ = escape;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_tail_store_label.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
