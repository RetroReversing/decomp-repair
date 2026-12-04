//! call_weight_ladder.py: calls wrapped in one-shot scopes several deep, a few calls at once. Complete.
//! `units`/`vectors`/`variants` and the helpers are `pub` for the modules that build on them (`run_weight_scope`, ...).
use super::integer_repair_support::{edit, view, View};
use super::loop_weight_set_repairs::{declarations_end, strip};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::{BTreeMap, HashSet};

type Text = Vec<char>;
pub const FAMILY: &str = "call_weight_ladder";
pub const LIMIT: usize = 240;
pub const MAX_UNITS: usize = 3;
pub const MAX_DEPTH: usize = 3;
pub const MAX_WRAPPERS: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

/// A unit: start, end, text, {name: references}, arm.
pub type Unit = (usize, usize, Text, BTreeMap<Text, usize>, usize);
/// A choice: wrappers, [(unit index, depth)], {name: delta}.
pub type Vector = (usize, Vec<(usize, usize)>, BTreeMap<Text, usize>);

fn call_regex() -> Regex {
    re(&format!(
        r"(?:(?<=[;{{}}])|(?<=\bdefault:)|(?<=\bcase \d:)|(?<=\bcase 0x[0-9a-fA-F]:)|(?<=\bcase \d\d:))(?P<lead>[ \t\r\n]*)(?P<call>(?!(?:if|while|for|switch|return|sizeof|do|else)\b){IDENT}\s*\([^;{{}}]*\))\s*;"
    ))
}

fn rindex(t: &[char], ch: char) -> Option<usize> {
    t.iter().rposition(|&c| c == ch)
}

/// `_parameters(part)`: the names the signature's parameter list ends its pieces with.
pub fn parameters(part: &View) -> Vec<Text> {
    let head = slice(&part.clean, 0, part.opening);
    let signature: &[char] = match (rindex(head, '('), rindex(head, ')')) {
        (Some(o), Some(c)) if head.contains(&'(') && head.contains(&')') => slice(head, o + 1, c),
        _ => &[],
    };
    let last = re(&format!(r"({IDENT})\s*(?:\[[^\]]*\])?\s*$"));
    signature.split(|&c| c == ',').filter_map(|piece| last.search(piece, 0).map(|m| group(piece, &m, 1).to_vec())).collect()
}

/// `_declared(part)`: the names of the leading declarations (initialised ones included) and the parameters.
pub fn declared(part: &View) -> Vec<Text> {
    let clean = &part.clean;
    let end = declarations_end(clean, part);
    let mut text: Text = vec![';'];
    text.extend_from_slice(slice(clean, part.opening + 1, part.opening + 1 + end));
    let mut names: Vec<Text> = vec![];
    let plain = re(&format!(r"(?<=[;{{}}])\s*(?:{IDENT}\s+)+\**\s*(?P<n>{IDENT})\s*(?:\[[^\]]*\])?\s*;"));
    for m in finditer(&plain, &text, 0, text.len()) {
        names.push(group(&text, &m, 1).to_vec());
    }
    let initialised = re(&format!(
        r"(?:(?:unsigned|signed|const|volatile|static|register)\s+)*(?:{IDENT}\s+)+\**\s*(?P<n>{IDENT})\s*(?:\[[^\]]*\])?\s*(?:=[^;{{}}]*)?;$"
    ));
    let body = slice(clean, part.opening + 1, part.end);
    let rest = slice_from(body, end);
    for line in finditer(&re(r"[^;{}]*;"), rest, 0, rest.len()) {
        let t = strip(group(rest, &line, 0));
        let hit = initialised.match_at(t, 0);
        let bad = ["return", "else", "goto"].iter().any(|p| t.starts_with(&cs(p)));
        match hit {
            Some(h) if !bad => names.push(group(t, &h, 1).to_vec()),
            _ => break,
        }
    }
    for p in parameters(part) {
        names.push(p);
    }
    let mut seen = HashSet::new();
    names.into_iter().filter(|n| seen.insert(n.clone())).collect()
}

/// `_wrap(text, depth)`.
pub fn wrap(text: &[char], depth: usize) -> Text {
    let mut out = cs(&"do { ".repeat(depth));
    out.extend_from_slice(strip(text));
    out.extend(cs(&" } while (0);".repeat(depth)));
    out
}

/// Regexes for counting a name's references: `(?<![\w.>])name\b`.
pub fn name_regex(n: &[char]) -> Regex {
    re(&format!(r"(?<![\w.>]){}\b", escape(n).iter().collect::<String>()))
}

