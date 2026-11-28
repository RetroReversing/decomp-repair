//! chain_load_scope.py: a pointer-chain load pinned behind the branch operand's load (`identical_arm_collapse` writes
//! two identical `if`/`else` arms once; `chain_load_scope` proposes the combination). MIPS only.
use super::csource::{blank, find, strip};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "chain_load_scope";
const COLLAPSE: &str = "identical_arm_collapse";
const LIMIT: usize = 12;
const ID: &str = r"[A-Za-z_]\w*";
const INTEGER: &str = r"(?:unsigned\s+|signed\s+)?(?:char|short|int|long)|[us](?:8|16|32)|(?:Field_)?[us](?:8|16|32)";

fn re(s: &str, flags: u32) -> Regex {
    rx(&[&cs(s)], flags)
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn lstrip(t: &[char]) -> &[char] {
    &t[t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len())..]
}

fn rstrip(t: &[char]) -> &[char] {
    &t[..t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1)]
}

fn call_re() -> Regex {
    re(r"\w\s*\(|\+\+|--", 0)
}

/// `_close(clean, start, left, right)`: index just past the bracket matching the one at `start`, or `None`.
fn close(clean: &[char], start: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for pos in start..clean.len() {
        depth += (clean[pos] == left) as i64 - (clean[pos] == right) as i64;
        if depth == 0 {
            return Some(pos + 1);
        }
    }
    None
}

