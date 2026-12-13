//! stepped_induction_index.py: a loop's stepped pointers and offsets written as the counter's multiples.
//! `variants` is complete; a step literal with a `u`/`l` suffix or a leading zero makes Python's `int(k, 0)` raise
//! (and one beyond `u128` is out of range): `ni`. `probes` (dict arguments) stays in Python.
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
const LIMIT: usize = 6;

fn g(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}

/// A step statement of a loop body; `start`/`end` are offsets in the body.
pub struct Step { pub start: usize, pub end: usize, pub v: Text }
pub struct Loop { pub opening: usize, pub end: usize, pub tail_end: usize, pub cond: Text, pub run: Vec<Step>, pub strides: Vec<(Text, u128)> }
/// A start assignment before the loop: offsets in `before`, and its `init`.
pub struct Start { pub start: usize, pub end: usize, pub init: Text }

fn declared(clean: &[char], name: &[char]) -> Option<(Text, Text)> {
    let r = re_m(&format!(r"^[ \t]*(?P<type>[A-Za-z_][\w ]*?)\s*(?P<star>\**)\s*\b{}\s*;[ \t]*$", g(&escape(name))));
    let hit = r.search(clean, 0)?;
    Some((strip(group(clean, &hit, 1)).to_vec(), group(clean, &hit, 2).to_vec()))
}

fn step_run(body: &[char]) -> Vec<(Step, Option<Text>)> {
    let step_re = re_m(&format!(r"^[ \t]*(?P<v>{IDENT})\s*(?:\+=\s*(?P<k>{NUMBER})|\+\+)\s*;[ \t]*\n"));
    let mut padded = body.to_vec();
    padded.push('\n');
    let mut run: Vec<(Step, Option<Text>)> = vec![];
    for m in finditer(&step_re, &padded, 0, padded.len()).into_iter().rev() {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        let between = match run.first() {
            Some((r, _)) => slice(body, e, r.start),
            None => slice(body, e, body.len()),
        };
        if !strip(between).is_empty() { break; }
        let k = if m[4].is_some() { Some(group(&padded, &m, 2).to_vec()) } else { None };
        run.insert(0, (Step { start: s, end: e, v: group(&padded, &m, 1).to_vec() }, k));
    }
    run
}

fn assign_regex() -> Regex {
    re_m(&format!(
        r"(?:^|(?<=[;{{}}]))(?P<lead>[ \t]*)(?:/\*__repair_loop_weight\*/)?(?:do \{{ ?)*(?P<v>{IDENT}) = (?P<init>[^;{{}}]+);(?: ?\}} while \(0\);)*(?:[ \t]*\n|(?=[ \t]*\S))"))
}

pub fn assigns(text: &[char], var: &[char]) -> Vec<Start> {
    finditer(&assign_regex(), text, 0, text.len()).iter()
        .filter(|m| group(text, m, 2) == var)
        .map(|m| Start { start: m[0].unwrap(), end: m[1].unwrap(), init: group(text, m, 3).to_vec() }).collect()
}

/// The loops in order; `Err(())` is where Python's generator raises (nothing after it is reached).
pub fn loops(part: &View) -> Vec<Result<Loop, ()>> {
    let clean = &part.clean;
    let mut out = vec![];
    let tail_re = re(r"\s*while\s*\((?P<cond>[^;{}]*)\)\s*;");
    let region = slice(clean, part.opening, part.end);
    'outer: for l in finditer(&re(r"\bdo\s*\{"), region, 0, region.len()) {
        let opening = part.opening + l[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}') else { continue };
        let rest = slice(clean, end, clean.len());
        let Some(tail) = tail_re.match_at(rest, 0) else { continue };
        let run = step_run(slice(clean, opening + 1, end - 1));
        if run.is_empty() { continue; }
        let mut strides: Vec<(Text, u128)> = vec![];
        for (step, k) in &run {
            if strides.iter().any(|(n, _)| *n == step.v) { continue 'outer; }
            let k = match k {
                Some(k) => {
                    if k.last().map_or(false, |c| "uUlL".contains(*c)) { out.push(Err(())); return out; }
                    match int0(k) { Ok(Some(n)) => n, _ => { out.push(Err(())); return out; } }
                }
                None => 1,
            };
            strides.push((step.v.clone(), k));
        }
        if strides.iter().any(|(_, k)| *k == 1) {
            let cond = group(rest, &tail, 1).to_vec();
            out.push(Ok(Loop { opening, end, tail_end: end + tail[1].unwrap(), cond, run: run.into_iter().map(|r| r.0).collect(), strides }));
        }
    }
    out
}

fn word_in(text: &[char], var: &[char]) -> bool {
    re(&format!(r"\b{}\b", g(var))).search(text, 0).is_some()
}

