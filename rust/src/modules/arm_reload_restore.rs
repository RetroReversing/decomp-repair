//! arm_reload_restore.py: a switch arm's reloaded first value restored, with each loaded value in a local of its own.
//! Complete (no arguments are left to Python).
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, slice, Edit};
use super::escape;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "arm_reload_restore";
const NAMES: [&str; 4] = ["first", "second", "third", "fourth"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn cs(s: &str) -> Text {
    s.chars().collect()
}

/// `_reloaders(clean)`: the names of `T name(u8 *a, u8 b) { return a[b] & 0xFF; }`.
fn reloaders(clean: &[char]) -> Vec<Text> {
    let pattern = re(&format!(
        r"\b({IDENT})\s*\(([^)]*)\)\s*\{{\s*return\s+({IDENT})\s*\[\s*({IDENT})\s*\]\s*&\s*(?:0xFF|0xff|255)\s*;\s*\}}"
    ));
    let last = re(&format!(r"({IDENT})\s*$"));
    let mut found: Vec<Text> = vec![];
    for hit in pattern.find_all(clean) {
        let params = group(clean, &hit, 2);
        let parts: Vec<Option<Text>> = params
            .split(|&c| c == ',')
            .map(|part| {
                let p = strip(part);
                last.search(p, 0).map(|m| group(p, &m, 1).to_vec())
            })
            .collect();
        if parts.len() == 2 && parts.iter().all(|p| p.is_some()) && group(clean, &hit, 3) == &parts[0].clone().unwrap()[..] && group(clean, &hit, 4) == &parts[1].clone().unwrap()[..] {
            let n = group(clean, &hit, 1).to_vec();
            if !found.contains(&n) {
                found.push(n);
            }
        }
    }
    found
}

/// `_python_split(clean, lo, hi)`.
fn split(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let (mut out, mut at, mut depth) = (vec![], lo, 0i64);
    for i in lo..hi {
        let c = clean[i];
        depth += (c == '(' || c == '[') as i64 - (c == ')' || c == ']') as i64;
        if c == ';' && depth == 0 {
            while at < i && py_isspace(clean[at]) {
                at += 1;
            }
            out.push((at, i + 1));
            at = i + 1;
        }
    }
    out
}

fn norm(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

/// `_pointer_types(clean)`: name -> type, the last one winning.
fn pointer_types(clean: &[char]) -> Vec<(Text, Text)> {
    let mut found: Vec<(Text, Text)> = vec![];
    let r = re_m(&format!(r"(?:^|[(,])\s*(?:register\s+|const\s+)*((?:unsigned\s+)?\w+)\s*\*\s*({IDENT})\b"));
    for hit in r.find_all(clean) {
        let (name, ty) = (group(clean, &hit, 2).to_vec(), group(clean, &hit, 1).to_vec());
        match found.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 = ty,
            None => found.push((name, ty)),
        }
    }
    found
}

fn rfind(t: &[char], end: usize) -> usize {
    t[..end.min(t.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

fn find_nl(t: &[char], start: usize) -> Option<usize> {
    (start..t.len()).find(|&i| t[i] == '\n')
}

fn blank_between(t: &[char], a: usize, b: usize) -> bool {
    strip(slice(t, a, b)).is_empty()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let whole = blank(source);
    let helpers = reloaders(&whole);
    if helpers.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let (base, end) = (part.opening + 1, part.end - 1);
    let pointers = pointer_types(slice(clean, 0, end));
    let label = re(r"\b(?:case\s+[^:;{}]+|default)\s*:");
    let stop_re = re(r"\b(?:if|else|for|while|do|switch|goto|return|continue)\b|[{}]");
    let brk_re = re(r"\bbreak\s*;");
    let labels: Vec<(usize, usize)> = label.find_all(slice(clean, base, end)).iter().map(|m| (base + m[0].unwrap(), base + m[1].unwrap())).collect();
    let mut out = vec![];
    for (index, &(_, label_end)) in labels.iter().enumerate() {
        let limit = if index + 1 < labels.len() { labels[index + 1].0 } else { end };
        let brk = brk_re.search(slice(clean, label_end, limit), 0);
        let stop = brk.map_or(limit, |b| label_end + b[0].unwrap());
        let chunk = slice(clean, label_end, stop);
        if stop_re.search(chunk, 0).is_some() || strip(chunk).is_empty() {
            continue;
        }
        let statements = split(clean, label_end, stop);
        let texts: Vec<Text> = statements.iter().map(|&(a, b)| clean[a..b].to_vec()).collect();
        if let Some(child) = restore(source, clean, &statements, &texts, &helpers, &pointers, label_end, stop) {
            if !child.is_empty() {
                out.push((FAMILY.to_string(), child));
            }
        }
    }
    out
}

type Assign = Option<(Text, Text)>;

#[allow(clippy::too_many_arguments)]
fn restore(
    source: &[char],
    clean: &[char],
    statements: &[(usize, usize)],
    texts: &[Text],
    helpers: &[Text],
    pointers: &[(Text, Text)],
    chunk_start: usize,
    chunk_end: usize,
) -> Option<Text> {
    let assign_re = re(&format!(r"\A(?:({IDENT})\s*=\s*([^;]*);)\Z"));
    let assign: Vec<Assign> = texts
        .iter()
        .map(|t| assign_re.match_at(t, 0).map(|m| (group(t, &m, 1).to_vec(), group(t, &m, 2).to_vec())))
        .collect();
    for i in 0..texts.len().saturating_sub(1) {
        let (Some(first), Some(second)) = (&assign[i], &assign[i + 1]) else { continue };
        if first.0 != second.0 || re(&format!(r"\b{}\b", esc(&first.0))).search(&second.1, 0).is_some() {
            continue;
        }
        let firstv = strip(&first.1).to_vec();
        let call_re = re(&format!(r"\A(?:({IDENT})\s*\(\s*({IDENT})\s*,\s*([^;]*)\))\Z"));
        let Some(call) = call_re.match_at(&firstv, 0) else { continue };
        if !helpers.contains(&group(&firstv, &call, 1).to_vec()) {
            continue;
        }
        let mut wanted = group(&firstv, &call, 2).to_vec();
        wanted.push('[');
        wanted.extend_from_slice(group(&firstv, &call, 3));
        wanted.push(']');
        let wanted = norm(&wanted);
        let Some(load) = (0..i).find(|&k| assign[k].as_ref().is_some_and(|a| norm(&a.1) == wanted)) else { continue };
        // the webs of every local the chunk assigns more than once, but its last web
        let mut webs: Vec<(Text, Vec<usize>)> = vec![];
        for (k, hit) in assign.iter().enumerate() {
            if let Some(h) = hit {
                match webs.iter_mut().find(|(n, _)| *n == h.0) {
                    Some(e) => e.1.push(k),
                    None => webs.push((h.0.clone(), vec![k])),
                }
            }
        }
        let mut names = NAMES.iter();
        let mut declared: Vec<Text> = vec![];
        let mut edits: Vec<Edit> = vec![];
        let mut rename: Vec<(Text, usize)> = vec![];
        let mut order: Vec<(usize, Text, usize)> = vec![];
        for (var, ks) in &webs {
            if ks.len() > 1 {
                for j in 0..ks.len() - 1 {
                    order.push((ks[j], var.clone(), j));
                }
            }
        }
        order.sort();
        for (k, var, j) in order {
            if var == first.0 {
                continue;
            }
            let load_text = strip(&assign[k].as_ref().unwrap().1).to_vec();
            let Some(pointer) = re(&format!(r"({IDENT})\s*\[")).match_at(&load_text, 0) else { continue };
            let pname = group(&load_text, &pointer, 1);
            let ty = pointers.iter().find(|(n, _)| n == pname).map(|(_, t)| t.clone());
            if ty != Some(cs("u8")) && ty != Some(cs("unsigned char")) {
                continue;
            }
            let nxt = webs.iter().find(|(n, _)| *n == var).unwrap().1[j + 1];
            let (lo, hi) = (statements[k].0, statements[nxt].0);
            let Some(base) = names.next() else { return None };
            let mut local = cs(base);
            let mut suffix = 0;
            while re(&format!(r"\b{}\b", esc(&local))).search(clean, 0).is_some() {
                suffix += 1;
                let head: Text = local.iter().copied().take_while(|&c| c != '_').collect();
                local = head;
                local.extend(cs(&format!("_{suffix}")));
            }
            let finder = re(&format!(r"(?<![\w.>]){}\b", esc(&var)));
            for m in finder.find_all(slice(clean, lo, hi)) {
                edits.push((lo + m[0].unwrap(), lo + m[1].unwrap(), local.clone()));
            }
            declared.push(local.clone());
            rename.push((local, k));
        }
        if declared.is_empty() {
            continue;
        }
        // the value the dead store reloaded is the first loaded value: its local, then `& 0xFF`
        let Some(owner) = rename.iter().find(|(_, k)| *k == load).map(|(l, _)| l.clone()) else { continue };
        edits.retain(|e| !(statements[i].0 <= e.0 && e.0 < statements[i + 1].1));
        let mut line_text = first.0.clone();
        line_text.extend(cs(" = "));
        line_text.extend_from_slice(&owner);
        line_text.extend(cs(" & 0xFF;"));
        edits.push((statements[i].0, statements[i].1, line_text));
        let (mut low, mut high) = statements[i + 1];
        let line = rfind(source, low);
        let tail = find_nl(source, high);
        if blank_between(source, line, low) {
            if let Some(t) = tail {
                if blank_between(source, high, t) {
                    low = line;
                    high = t + 1;
                }
            }
        }
        edits.push((low, high, vec![]));
        let text: Text = declared.iter().map(|l| {
            let mut s = cs("u8 ");
            s.extend_from_slice(l);
            s.push(';');
            s
        }).collect::<Vec<_>>().join(&' ');
        let first_at = statements[0].0;
        let mut indent = slice(source, rfind(source, first_at), first_at).to_vec();
        if !strip(&indent).is_empty() {
            indent = cs("    ");
        }
        let mut open = cs(" {\n");
        open.extend_from_slice(&indent);
        open.extend_from_slice(&text);
        edits.push((chunk_start, chunk_start, open));
        let brk = rfind(source, chunk_end);
        let pad: Text = if strip(slice(source, brk, chunk_end)).is_empty() { slice(source, brk, chunk_end).to_vec() } else { vec![] };
        let mut close = cs("}\n");
        close.extend_from_slice(&pad);
        edits.push((chunk_end, chunk_end, close));
        return Some(edit(source, &edits));
    }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_reload_restore.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