fn rfind(t: &[char], ch: char, end: usize) -> isize {
    (0..end.min(t.len())).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

fn pad(source: &[char], at: usize) -> Text {
    let line = &source[(rfind(source, '\n', at) + 1) as usize..at];
    if strip(line).is_empty() {
        line.to_vec()
    } else {
        line[..line.iter().position(|&c| !py_isspace(c)).unwrap_or(line.len())].to_vec()
    }
}

fn norm(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn splice(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut e: Vec<&(usize, usize, Text)> = edits.iter().collect();
    e.sort_by(|x, y| (y.0, y.1).cmp(&(x.0, x.1)));
    let mut s = source.to_vec();
    for (a, b, text) in e {
        let a = (*a).min(s.len());
        let mut n = s[..a].to_vec();
        n.extend_from_slice(text);
        n.extend_from_slice(&s[(*b).min(s.len())..]);
        s = n;
    }
    s
}

fn grp(t: &[char], m: &[Option<usize>], n: usize) -> Text {
    t[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].to_vec()
}

/// `_arms(clean, source)`: (start, end, inner text) of each `if (c) { X } else { X }` whose arms read the same.
fn arms(clean: &[char], source: &[char]) -> Vec<(usize, usize, Text)> {
    let mut found = vec![];
    let (call, assign) = (call_re(), re(r"(?<![=!<>])=(?!=)", 0));
    let (open, other_re) = (re(r"\s*\{", 0), re(r"\s*else\s*\{", 0));
    for hit in re(r"(?<![\w.])if\s*\(", 0).find_all(clean) {
        let paren = hit[1].unwrap() - 1;
        let after = close(clean, paren, '(', ')');
        let first = after.and_then(|a| open.match_at(clean, a));
        let end = first.as_ref().and_then(|f| close(clean, f[1].unwrap() - 1, '{', '}'));
        let other = end.and_then(|e| other_re.match_at(clean, e));
        let stop = other.as_ref().and_then(|o| close(clean, o[1].unwrap() - 1, '{', '}'));
        let stop = match stop {
            Some(s) => s,
            None => continue,
        };
        let after = after.unwrap();
        let cond = &clean[paren..after];
        if call.search(cond, 0).is_some() || assign.search(cond, 0).is_some() {
            continue;
        }
        let (fe, end, oe) = (first.unwrap()[1].unwrap(), end.unwrap(), other.unwrap()[1].unwrap());
        let one = &source[fe..end - 1];
        if norm(&clean[fe..end - 1]) == norm(&clean[oe..stop - 1]) && !norm(one).is_empty() {
            found.push((hit[0].unwrap(), stop, one.to_vec()));
        }
    }
    found
}

fn dedent(inner: &[char], indent: &[char]) -> Text {
    let s = {
        let a = inner.iter().position(|&c| c != '\n').unwrap_or(inner.len());
        let b = inner.iter().rposition(|&c| c != '\n').map_or(a, |p| p + 1).max(a);
        &inner[a..b]
    };
    let lines: Vec<&[char]> = s.split(|&c| c == '\n').filter(|l| !strip(l).is_empty()).collect();
    let common = lines.iter().map(|l| l.len() - lstrip(l).len()).min().unwrap_or(0);
    let mut out = vec![];
    for (n, line) in lines.iter().enumerate() {
        if n > 0 {
            out.push('\n');
            out.extend_from_slice(indent);
        }
        out.extend_from_slice(&line[common.min(line.len())..]);
    }
    out
}

/// `collapse(source, name)`: identical-arm `if`s written once: every site together, then each site alone.
fn collapse(source: &[char], name: &[char]) -> Vec<Text> {
    let (lo, hi) = match find(source, name) {
        Some(s) => s,
        None => return vec![],
    };
    let clean = blank(source);
    let edits: Vec<(usize, usize, Text)> = arms(&clean[lo..hi], &source[lo..hi])
        .into_iter()
        .map(|(start, end, inner)| (lo + start, lo + end, dedent(&inner, &pad(source, lo + start))))
        .collect();
    if edits.is_empty() {
        return vec![];
    }
    let mut out = vec![splice(source, &edits)];
    if edits.len() > 1 {
        for e in &edits {
            out.push(splice(source, std::slice::from_ref(e)));
        }
    }
    out
}

struct Chain {
    start: usize,
    end: usize,
    var: Text,
    a: usize,
    b: usize,
    kind: Text,
}

fn chains(clean: &[char], lo: usize, hi: usize) -> Vec<Chain> {
    let mut out = vec![];
    let semi = re(r"\s*;", 0);
    let cast_re = re(r"\*\s*\(\s*\(\s*((?:unsigned\s+|signed\s+|const\s+)*[\w ]+?)\s*\*\s*\*\s*\)", 0);
    for hit in re(&format!(r"^[ \t]*({ID})\s*=\s*\*\s*\("), MULTILINE).find_all(&clean[lo..hi]) {
        let outer = lo + hit[1].unwrap() - 1;
        let after = close(clean, outer, '(', ')');
        let semicolon = match after.and_then(|a| semi.match_at(clean, a)) {
            Some(s) => s,
            None => continue,
        };
        let after = after.unwrap();
        let inner = &clean[outer + 1..after - 1];
        let lead = inner.len() - lstrip(inner).len();
        let cast = match cast_re.match_at(&inner[lead..], 0) {
            Some(c) => c,
            None => continue,
        };
        let paren_at = inner[lead..].iter().position(|&c| c == '(').unwrap();
        if close(inner, lead + paren_at, '(', ')') != Some(rstrip(inner).len()) {
            continue;
        }
        let kind = strip(&inner[lead..][cast[2].unwrap()..cast[3].unwrap()]).to_vec();
        out.push(Chain {
            start: lo + hit[0].unwrap(),
            end: semicolon[1].unwrap(),
            var: clean[lo + hit[2].unwrap()..lo + hit[3].unwrap()].to_vec(),
            a: outer + 1 + lead,
            b: outer + 1 + rstrip(inner).len(),
            kind,
        });
    }
    out
}

/// `_operand(condition)`: (start, end, type) of the condition's leftmost operand when it is a plain integer load.
fn operand(condition: &[char]) -> Option<(usize, usize, Text)> {
    let lead = re(r"[\s(]*", 0).match_at(condition, 0).map_or(0, |m| m[1].unwrap());
    let at = if lead > 0 { rfind(condition, '(', lead) } else { -1 };
    if at < 0 {
        return None;
    }
    let at = at as usize;
    if condition[..at].iter().any(|&c| !"( \t\n".contains(c)) {
        return None;
    }
    let end = close(condition, at, '(', ')')?;
    let text = &condition[at..end];
    if call_re().search(text, 0).is_some() || cs("volatile").len() <= text.len() && text.windows(8).any(|w| *w == cs("volatile")[..]) {
        return None;
    }
    let cast = re(&format!(r"\(\*\s*\(\s*\(\s*({INTEGER})\s*\*\s*\)"), 0).match_at(text, 0)?;
    Some((at, end, grp(text, &cast, 1)))
}

fn uses(text: &[char], name: &[char]) -> bool {
    rx(&[&cs(r"(?<![\w.>])"), &escape(name), &cs(r"\b")], 0).search(text, 0).is_some()
}

fn scope(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let (lo, hi) = match find(source, name) {
        Some(s) => s,
        None => return vec![],
    };
    let clean = blank(source);
    let opening: isize = (lo..hi.min(clean.len())).find(|&i| clean[i] == '{').map_or(-1, |i| i as isize);
    let mut out = vec![];
    let mut taken: BTreeSet<Text> = re(ID, 0).find_all(&clean[lo..hi]).iter().map(|m| clean[lo + m[0].unwrap()..lo + m[1].unwrap()].to_vec()).collect();
    let (plain_re, call, guard_re) = (re(&format!(r"\s*{ID}\s*=(?!=)[^;{{}}]*;"), 0), call_re(), re(r"\s*if\s*\(", 0));
    for c in chains(&clean, (opening + 1) as usize, hi) {
        let mut between_end = c.end;
        loop {
            let plain = match plain_re.match_at(&clean, between_end) {
                Some(p) => p,
                None => break,
            };
            let text = &clean[between_end..plain[1].unwrap()];
            if call.search(text, 0).is_some() || uses(text, &c.var) {
                break;
            }
            between_end = plain[1].unwrap();
        }
        let guard = guard_re.match_at(&clean, between_end);
        let stop = guard.as_ref().and_then(|g| close(&clean, g[1].unwrap() - 1, '(', ')'));
        let stop = match stop {
            Some(s) => s,
            None => continue,
        };
        let paren = guard.unwrap()[1].unwrap() - 1;
        let (x, y, width) = match operand(&clean[paren + 1..stop - 1]) {
            Some(o) => o,
            None => continue,
        };
        let load = source[paren + 1 + x..paren + 1 + y].to_vec();
        if uses(&load, &c.var) {
            continue;
        }
        let mut names = vec![];
        for stem in ["chain_ptr", "guard_load"] {
            let mut stem = cs(stem);
            while taken.contains(&stem) {
                stem.push('_');
            }
            taken.insert(stem.clone());
            names.push(stem);
        }
        let (pointer, loaded) = (&names[0], &names[1]);
        let tail = &source[c.start..];
        let pd: Text = tail[..tail.iter().position(|&ch| ch != ' ' && ch != '\t').unwrap_or(tail.len())].to_vec();
        let block = cat(&[
            &pd, pointer, &cs(" = "), &source[c.a..c.b], &cs(";\n"), &pd, loaded, &cs(" = "), &load, &cs(";\n"),
            &pd, &cs("do { "), &c.var, &cs(" = *"), pointer, &cs("; } while (0);"), &source[c.end..between_end],
        ]);
        let decl = cat(&[&cs("\n  "), &c.kind, &cs(" *"), pointer, &cs(";\n  "), &width, &cs(" "), loaded, &cs(";")]);
        let o = (opening + 1) as usize;
        let new = splice(source, &[(c.start, between_end, block), (paren + 1 + x, paren + 1 + y, loaded.clone()), (o, o, decl)]);
        out.push((cs(FAMILY), new));
    }
    out
}

/// `variants(source, name, arch='mips', asm='', header='')`: [(family, child)].
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Vec<(Text, Text)> {
    if arch != cs("mips") {
        return vec![];
    }
    let mut out = vec![];
    for once in collapse(source, name) {
        out.push((cs(COLLAPSE), once.clone()));
        out.extend(scope(&once, name));
    }
    out.extend(scope(source, name));
    let mut seen: Vec<Text> = vec![];
    let mut unique = vec![];
    for item in out {
        if !seen.contains(&item.1) && item.1 != source {
            seen.push(item.1.clone());
            unique.push(item);
        }
    }
    unique.truncate(LIMIT);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "chain_load_scope.variants" => {
            let arch = if a.len() > 2 { text(a[2]) } else { cs("mips") };
            Some(list(&variants(&text(a[0]), &text(a[1]), &arch), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