/// `_plan`: the start statement and the replacement text for one stepped variable.
pub fn plan(part: &View, lp: &Loop, counter: &[char], var: &[char], stride: u128) -> Option<(Start, Text)> {
    let clean = &part.clean;
    let before = slice(clean, part.opening + 1, lp.opening);
    let mut starts = assigns(before, var);
    let kind = declared(slice(clean, part.opening, lp.opening), var);
    let Some((type_, star)) = kind else { return None };
    if starts.is_empty() || word_in(slice(clean, lp.tail_end, part.end), var) { return None; }
    let start = starts.pop().unwrap();
    let init = strip(&start.init).to_vec();
    let inside = slice(clean, lp.opening + 1, lp.end - 1);
    let stepped_at = lp.run[0].start;
    let head = slice(inside, 0, stepped_at);
    let v = g(var);
    let mut head_cond = head.to_vec();
    head_cond.extend(&lp.cond);
    if word_in(slice(before, start.end, before.len()), var)
        || re(&format!(r"\b{v}\b\s*(?:=(?!=)|\+\+|--|[-+*/|&^]=)|(?&)\s*{v}\b")).search(head, 0).is_some()
        || !word_in(&head_cond, var) {
        return None;
    }
    let star_set = !star.is_empty();
    let mut joined = type_.clone();
    joined.push(' ');
    joined.extend(&star);
    let byte = re(r"\b(?:void|char|[su]8)\s*\*\s*$").search(&joined, 0).is_some();
    let primary = cs(&format!(r"(?&)?\s*{IDENT}|{NUMBER}"));
    let is_primary = fullmatch(&[&primary], 0, &init).is_some();
    let base = if star_set && byte { format!("(char *)({})", g(&init)) }
        else if star_set || !is_primary { format!("({})", g(&init)) } else { g(&init) };
    let term = if stride > 9 { format!("{} * {:#x}", g(counter), stride) } else { format!("{} * {}", g(counter), stride) };
    let text = if (g(&init) == "0" || g(&init) == "0U") && !star_set { format!("({term})") } else { format!("({base} + {term})") };
    Some((start, cs(&text)))
}

pub fn counter_proven(part: &View, lp: &Loop, counter: &[char]) -> bool {
    let before = slice(&part.clean, part.opening + 1, lp.opening);
    let Some(zero) = assigns(before, counter).pop() else { return false };
    let inside = slice(&part.clean, lp.opening + 1, lp.end - 1);
    let mut check = before[zero.end..].to_vec();
    check.extend_from_slice(slice(inside, 0, lp.run[0].start));
    check.extend_from_slice(&lp.cond);
    super::loop_invariance::runs_each_time(before, (zero.start, zero.end))
        && !super::loop_invariance::written(&check, counter)
}

pub fn start_proven(part: &View, lp: &Loop, var: &[char]) -> bool {
    let before = slice(&part.clean, part.opening + 1, lp.opening);
    let Some(start) = assigns(before, var).pop() else { return false };
    let mut between = before[start.end..].to_vec();
    between.extend_from_slice(slice(&part.clean, lp.opening, lp.tail_end));
    super::loop_invariance::runs_each_time(before, (start.start, start.end))
        && super::loop_invariance::stable(part, strip(&start.init), &between)
}

/// `variants(source, name)`; `None`: Python raises on a step literal (see the module comment).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut result: Vec<(Text, Text)> = vec![];
    for lp in loops(&part) {
        let Ok(lp) = lp else { return None };
        for (counter, _) in lp.strides.iter().filter(|(_, k)| *k == 1) {
            let zero = assigns(slice(&part.clean, part.opening + 1, lp.opening), counter);
            match zero.last() { Some(z) if matches!(g(strip(&z.init)).as_str(), "0" | "0U") && counter_proven(&part, &lp, counter) => {} _ => continue }
            let mut plans: Vec<(Text, (Start, Text))> = vec![];
            for (var, stride) in &lp.strides {
                if var == counter { continue; }
                if let Some(p) = plan(&part, &lp, counter, var, *stride) {
                    if start_proven(&part, &lp, var) {
                        plans.push((var.clone(), p));
                    }
                }
            }
            if plans.is_empty() { continue; }
            let mut choices: Vec<Vec<usize>> = vec![(0..plans.len()).collect()];
            if plans.len() > 1 { choices.extend((0..plans.len()).map(|i| vec![i])); }
            for chosen in choices {
                let mut edits: Vec<Edit> = vec![];
                for &i in &chosen {
                    let (var, (start, text)) = &plans[i];
                    let at = part.opening + 1 + start.start;
                    edits.push((at, at + (start.end - start.start), vec![]));
                    let region = slice(&part.clean, lp.opening + 1, lp.tail_end);
                    for u in finditer(&re(&format!(r"\b{}\b", g(var))), region, 0, region.len()) {
                        let pos = lp.opening + 1 + u[0].unwrap();
                        edits.push((pos, pos + var.len(), text.clone()));
                    }
                }
                for step in &lp.run {
                    if chosen.iter().any(|&i| plans[i].0 == step.v) {
                        let pos = lp.opening + 1 + step.start;
                        let len = step.end - step.start;
                        edits.retain(|e| !(pos <= e.0 && e.0 < pos + len));
                        edits.push((pos, pos + len, vec![]));
                    }
                }
                result.push((cs("stepped_induction_index"), edit(source, &edits)));
                if result.len() >= LIMIT { return Some(result); }
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stepped_induction_index.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
