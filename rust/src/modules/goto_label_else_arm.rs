//! goto_label_else_arm.py: an early arm that jumps to a label deep in the code after it, written as that code's `else`.
//! Complete for every argument of `variants(source, name)`.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, rfind_ch};
use super::{cs, escape};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "goto_label_else_arm";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

fn strip_set(t: &[char], set: &str) -> Text {
    let (mut a, mut b) = (0, t.len());
    while a < b && set.contains(t[a]) { a += 1; }
    while b > a && set.contains(t[b - 1]) { b -= 1; }
    t[a..b].to_vec()
}

fn rstrip_ws(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && py_isspace(t[b - 1]) { b -= 1; }
    &t[..b]
}

fn is_blank(t: &[char]) -> bool {
    t.iter().all(|&c| py_isspace(c))
}

/// The index of the bracket that closes the one at `start`.
fn close_at(text: &[char], start: usize, left: char, right: char) -> Option<usize> {
    close(text, start, left, right).map(|a| a - 1)
}

fn enclosing_close(clean: &[char], pos: usize, hi: usize) -> Option<usize> {
    let mut depth = 0;
    let mut i = pos;
    while i < hi {
        match clean[i] {
            '{' => depth += 1,
            '}' => {
                if depth == 0 { return Some(i); }
                depth -= 1;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn negate(cond: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let mut first = cs("!(");
    first.extend_from_slice(cond);
    first.push(')');
    out.push(first);
    if let Some(m) = fullmatch(&[&cs(r"(.*\S)\s*(!=|==)\s*(0|NULL)")], DOTALL, cond) {
        let g = |n: usize| -> Text { cond[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].to_vec() };
        let left = g(1);
        let ok = (left[0] == '(' && close_at(&left, 0, '(', ')') == Some(left.len() - 1))
            || fullmatch(&[&cs(r"[\w.\->\[\]]+")], 0, &left).is_some();
        if ok {
            let mut t = left.clone();
            t.extend(cs(if g(2) == cs("!=") { " == " } else { " != " }));
            t.extend(g(3));
            out.insert(0, t);
        }
    }
    out
}

#[derive(Clone)]
struct Site {
    start: usize, cond: Text, brace: usize, arm_end: usize, jump: usize, label_at: usize, run_start: usize, run_end: usize,
    outer_end: usize,
}

fn sites(source: &[char], name: &[char]) -> Vec<Site> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[span.0.min(clean.len())..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else {
        return vec![];
    };
    let end = match close_at(&clean, opening, '{', '}') { Some(e) if e != 0 => e, _ => return vec![] };
    let bad_run = re(&format!(r"\b(?:case|default|while|for|do|switch|goto|return|break|continue)\b|(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)"));
    let decl = re(&format!(
        r"(?:^|[;{{}}])\s*(?:const\s+|volatile\s+|unsigned\s+|signed\s+|struct\s+)*{IDENT}\s+\**\s*{IDENT}\s*(?:=|;|\[)"
    ));
    let mut out = vec![];
    let whole = &clean[opening..end];
    for m in re(r"\bif\s*\(").find_all(whole) {
        let start = opening + m[0].unwrap();
        let paren = opening + m[1].unwrap() - 1;
        let Some(cond_end) = close_at(&clean, paren, '(', ')') else { continue };
        if cond_end == 0 { continue; }
        let mut brace = cond_end + 1;
        while brace < end && py_isspace(clean[brace]) { brace += 1; }
        if brace >= end || clean[brace] != '{' { continue; }
        let Some(arm_end) = close_at(&clean, brace, '{', '}') else { continue };
        if arm_end == 0 { continue; }
        let arm = &clean[brace + 1..arm_end];
        let Some(jump) = re(&format!(r"goto\s+({IDENT})\s*;\s*$")).search(arm, 0) else { continue };
        let jump_start = jump[0].unwrap();
        if re(r"\bgoto\b").search(&arm[..jump_start], 0).is_some() { continue; }
        let after = &clean[arm_end + 1..];
        if re(r"\s*else\b").match_at(after, 0).is_some() { continue; }
        let label: Text = arm[jump[2].unwrap()..jump[3].unwrap()].to_vec();
        let esc: String = escape(&label).iter().collect();
        if re(&format!(r"\bgoto\s+{esc}\s*;")).find_all(whole).len() != 1 { continue; }
        let Some(outer_end) = enclosing_close(&clean, arm_end + 1, end) else { continue };
        let region = &clean[arm_end + 1..outer_end.max(arm_end + 1)];
        let wh = re(&format!(r"(?<![\w.>])({esc})\s*:(?!:)")).find_all(region);
        if wh.len() != 1 { continue; }
        let at = arm_end + 1 + wh[0][0].unwrap();
        let run_start = arm_end + 1 + wh[0][1].unwrap();
        let Some(run_end) = enclosing_close(&clean, run_start, outer_end + 1) else { continue };
        let run = &clean[run_start..run_end];
        if is_blank(run) || bad_run.search(run, 0).is_some() || decl.search(run, 0).is_some() || run.contains(&'{') { continue; }
        if run_end < outer_end && !strip_set(&clean[run_end..outer_end], "} \t\r\n").is_empty() { continue; }
        out.push(Site {
            start, cond: source[paren + 1..cond_end].to_vec(), brace, arm_end, jump: brace + 1 + jump_start, label_at: at,
            run_start, run_end, outer_end,
        });
    }
    out
}

fn indent(source: &[char], pos: usize) -> Text {
    let line = rfind_ch(source, '\n', 0, pos).map_or(0, |p| p + 1);
    source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

/// Python `t[a:b]` with possibly negative bounds.
fn pslice(t: &[char], a: isize, b: isize) -> &[char] {
    let n = t.len() as isize;
    let fix = |x: isize| if x < 0 { (x + n).max(0) } else { x.min(n) };
    let (a, b) = (fix(a), fix(b));
    if a >= b { &t[0..0] } else { &t[a as usize..b as usize] }
}

fn rewrite(source: &[char], s: &Site, negated: &[char]) -> Edit {
    let ind = indent(source, s.start);
    let x: Text = rstrip_ws(&source[s.brace + 1..s.jump]).to_vec();
    let run: Text = super::csource::strip(&source[s.run_start..s.run_end]).to_vec();
    let mut rest: Text = source[s.arm_end + 1..s.outer_end].to_vec();
    let off = (s.arm_end + 1) as isize;
    let label_line = rfind_ch(source, '\n', 0, s.label_at).map_or(0, |p| p + 1);
    let label_stop = s.run_start;
    let cat = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
    if is_blank(&source[label_line..s.label_at]) {
        let ll = label_line as isize - off;
        let tail = pslice(&rest, label_stop as isize - off, rest.len() as isize);
        let tail: Text = tail.iter().copied().skip_while(|&c| c == ' ' || c == '\t').collect();
        rest = cat(&[pslice(&rest, 0, ll), &tail]);
        if pslice(&rest, ll, ll + 1) == ['\n'] {
            rest = cat(&[pslice(&rest, 0, ll), pslice(&rest, ll + 1, rest.len() as isize)]);
        }
    } else {
        let la = s.label_at as isize - off;
        let tail = pslice(&rest, label_stop as isize - off, rest.len() as isize).to_vec();
        rest = cat(&[pslice(&rest, 0, la), &tail]);
    }
    let body = rstrip_ws(&rest).to_vec();
    let kept = rstrip_ws(&source[..s.outer_end]).len();
    let tail = &source[kept..s.outer_end];
    let mut t: Text = vec![];
    let nl = cs("\n");
    for p in [
        &cs("if (") as &[char], negated, &cs(")\n"), &ind, &cs("{"), &body, &nl, &ind, &cs("}\n"), &ind, &cs("else\n"), &ind, &cs("{"),
        &x, &nl, &ind, &cs("  "), &run, &nl, &ind, &cs("}"), tail,
    ] {
        t.extend_from_slice(p);
    }
    (s.start, s.outer_end, t)
}

fn apply(source: &[char], mut edits: Vec<Edit>) -> Text {
    edits.sort();
    let mut source = source.to_vec();
    for (start, stop, text) in edits.into_iter().rev() {
        let mut out = slice(&source, 0, start).to_vec();
        out.extend(text);
        out.extend_from_slice(super::pattern_repairs::slice_from(&source, stop));
        source = out;
    }
    source
}

/// `variants(source, name)`: `[(family, text), ...]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let all = sites(source, name);
    let kept: Vec<Site> = all
        .iter()
        .enumerate()
        .filter(|(i, s)| {
            !all.iter().enumerate().any(|(j, o)| j != *i && s.start < o.start && o.outer_end <= s.outer_end)
                && !all.iter().enumerate().any(|(j, o)| j != *i && o.start < s.start && s.start < o.outer_end)
        })
        .map(|(_, s)| s.clone())
        .collect();
    let mut out: Vec<Text> = vec![];
    for site in &kept {
        for negated in negate(&site.cond) {
            out.push(apply(source, vec![rewrite(source, site, &negated)]));
        }
    }
    if kept.len() > 1 {
        let edits = kept.iter().map(|s| rewrite(source, s, &negate(&s.cond)[0])).collect();
        out.insert(0, apply(source, edits));
    }
    let mut unique: Vec<Text> = vec![];
    for text in out {
        if !unique.contains(&text) && text != source {
            unique.push(text);
        }
    }
    unique.truncate(LIMIT);
    unique.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_label_else_arm.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
#[allow(dead_code)]
fn _unused() { let _ = re_m; let _ = finditer; }
