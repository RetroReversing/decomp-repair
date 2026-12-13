//! rebase_loop_helper.py: loops that add a load base to every nonzero word of a table, written as one `static inline` helper.
//! Public: [`variants`]`(source, name)`. `Err(())` (answered `ni`) only where the Python raises (`int(count, 0)` on a decimal
//! literal with a leading zero).
use super::csource::{blank, find, sub};
use super::integer_repair_support::{IDENT, NUMBER as _NUMBER};
use super::pattern_repairs::{close, finditer, re, re_m, slice};
use super::scaffold_strip::unfence;
use super::wave3_m_util::{fullmatch, int0, strip};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;

const BEFORE: &str = "rebase_loop_helper";
const INNER: &str = "rebase_loop_helper_inner";
const DIRECT: &str = "rebase_loop_helper_direct";
const FAMILIES: [&str; 3] = [BEFORE, INNER, DIRECT];
const HELPER: &str = "__repair_rebase";
const BASE: &str = "__repair_base";
const ID: &str = IDENT;
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const CAST: &str = r"(?:\(\s*(?:s32|u32|int|void\s*\*|u8\s*\*|s8\s*\*|char\s*\*)\s*\)\s*)?";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    slice(t, a, b)
}
fn rstrip_len(t: &[char]) -> usize {
    let mut n = t.len();
    while n > 0 && py_isspace(t[n - 1]) {
        n -= 1;
    }
    n
}
/// `text.rfind(ch, 0, end)` with Python's negative-`end` rule.
fn rfind_to(t: &[char], ch: char, end: isize) -> isize {
    let end = if end < 0 { (end + t.len() as isize).max(0) } else { end.min(t.len() as isize) } as usize;
    t[..end].iter().rposition(|&c| c == ch).map_or(-1, |p| p as isize)
}

fn loop_re() -> crate::pyre::Regex {
    re(&format!(
        r"\bdo\s*\{{\s*(?P<v>{ID})\s*=\s*\*\s*(?P<p>{ID})\s*;\s*(?:(?P<i1>{ID})\s*\+=\s*1\s*;\s*)?if\s*\(\s*(?P=v)(?:\s*!=\s*(?:NULL|0))?\s*\)\s*\{{\s*\*\s*(?P=p)\s*=\s*{CAST}\(?\s*{CAST}(?P=v)\s*\+\s*{CAST}(?P<base>{ID})\s*\)?\s*;\s*\}}\s*(?:(?P<i2>{ID})\s*\+=\s*1\s*;\s*)?(?P=p)\s*\+=\s*1\s*;\s*(?:(?P<i3>{ID})\s*\+=\s*1\s*;\s*)?\}}\s*while\s*\(\s*(?P<cond>{ID})\s*<\s*(?P<n>{ID}|{NUM})\s*\)\s*;"
    ))
}
fn assign_re() -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>])(?P<name>{ID})\s*=(?!=)\s*(?P<value>[^;{{}}]*);[ \t]*"))
}

/// `_flatten(body)`: bare `{ ... }` blocks opened into the statements around them.
fn flatten(mut body: Text) -> Text {
    let bare = re(r"(?<=[;{}])\s*\{");
    let decl = format!(r"\s*(?:{ID}[\s*]+)+{ID}\s*(?:;|=|\[)");
    for _ in 0..64 {
        let clean = blank(&body);
        let mut changed = false;
        for hit in bare.find_all(&clean) {
            let at = hit[1].unwrap() - 1;
            if strip(&clean[..hit[0].unwrap()]).is_empty() {
                continue;
            }
            let Some(end) = close(&clean, at, '{', '}').filter(|&c| c != 0) else { continue };
            if re(&decl).match_at(sl(&clean, at + 1, end - 1), 0).is_some() {
                continue;
            }
            let mut nb = body[..at].to_vec();
            nb.extend_from_slice(strip(sl(&body, at + 1, end - 1)));
            nb.extend_from_slice(&body[end..]);
            body = nb;
            changed = true;
            break;
        }
        if !changed {
            return body;
        }
    }
    body
}

#[derive(Clone)]
struct M {
    start: usize,
    end: usize,
    name: Text,
    value: (usize, usize),
}

fn to_m(clean: &[char], m: &Caps) -> M {
    M { start: m[0].unwrap(), end: m[1].unwrap(), name: clean[m[2].unwrap()..m[3].unwrap()].to_vec(), value: (m[4].unwrap(), m[5].unwrap()) }
}

