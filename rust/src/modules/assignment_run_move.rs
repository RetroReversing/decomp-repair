//! assignment_run_move.py: one plain assignment in a run of independent ones moved to another place in the run.
use super::{cs, rx};
use crate::scan::py_isspace;
use std::collections::HashSet;

const LIMIT: usize = 160;
const CASTS: &[&str] = &["char", "u8", "s8", "u16", "s16", "u32", "s32", "f32", "f64", "void", "int", "unsigned", "signed", "sizeof"];

type Text = Vec<char>;
type Set = HashSet<Text>;

struct Stmt {
    indent: Text,
    written: Set,
    reads: Set,
    mw: Option<&'static str>,
    mr: Vec<&'static str>,
}

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

fn contains(t: &[char], pat: &str) -> bool {
    let p = cs(pat);
    t.windows(p.len()).any(|w| w == &p[..])
}

fn ids(t: &[char]) -> Vec<Text> {
    let re = rx(&[&cs(r"[A-Za-z_]\w*")], 0);
    re.find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn statement(line: &[char]) -> Option<Stmt> {
    let re = rx(&[&cs(r"^([ \t]+)([^=;{}()]*?(?:\([^;{}]*\))?[^=;{}]*?)\s*=(?!=)\s*([^;{}]+);[ \t]*$")], 0);
    let m = re.match_at(line, 0)?;
    let (indent, lhs, rhs) = (grp(line, &m, 1), grp(line, &m, 2), grp(line, &m, 3));
    let sl = strip(lhs);
    if let Some(&last) = sl.last() {
        if "-+*/%&|^<>!".contains(last) {
            return None;
        }
    }
    if contains(line, "++") || contains(line, "--") {
        return None;
    }
    let both: Text = lhs.iter().copied().chain([' ']).chain(rhs.iter().copied()).collect();
    let call = rx(&[&cs(r"\b[A-Za-z_]\w*\s*\(")], 0);
    for c in call.find_all(&both) {
        let g = &both[c[0].unwrap()..c[1].unwrap()];
        let end = g.iter().rposition(|&ch| ch != '(' && ch != ' ').map_or(0, |p| p + 1);
        let name: String = strip(&g[..end]).iter().collect();
        if !CASTS.contains(&name.as_str()) {
            return None;
        }
    }
    let local = rx(&[&cs(r"\blocal\b")], 0);
    let frame = local.search(lhs, 0).is_some() && !contains(lhs, "->");
    let mw = if lhs.iter().any(|&c| c == '*' || c == '[' || c == '.') || contains(lhs, "->") {
        Some(if frame { "frame" } else { "any" })
    } else {
        None
    };
    let mut mr = vec![];
    if local.search(rhs, 0).is_some() {
        mr.push("frame");
    }
    if rx(&[&cs(r"\b(?!local\b)[A-Za-z_]\w*\b")], 0).search(rhs, 0).is_some() {
        mr.push("any");
    }
    let base = ids(lhs);
    let mut written = Set::new();
    if mw.is_none() {
        if let Some(l) = base.last() {
            written.insert(l.clone());
        }
    }
    let mut reads: Set = ids(rhs).into_iter().collect();
    for i in ids(lhs) {
        if !written.contains(&i) {
            reads.insert(i);
        }
    }
    Some(Stmt { indent: indent.to_vec(), written, reads, mw, mr })
}

fn clash(write: Option<&str>, other_write: Option<&str>, other_reads: &[&str]) -> bool {
    let Some(w) = write else { return false };
    let mut touched: HashSet<&str> = other_reads.iter().copied().collect();
    if let Some(o) = other_write {
        touched.insert(o);
    }
    if w == "frame" {
        touched.contains("frame") || other_write == Some("any")
    } else {
        !touched.is_empty()
    }
}

fn commute(a: &Stmt, b: &Stmt) -> bool {
    if a.written.iter().any(|x| b.written.contains(x) || b.reads.contains(x)) || b.written.iter().any(|x| a.reads.contains(x)) {
        return false;
    }
    !(clash(a.mw, b.mw, &b.mr) || clash(b.mw, a.mw, &a.mr))
}

fn runs(lines: &[Text]) -> Vec<Vec<(usize, Stmt)>> {
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        let Some(parsed) = statement(&lines[i]) else {
            i += 1;
            continue;
        };
        let indent = parsed.indent.clone();
        let mut run = vec![(i, parsed)];
        let mut j = i + 1;
        while j < lines.len() && run.len() < 8 {
            match statement(&lines[j]) {
                Some(n) if n.indent == indent => run.push((j, n)),
                _ => break,
            }
            j += 1;
        }
        if run.len() >= 3 {
            out.push(run);
        }
        i = j;
    }
    out
}

pub fn variants(source: &[char]) -> Vec<(Text, Text)> {
    let lines: Vec<Text> = source.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let mut moves: Vec<(usize, usize, usize, usize, usize)> = vec![];
    for run in runs(&lines) {
        let start = run[0].0;
        for k in 0..run.len() {
            for target in 0..run.len() {
                if target == k {
                    continue;
                }
                let passed = if target < k { &run[target..k] } else { &run[k + 1..target + 1] };
                if passed.iter().all(|(_, o)| commute(&run[k].1, o)) {
                    moves.push((target.abs_diff(k), start, k, target, run.len()));
                }
            }
        }
    }
    moves.sort();
    let mut result: Vec<(Text, Text)> = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    for (_, start, k, target, size) in moves {
        let mut block: Vec<Text> = lines[start..start + size].to_vec();
        let line = block.remove(k);
        block.insert(target, line);
        let mut all: Vec<Text> = lines[..start].to_vec();
        all.extend(block);
        all.extend_from_slice(&lines[start + size..]);
        let text: Text = all.join(&'\n');
        if seen.insert(text.clone()) {
            result.push((cs("assignment_run_move"), text));
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "assignment_run_move.variants" => Some(list(&variants(&text(a[0])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