/// `units(source, name)`: the call statements and the runs of consecutive ones.
pub fn units(source: &[char], name: &[char]) -> Vec<Unit> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let names = declared(&part);
    let clean = &part.clean;
    let calls = finditer(&call_regex(), clean, part.opening + 1, part.end);
    let mut found: Vec<Vec<usize>> = vec![];
    for index in 0..calls.len() {
        let mut run = vec![index];
        found.push(run.clone());
        for follower in index + 1..calls.len() {
            let last = *run.last().unwrap();
            if !strip(slice(clean, calls[last][1].unwrap(), calls[follower][4].unwrap())).is_empty() {
                break;
            }
            run.push(follower);
            found.push(run.clone());
        }
    }
    let regexes: Vec<(Text, Regex)> = names.iter().map(|n| (n.clone(), name_regex(n))).collect();
    let arm_re = re(r"\b(?:case\s+[^:;{}]+|default)\s*:");
    let mut result = vec![];
    for run in found {
        let start = calls[run[0]][4].unwrap();
        let end = calls[*run.last().unwrap()][1].unwrap();
        let text = slice(source, start, end).to_vec();
        let region = slice(clean, start, end);
        let mut counts = BTreeMap::new();
        for (n, r) in &regexes {
            let c = r.find_all(region).len();
            if c > 0 {
                counts.insert(n.clone(), c);
            }
        }
        if !counts.is_empty() {
            let upto = slice(clean, part.opening, start);
            let arm = arm_re.find_all(upto).len();
            result.push((start, end, text, counts, arm));
        }
    }
    result
}

fn combinations(n: usize, k: usize) -> Vec<Vec<usize>> {
    let mut out = vec![];
    let mut cur: Vec<usize> = vec![];
    fn rec(start: usize, n: usize, k: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == k {
            out.push(cur.clone());
            return;
        }
        for i in start..n {
            cur.push(i);
            rec(i + 1, n, k, cur, out);
            cur.pop();
        }
    }
    rec(0, n, k, &mut cur, &mut out);
    out
}

fn product(count: usize) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = vec![vec![]];
    for _ in 0..count {
        let mut next = vec![];
        for p in &out {
            for d in 1..=MAX_DEPTH {
                let mut q = p.clone();
                q.push(d);
                next.push(q);
            }
        }
        out = next;
    }
    out
}

/// `vectors(found, limit=None)`: [(wrappers, {unit index: depth}, delta)] by the fewest wrappers, one per distinct delta.
pub fn vectors(found: &[Unit], limit: Option<usize>) -> Vec<Vector> {
    let mut seen: HashSet<(Vec<(Text, usize)>, Vec<usize>)> = HashSet::new();
    let mut out: Vec<Vector> = vec![];
    let spans: Vec<(usize, usize)> = found.iter().map(|u| (u.0, u.1)).collect();
    for count in 1..=MAX_UNITS {
        if let Some(l) = limit {
            if out.iter().filter(|item| (item.0, item.1.len()) < (count, count)).count() >= l {
                break;
            }
        }
        let depth_choices: Vec<Vec<usize>> = product(count).into_iter().filter(|d| d.iter().sum::<usize>() <= MAX_WRAPPERS).collect();
        for chosen in combinations(found.len(), count) {
            let mut overlap = false;
            for a in 0..chosen.len() {
                for b in a + 1..chosen.len() {
                    let (i, j) = (chosen[a], chosen[b]);
                    if spans[i].0 < spans[j].1 && spans[j].0 < spans[i].1 {
                        overlap = true;
                    }
                }
            }
            if overlap {
                continue;
            }
            let mut arms: Vec<usize> = chosen.iter().map(|&i| found[i].4).collect();
            arms.sort();
            arms.dedup();
            for depths in &depth_choices {
                let mut delta: BTreeMap<Text, usize> = BTreeMap::new();
                for (&i, &depth) in chosen.iter().zip(depths) {
                    for (n, c) in &found[i].3 {
                        *delta.entry(n.clone()).or_insert(0) += c * depth;
                    }
                }
                let key = (delta.iter().map(|(k, v)| (k.clone(), *v)).collect::<Vec<_>>(), arms.clone());
                if !seen.insert(key) {
                    continue;
                }
                out.push((depths.iter().sum(), chosen.iter().copied().zip(depths.iter().copied()).collect(), delta));
            }
        }
    }
    out.sort_by(|a, b| (a.0, a.1.len(), &a.1).cmp(&(b.0, b.1.len(), &b.1)));
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let found = units(source, name);
    if found.len() < 2 {
        return vec![];
    }
    let mut result = vec![];
    for (_, picks, delta) in vectors(&found, Some(LIMIT)).into_iter().take(LIMIT) {
        if delta.len() < 2 {
            continue;
        }
        let edits: Vec<Edit> = picks.iter().map(|&(i, depth)| (found[i].0, found[i].1, wrap(&found[i].2, depth))).collect();
        result.push((cs(FAMILY), edit(source, &edits)));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if a.len() != 2 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "call_weight_ladder.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "call_weight_ladder.units" => Some(list(&units(&text(a[0]), &text(a[1])), |(st, en, t, counts, arm)| {
            let pairs: Vec<String> = counts.iter().map(|(k, v)| format!("[{},{}]", s(k), v)).collect();
            tuple(&[st.to_string(), en.to_string(), s(t), format!("[{}]", pairs.join(",")), arm.to_string()])
        })),
        _ => Some("ni".into()),
    }
}