/// `_run_before(clean, at)`: the run of plain `name = value;` statements that ends at `at`, earliest first.
fn run_before(clean: &[char], mut at: usize) -> Vec<M> {
    let assign = assign_re();
    let mut run: Vec<M> = vec![];
    loop {
        let end = rstrip_len(&clean[..at]) as isize - 1;
        let start = [';', '{', '}'].iter().map(|&c| rfind_to(clean, c, end)).max().unwrap() + 1;
        let start = start as usize;
        let text = &clean[start..at];
        let stripped = strip(text);
        let probe: &[char] = if stripped.is_empty() { &[' '] } else { stripped };
        let ok = fullmatch(&[&cs(&format!(r"(?<![\w.>])(?P<name>{ID})\s*=(?!=)\s*(?P<value>[^;{{}}]*);[ \t]*"))], 0, probe).is_some();
        if !ok {
            return run;
        }
        let lead = text.len() - text.iter().skip_while(|&&c| py_isspace(c)).count();
        let m = assign.match_at(clean, start + lead).expect("match");
        run.insert(0, to_m(clean, &m));
        at = start;
    }
}

/// `_guard(clean, first, last, counter, bound)`.
fn guard(clean: &[char], first: usize, last: usize, counter: &[char], bound: &str) -> Option<(usize, usize)> {
    let opening = rstrip_len(&clean[..first]) as isize - 1;
    if opening < 0 || clean[opening as usize] != '{' {
        return None;
    }
    let opening = opening as usize;
    let end = close(clean, opening, '{', '}').filter(|&c| c != 0)?;
    let tail = strip(sl(clean, last, end - 1));
    if !tail.is_empty() && full(&format!(r"{}\s*=\s*0\s*;", st(counter)), tail).is_none() {
        return None;
    }
    let c = st(counter);
    let test = format!(r"(?:{c}\s*<\s*{bound}|{bound}\s*>\s*0|0\s*<\s*{bound})");
    let head = re(&format!(r"\bif\s*\(\s*{test}\s*\)\s*$")).search(&clean[..opening], 0)?;
    if re(r"\s*else\b").match_at(&clean[end..], 0).is_some() {
        return None;
    }
    Some((head[0].unwrap(), end))
}

struct Loop {
    start: usize,
    end: usize,
    table: Text,
    count: Text,
    base: Text,
    names: BTreeSet<Text>,
}

/// `_loop(body, clean, hit)`.
fn one_loop(body: &[char], clean: &[char], lr: &crate::pyre::Regex, hit: &Caps) -> R<Option<Loop>> {
    let g = |n: &str| -> Option<Text> {
        let k = *lr.names.get(n).unwrap();
        match (hit[2 * k], hit[2 * k + 1]) {
            (Some(a), Some(b)) => Some(clean[a..b].to_vec()),
            _ => None,
        }
    };
    let cond = g("cond").unwrap();
    let marks: Vec<Text> = ["i1", "i2", "i3"].iter().filter_map(|n| g(n)).filter(|t| !t.is_empty()).collect();
    let counters: BTreeSet<&Text> = marks.iter().collect();
    if counters.len() != 1 || !counters.contains(&cond) || marks.len() != 1 {
        return Ok(None);
    }
    let (counter, cursor, bound) = (cond, g("p").unwrap(), g("n").unwrap());
    let run = run_before(clean, hit[0].unwrap());
    let idx_of = |name: &[char]| run.iter().rposition(|m| m.name == name);
    let Some(ci) = idx_of(&cursor) else { return Ok(None) };
    let assign = assign_re();
    let starts: Vec<M> = finditer(&assign, clean, 0, hit[0].unwrap()).iter().map(|m| to_m(clean, m)).filter(|m| m.name == counter).collect();
    let Some(lastc) = starts.last() else { return Ok(None) };
    if strip(&clean[lastc.value.0..lastc.value.1]) != ['0'] {
        return Ok(None);
    }
    let table = strip(&body[run[ci].value.0..run[ci].value.1]).to_vec();
    let mut used = vec![ci];
    let mut count = bound.clone();
    let bi = idx_of(&bound);
    if let Some(bi) = bi {
        count = strip(&clean[run[bi].value.0..run[bi].value.1]).to_vec();
        used.push(bi);
    }
    if let Some(ki) = idx_of(&counter) {
        used.push(ki);
    }
    let mut joined = count.clone();
    joined.push(' ');
    joined.extend_from_slice(&table);
    if has(&format!(r"\b(?:{}|{})\b", st(&cursor), st(&counter)), &joined) {
        return Ok(None);
    }
    let first = used.iter().map(|&i| run[i].start).min().unwrap();
    if run.iter().enumerate().any(|(i, m)| m.start > first && !used.contains(&i)) {
        return Ok(None);
    }
    let hit_end = hit[1].unwrap();
    let bpat = format!("(?:{}|{})", e(&count), st(&bound));
    let (start, end);
    if let Some((a, b)) = guard(clean, first, hit_end, &counter, &bpat) {
        start = a;
        end = b;
    } else if full(NUM, &count).is_some() && int0(&count)?.map_or(true, |v| v > 0) {
        start = first;
        end = hit_end;
    } else {
        return Ok(None);
    }
    let mut names: BTreeSet<Text> = BTreeSet::new();
    names.insert(g("v").unwrap());
    names.insert(cursor);
    names.insert(counter);
    if bi.is_some() {
        names.insert(bound);
    }
    Ok(Some(Loop { start, end, table, count, base: g("base").unwrap(), names }))
}

