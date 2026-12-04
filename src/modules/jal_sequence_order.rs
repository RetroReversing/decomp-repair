//! jal_sequence_order.py: a run of call statements reordered to the order the target's `jal`s make them in.
//! Complete for every argument.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, re, re_m};
use super::wave3_m_util::{grp, span};
use super::cs;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "jal_sequence_order";
const LIMIT: usize = 6;

/// `_runs(clean, start, end)`: the runs of two or more call statements with only white space between them.
fn runs(clean: &[char], start: usize, end: usize) -> Vec<Vec<Caps>> {
    let call = re_m(r"^[ \t]*((?!(?:if|while|for|switch|return|sizeof|do|else)\b)[A-Za-z_]\w*)[ \t]*\(([^;{}\n]*)\);[ \t]*(?=\n)");
    let effect = re(r"(?<![\w)])(?!sizeof\b)[A-Za-z_]\w*\s*\(|\+\+|--|(?<![=!<>])=(?!=)");
    let mut out = vec![];
    let mut run: Vec<Caps> = vec![];
    for m in finditer(&call, clean, start, end) {
        if effect.search(grp(clean, &m, 2).unwrap(), 0).is_some() { continue; }
        if let Some(last) = run.last() {
            if !strip(&clean[span(last, 0).1..span(&m, 0).0]).is_empty() {
                if run.len() > 1 { out.push(std::mem::take(&mut run)); } else { run.clear(); }
            }
        }
        run.push(m);
    }
    if run.len() > 1 { out.push(run); }
    out
}

/// `_orders(callees, target)`.
fn orders(callees: &[Text], target: &[Text]) -> Vec<Vec<Text>> {
    let size = callees.len();
    if target.len() < size { return vec![]; }
    let windows: Vec<&[Text]> = (0..=target.len() - size).map(|i| &target[i..i + size]).collect();
    if windows.iter().any(|w| *w == callees) { return vec![]; }
    let sorted = |v: &[Text]| { let mut s = v.to_vec(); s.sort(); s };
    let want = sorted(callees);
    let mut found: Vec<Vec<Text>> = vec![];
    for w in windows {
        if sorted(w) == want && !found.iter().any(|f| f.as_slice() == w) { found.push(w.to_vec()); }
    }
    found
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let jal = re(r"\bjal\s+([A-Za-z_.$][\w.$]*)");
    let target: Vec<Text> = finditer(&jal, asm, 0, asm.len()).iter().map(|m| grp(asm, m, 1).unwrap().to_vec()).collect();
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    if target.len() < 2 { return vec![]; }
    let clean = blank(source);
    let Some(opening) = clean[..hi.min(clean.len())].iter().enumerate().skip(lo).find(|(_, &c)| c == '{').map(|(i, _)| i) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let mut result: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    for run in runs(&clean, opening, end) {
        for size in (2..=run.len()).rev() {
            for at in 0..=run.len() - size {
                let part = &run[at..at + size];
                let callees: Vec<Text> = part.iter().map(|m| grp(&clean, m, 1).unwrap().to_vec()).collect();
                for order in orders(&callees, &target) {
                    let mut waiting: Vec<(Text, Vec<Text>)> = vec![];
                    for (m, c) in part.iter().zip(&callees) {
                        let piece = source[span(m, 0).0..span(m, 0).1].to_vec();
                        match waiting.iter_mut().find(|w| &w.0 == c) {
                            Some(w) => w.1.push(piece),
                            None => waiting.push((c.clone(), vec![piece])),
                        }
                    }
                    let pieces: Vec<Text> = order.iter().map(|c| waiting.iter_mut().find(|w| &w.0 == c).unwrap().1.remove(0)).collect();
                    let mut text: Text = source[..span(&part[0], 0).0].to_vec();
                    let mut last: Option<usize> = None;
                    for (m, piece) in part.iter().zip(&pieces) {
                        if let Some(l) = last { text.extend_from_slice(&source[l..span(m, 0).0]); }
                        text.extend_from_slice(piece);
                        last = Some(span(m, 0).1);
                    }
                    text.extend_from_slice(&source[last.unwrap()..]);
                    if !seen.contains(&text) {
                        seen.push(text.clone());
                        result.push((cs(FAMILY), text));
                    }
                    if result.len() >= LIMIT { return result; }
                }
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "jal_sequence_order.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