/// `_dead(body, names)`: `None` when a name is still read before it is set again.
fn dead(mut body: Text, names: &BTreeSet<Text>) -> Option<Text> {
    for name in names {
        let n = st(name);
        let decl_re = re_m(&format!(r"^[ \t]*(?:{ID}\s+)+\**\s*{n}\s*;[ \t]*\n"));
        let use_re = re(&format!(r"(?<![\w.>]){n}\b"));
        let set_re = re(&format!(r"{n}\s*=(?!=)\s*[^;{{}}]*;[ \t]*\n?"));
        let zero_re = format!(r"{n}\s*=\s*0\s*;\s*");
        let tail_re = re(r"\)\s*$|\belse\s*$");
        let loopword = re(r"\b(?:for|while|do|goto)\b");
        for _ in 0..64 {
            let clean = blank(&body);
            let decl = decl_re.search(&clean, 0);
            let uses: Vec<Caps> = use_re
                .find_all(&clean)
                .into_iter()
                .filter(|m| !decl.as_ref().is_some_and(|d| d[0].unwrap() <= m[0].unwrap() && m[0].unwrap() < d[1].unwrap()))
                .collect();
            if uses.is_empty() {
                if let Some(d) = decl {
                    let mut nb = body[..d[0].unwrap()].to_vec();
                    nb.extend_from_slice(&body[d[1].unwrap()..]);
                    body = nb;
                }
                break;
            }
            let sets: Vec<Option<Caps>> = uses.iter().map(|m| set_re.match_at(&clean, m[0].unwrap())).collect();
            if sets[0].is_none() {
                return None;
            }
            let zero: Vec<bool> = sets
                .iter()
                .map(|s| match s {
                    None => false,
                    Some(s) => full(&zero_re, &clean[s[0].unwrap()..s[1].unwrap()]).is_some() && tail_re.search(&clean[..s[0].unwrap()], 0).is_none(),
                })
                .collect();
            let dead_sets: Vec<Caps> = if zero.iter().all(|&z| z) {
                sets.iter().map(|s| s.clone().unwrap()).collect()
            } else {
                let mut d = vec![];
                for i in 0..sets.len() - 1 {
                    if zero[i] && zero[i + 1] {
                        let (one, nxt) = (sets[i].as_ref().unwrap(), sets[i + 1].as_ref().unwrap());
                        if loopword.search(sl(&clean, one[1].unwrap(), nxt[0].unwrap()), 0).is_none() {
                            d.push(one.clone());
                        }
                    }
                }
                d.truncate(1);
                d
            };
            if dead_sets.is_empty() {
                break;
            }
            for h in dead_sets.iter().rev() {
                let hs = h[0].unwrap();
                let line = body[..hs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let lo = if strip(&body[line..hs]).is_empty() { line } else { hs };
                let mut nb = body[..lo].to_vec();
                nb.extend_from_slice(&body[h[1].unwrap()..]);
                body = nb;
            }
        }
    }
    Some(body)
}

/// `_top_statement(clean, opening, at)`.
fn top_statement(clean: &[char], opening: usize, at: usize) -> usize {
    let (mut depth, mut parens, mut start) = (0i64, 0i64, opening + 1);
    let else_re = re(r"\s*else\b");
    for i in opening + 1..at {
        let ch = clean[i];
        parens += (ch == '(') as i64 - (ch == ')') as i64;
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
        }
        if depth == 0 && parens == 0 && (ch == ';' || ch == '}') && else_re.match_at(&clean[i + 1..], 0).is_none() {
            start = i + 1;
        }
    }
    let mut p = start;
    while p < clean.len() && py_isspace(clean[p]) {
        p += 1;
    }
    p
}

fn line_before(body: &[char], at: usize, text: &str) -> Text {
    let ls = body[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent = &body[ls..at];
    let indent: Text = if strip(indent).is_empty() { indent.to_vec() } else { cs("    ") };
    let mut out = body[..at].to_vec();
    out.extend(cs(text));
    out.push('\n');
    out.extend(indent);
    out.extend_from_slice(&body[at..]);
    out
}

/// `variants(source, name)`: the base-adding loops as calls of one inline helper, the base reached three ways.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    if super::pattern_repairs::contains(source, HELPER) || !has(r"\bdo\b", source) {
        return Ok(vec![]);
    }
    let text = match unfence(source, name) {
        Some(t) if !t.is_empty() => t,
        _ => source.to_vec(),
    };
    let Some((start, end)) = find(&text, name) else { return Ok(vec![]) };
    let function = sub(&re(r"[ \t]*/\*(?:(?!\*/).)*?__repair\w*(?:(?!\*/).)*?\*/"), sl(&text, start, end), &[]);
    let body = flatten(function);
    let clean = blank(&body);
    let lr = loop_re();
    let (mut found, mut taken): (Vec<Loop>, usize) = (vec![], 0);
    for hit in lr.find_all(&clean) {
        if let Some(l) = one_loop(&body, &clean, &lr, &hit)? {
            if l.start >= taken {
                taken = l.end;
                found.push(l);
            }
        }
    }
    if found.is_empty() {
        return Ok(vec![]);
    }
    let base = found[0].base.clone();
    found.retain(|l| l.base == base);
    let b = st(&base);
    if has(&format!(r"(?<![\w.>]){b}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{b}\b|(?&)\s*{b}\b"), &clean) {
        return Ok(vec![]);
    }
    let mut names: BTreeSet<Text> = BTreeSet::new();
    for l in &found {
        names.extend(l.names.iter().cloned());
    }
    if names.contains(&base) {
        return Ok(vec![]);
    }
    let helper = format!(
        "static inline void {HELPER}(s32 *list, s32 n, s32 base) {{\n    s32 offset = base;\n    s32 i;\n\n    for (i = 0; i < n; i++) {{\n        if (list[i] != 0) {{\n            list[i] += offset;\n        }}\n    }}\n}}\n\n"
    );
    let mut out: Vec<(String, Text)> = vec![];
    for family in FAMILIES {
        let argument = if family == DIRECT { format!("(s32){b}") } else { BASE.to_string() };
        let mut new = body.clone();
        for l in found.iter().rev() {
            let mut nb = new[..l.start].to_vec();
            nb.extend(cs(&format!("{HELPER}((s32 *)({}), {}, {argument});", st(&l.table), st(&l.count))));
            nb.extend_from_slice(sl(&new, l.end, new.len()));
            new = nb;
        }
        let Some(d) = dead(new, &names) else { return Ok(vec![]) };
        new = d;
        if family != DIRECT {
            let code = blank(&new);
            let opening = code.iter().position(|&c| c == '{').ok_or(())?;
            let mut at = super::pattern_repairs::find_text(&code, &cs(&format!("{HELPER}((")), 0).ok_or(())?;
            if family == BEFORE {
                at = top_statement(&code, opening, at);
            }
            new = line_before(&new, at, &format!("{BASE} = (s32){b};"));
            let mut nb = new[..opening + 1].to_vec();
            nb.extend(cs(&format!("\n    s32 {BASE};")));
            nb.extend_from_slice(&new[opening + 1..]);
            new = nb;
        }
        let mut child = text[..start].to_vec();
        child.extend(cs(&helper));
        child.extend(new);
        child.extend_from_slice(&text[end..]);
        if !out.iter().any(|(_, o)| *o == child) {
            out.push((family.to_string(), child));
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rebase_loop_helper.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))),
        _ => None,
    }
}
