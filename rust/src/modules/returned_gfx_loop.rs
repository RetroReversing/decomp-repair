//! returned_gfx_loop.py: a returned display-list cursor that a loop appends commands to, read back as one `gfx++` cursor.
//! Public Python-named function: `variants(source, name, header='')` (`header` is unused by the Python).
//! A numeric literal `int(x, 0)` rejects (leading-zero decimal) or one past 128 bits, and a definition with no `{`
//! (an asm stub), are answered `None` ("keep the Python").
use super::csource::{blank, find, rfind_str};
use super::loop_else_break::{variants as loops, ALL as LOOP_ALL};
use super::pattern_repairs::{finditer, group, re};
use super::returned_gfx_cursor::{plain_fields, unexpanded, WORDS};
use super::wave3_m_util::int0;
use super::{cs, escape};
use crate::pyre::Regex;
use std::cell::Cell;
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "returned_gfx_loop";
const LOOP_FAMILY: &str = "returned_gfx_loop_else_break";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0x[0-9A-Fa-f]+|\d+)";

thread_local! { static RAISED: Cell<bool> = Cell::new(false); }

fn sx(t: &[char]) -> String {
    t.iter().collect()
}

fn c(s: &str) -> Text {
    s.chars().collect()
}

/// `int(text, 0)` (optionally signed); flags the Python's exception.
fn n0(t: &[char]) -> i128 {
    let (neg, body) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    match int0(body) {
        Ok(Some(v)) if v <= i128::MAX as u128 => {
            if neg {
                -(v as i128)
            } else {
                v as i128
            }
        }
        _ => {
            RAISED.with(|r| r.set(true));
            0
        }
    }
}

fn full(p: &str) -> Regex {
    re(&format!(r"(?:{p})\Z"))
}

struct Rx {
    chain: Regex,
    step: Regex,
    store: Regex,
    ret: Regex,
}

fn rxs() -> Rx {
    Rx {
        chain: full(&format!(r"[ \t]*({IDENT}) = ({IDENT}) ([-+]) ({NUMBER});[ \t]*")),
        step: full(&format!(r"[ \t]*({IDENT}) \+= ({NUMBER});[ \t]*")),
        store: full(&format!(r"[ \t]*M2C_FIELD\(({IDENT}), [\w ]+\*+, (-?{NUMBER})\) = ([^;]+);[ \t]*")),
        ret: full(&format!(r"[ \t]*return ({IDENT}) \+ ({NUMBER});[ \t]*")),
    }
}

/// `_calls(value)`.
fn calls(value: &[char]) -> bool {
    let cast = re(r"\(\s*(?:[su](?:8|16|32)|int|unsigned|void)[ \t]*\**\s*\)");
    let mut out = vec![];
    let mut at = 0;
    for m in cast.find_all(value) {
        out.extend_from_slice(&value[at..m[0].unwrap()]);
        at = m[1].unwrap();
    }
    out.extend_from_slice(&value[at..]);
    re(&format!(r"\b(?!sizeof\b)(?!0[xX]){IDENT}\s*\(")).search(&out, 0).is_some() || out.windows(2).any(|w| w == ['+', '+'] || w == ['-', '-'])
}

/// `_commands(words, count)`.
fn commands(words: &BTreeMap<i128, Text>, count: i128) -> Option<Vec<(Text, Text)>> {
    let want: Vec<i128> = (0..(2 * count).max(0)).map(|k| 4 * k).collect();
    if words.keys().copied().collect::<Vec<_>>() != want || words.values().any(|v| calls(v)) {
        return None;
    }
    Some((0..count.max(0)).map(|k| (words[&(8 * k)].clone(), words[&(8 * k + 4)].clone())).collect())
}

/// `_blocks(commands, cursor, indent)`.
fn blocks(commands: &[(Text, Text)], cursor: &[char], indent: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let (i, cur, inner) = (sx(indent), sx(cursor), format!("{}    ", sx(indent)));
    for (first, second) in commands {
        out.push(c(&format!("{i}{{")));
        out.push(c(&format!("{inner}RepairGfxWords *_g = (RepairGfxWords *){cur};")));
        out.push(c(&format!("{inner}{cur} = (void *)((char *){cur} + 8);")));
        out.push(c(&format!("{inner}_g->w0 = {};", sx(first))));
        out.push(c(&format!("{inner}_g->w1 = (unsigned int)({});", sx(second))));
        out.push(c(&format!("{i}}}")));
    }
    out
}

fn indent_of(line: &[char]) -> Text {
    line.iter().take_while(|&&ch| ch == ' ' || ch == '\t').copied().collect()
}

fn is_blank(t: &[char]) -> bool {
    t.iter().all(|&ch| crate::scan::py_isspace(ch))
}

fn count_ch(t: &[char], ch: char) -> i64 {
    t.iter().filter(|&&x| x == ch).count() as i64
}

/// `_pairs(lines)`: `{loop cursor: (words pointer, bias)}`, in insertion order.
fn pairs(lines: &[Text], rx: &Rx) -> Vec<(Text, (Text, i128))> {
    let mut found: Vec<(Text, (Text, i128))> = vec![];
    for line in lines {
        if let Some(h) = rx.chain.match_at(line, 0) {
            if group(line, &h, 3) == ['-'] {
                let v = (group(line, &h, 1).to_vec(), -n0(group(line, &h, 4)));
                let base = group(line, &h, 2).to_vec();
                match found.iter_mut().find(|e| e.0 == base) {
                    Some(e) => e.1 = v,
                    None => found.push((base, v)),
                }
            }
        }
    }
    found
}

fn has_word(local: &[char], text: &[char]) -> bool {
    re(&format!(r"(?<![\w.>]){}\b", sx(&escape(local)))).search(text, 0).is_some()
}

/// `_one(lines, parameter, cursor, words, bias)`.
fn one(lines: &[Text], parameter: &[char], cursor: &[char], words: &[char], bias: i128, rx: &Rx) -> Option<Vec<Text>> {
    let mut depth = 0i64;
    let mut depths = vec![];
    for line in lines {
        depths.push(depth);
        let b = blank(line);
        depth += count_ch(&b, '{') - count_ch(&b, '}');
    }
    let mut offsets: Vec<(Text, i128)> = vec![(parameter.to_vec(), 0)];
    let mut drop: std::collections::BTreeSet<usize> = Default::default();
    for (k, line) in lines.iter().enumerate() {
        if let Some(h) = rx.chain.match_at(line, 0) {
            let (name, base) = (group(line, &h, 1), group(line, &h, 2));
            if depths[k] == 1 && group(line, &h, 3) == ['+'] && offsets.iter().any(|o| o.0 == base) && !offsets.iter().any(|o| o.0 == name) {
                let at = offsets.iter().find(|o| o.0 == base).unwrap().1 + n0(group(line, &h, 4));
                offsets.push((name.to_vec(), at));
                drop.insert(k);
            }
        }
    }
    let Some(ci) = offsets.iter().position(|o| o.0 == cursor) else { return None };
    if offsets[ci].1 % 8 != 0 || offsets[ci].1 == 0 {
        return None;
    }
    let start = offsets.remove(ci).1;
    let setup: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| rx.chain.match_at(line, 0).is_some_and(|h| group(line, &h, 1) == words && group(line, &h, 2) == cursor))
        .map(|(k, _)| k)
        .collect();
    if setup.len() != 1 {
        return None;
    }
    drop.insert(setup[0]);
    let mut head: BTreeMap<i128, Text> = BTreeMap::new();
    let mut tail: BTreeMap<i128, Text> = BTreeMap::new();
    let (mut head_lines, mut tail_lines): (Vec<usize>, Vec<usize>) = (vec![], vec![]);
    let (mut runs, mut run): (Vec<Vec<usize>>, Vec<usize>) = (vec![], vec![]);
    let mut returned: Option<usize> = None;
    for (k, line) in lines.iter().enumerate() {
        let store = rx.store.match_at(line, 0);
        let step = rx.step.match_at(line, 0);
        let back = rx.ret.match_at(line, 0);
        let in_run = step.as_ref().is_some_and(|s| group(line, s, 1) == cursor || group(line, s, 1) == words) || store.as_ref().is_some_and(|s| group(line, s, 1) == words);
        if !run.is_empty() && (!in_run || depths[k] != depths[run[0]]) {
            runs.push(std::mem::take(&mut run));
        }
        if in_run {
            run.push(k);
        } else if store.as_ref().is_some_and(|s| offsets.iter().any(|o| o.0 == group(line, s, 1))) && depths[k] == 1 {
            let s = store.as_ref().unwrap();
            let base = offsets.iter().find(|o| o.0 == group(line, s, 1)).unwrap().1;
            let at = base + n0(group(line, s, 2));
            if head.contains_key(&at) || at >= start {
                return None;
            }
            head.insert(at, group(line, s, 3).to_vec());
            head_lines.push(k);
        } else if store.as_ref().is_some_and(|s| group(line, s, 1) == cursor) && depths[k] == 1 {
            let s = store.as_ref().unwrap();
            let at = n0(group(line, s, 2));
            if tail.contains_key(&at) {
                return None;
            }
            tail.insert(at, group(line, s, 3).to_vec());
            tail_lines.push(k);
        } else if back.as_ref().is_some_and(|s| group(line, s, 1) == cursor) {
            if returned.is_some() || depths[k] != 1 {
                return None;
            }
            returned = Some(k);
        }
    }
    if !run.is_empty() {
        runs.push(run);
    }
    let returned = match returned {
        Some(r) if !runs.is_empty() && !head_lines.is_empty() && !tail_lines.is_empty() => r,
        _ => return None,
    };
    let (first, last) = (head_lines[0], *head_lines.last().unwrap());
    if (first..=last).any(|k| !is_blank(&lines[k]) && !drop.contains(&k) && !head_lines.contains(&k)) {
        return None;
    }
    if last > runs[0][0] || tail_lines[0] < *runs.last().unwrap().last().unwrap() || returned < *tail_lines.last().unwrap() {
        return None;
    }
    let heading = commands(&head, start / 8);
    let rb = rx.ret.match_at(&lines[returned], 0).unwrap();
    let size = n0(group(&lines[returned], &rb, 2));
    let trailing = if size % 8 == 0 { commands(&tail, size / 8) } else { None };
    let (heading, trailing) = match (heading, trailing) {
        (Some(h), Some(t)) => (h, t),
        _ => return None,
    };
    let mut replace: BTreeMap<usize, Vec<Text>> = BTreeMap::new();
    for g in &runs {
        let (mut stepped, mut by_cursor, mut found) = (0i128, 0i128, BTreeMap::<i128, Text>::new());
        for &k in g {
            let line = &lines[k];
            let step = rx.step.match_at(line, 0);
            match step {
                Some(s) if group(line, &s, 1) == words => stepped += n0(group(line, &s, 2)),
                Some(s) => by_cursor += n0(group(line, &s, 2)),
                None => {
                    let s = rx.store.match_at(line, 0).unwrap();
                    let at = bias + stepped + n0(group(line, &s, 2));
                    if found.contains_key(&at) {
                        return None;
                    }
                    found.insert(at, group(line, &s, 3).to_vec());
                }
            }
        }
        if stepped != by_cursor || stepped == 0 || stepped % 8 != 0 {
            return None;
        }
        let cmds = commands(&found, stepped / 8)?;
        replace.insert(g[0], blocks(&cmds, parameter, &indent_of(&lines[g[0]])));
        drop.extend(g[1..].iter().copied());
    }
    replace.insert(first, blocks(&heading, parameter, &indent_of(&lines[first])));
    replace.insert(tail_lines[0], blocks(&trailing, parameter, &indent_of(&lines[tail_lines[0]])));
    drop.extend(head_lines[1..].iter().copied());
    drop.extend(tail_lines[1..].iter().copied());
    let mut ret_line = indent_of(&lines[returned]);
    ret_line.extend(c(&format!("return {};", sx(parameter))));
    replace.insert(returned, vec![ret_line]);
    let mut out: Vec<Text> = vec![];
    for (k, line) in lines.iter().enumerate() {
        if let Some(r) = replace.get(&k) {
            out.extend(r.iter().cloned());
        } else if !drop.contains(&k) {
            out.push(line.clone());
        }
    }
    let mut gone: Vec<Text> = offsets.iter().filter(|o| o.0 != parameter).map(|o| o.0.clone()).collect();
    gone.push(cursor.to_vec());
    gone.push(words.to_vec());
    let mut body: Text = vec![];
    for (i, l) in out.iter().enumerate() {
        if i > 0 {
            body.push('\n');
        }
        body.extend_from_slice(l);
    }
    for local in &gone {
        let decl = re(&format!(r"(?m)^[ \t]*(?:void|u8|s8|char)[ \t]*\*[ \t]*{}[ \t]*;[ \t]*\n", sx(local)));
        if let Some(m) = decl.search(&body, 0) {
            body.drain(m[0].unwrap()..m[1].unwrap());
        }
        if has_word(local, &blank(&body)) {
            return None;
        }
    }
    let uses = finditer(&re(&format!(r"(?<![\w.>]){}\b", sx(&escape(parameter)))), &blank(&body), 0, body.len()).len() as i128;
    let cmd_count = heading.len() as i128
        + trailing.len() as i128
        + replace.iter().filter(|(k, _)| **k != first && **k != tail_lines[0] && **k != returned).map(|(_, v)| (v.len() / 6) as i128).sum::<i128>();
    if uses != 3 * cmd_count + 1 {
        return None;
    }
    Some(body.split(|&ch| ch == '\n').map(|s| s.to_vec()).collect())
}

/// `_rewrite(source, name, parameter)`: `Ok(None)` when no child; `Err(())` when Python would raise.
fn rewrite(source: &[char], name: &[char], parameter: &[char]) -> Result<Option<Text>, ()> {
    let span = find(source, name).ok_or(())?;
    let clean = blank(source);
    let opening = clean[span.0..span.1.min(clean.len())].iter().position(|&ch| ch == '{').map(|p| p + span.0).ok_or(())?;
    let text = &source[opening..span.1];
    let lines: Vec<Text> = text.split(|&ch| ch == '\n').map(|s| s.to_vec()).collect();
    let rx = rxs();
    for (cursor, (words, bias)) in pairs(&lines, &rx) {
        let Some(child) = one(&lines, parameter, &cursor, &words, bias, &rx) else { continue };
        let mut prefix = source[..opening].to_vec();
        let between = &prefix[span.0.min(prefix.len())..];
        let start = if !is_blank(between) {
            let lim = (span.0 + 1).min(prefix.len());
            prefix[..lim].iter().rposition(|&ch| ch == '\n').map_or(0, |p| p + 1)
        } else {
            span.0
        };
        if !contains(&prefix, "RepairGfxWords;") {
            let mut np = prefix[..start].to_vec();
            np.extend(c(WORDS));
            np.extend_from_slice(&prefix[start..]);
            prefix = np;
        }
        let mut out = prefix;
        for (i, l) in child.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.extend_from_slice(l);
        }
        out.extend_from_slice(&source[span.1..]);
        return Ok(Some(out));
    }
    Ok(None)
}

fn contains(t: &[char], needle: &str) -> bool {
    let n = c(needle);
    t.windows(n.len()).any(|w| w == n.as_slice())
}

/// `variants(source, name, header='')`. `None`: keep the Python (see the module comment).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    RAISED.with(|r| r.set(false));
    let out = variants_inner(source, name);
    if RAISED.with(|r| r.get()) {
        None
    } else {
        out
    }
}

fn variants_inner(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    if find(source, name).is_none() {
        return Some(vec![]);
    }
    let read = plain_fields(source, name).unwrap_or_else(|| source.to_vec());
    let unexp = unexpanded(&read, name);
    let parameter = re(&format!(r"(?:void|u8|s8|char)[ \t]*\*[ \t]*({IDENT})[ \t]*(?=[,)])"));
    for text in [Some(read), unexp] {
        let Some(text) = text.filter(|t| !t.is_empty()) else { continue };
        let span = find(&text, name)?;
        let clean = blank(&text);
        let opening = clean[span.0..span.1.min(clean.len())].iter().position(|&ch| ch == '{').map(|p| p + span.0)?;
        let at = rfind_str(&clean, name, opening);
        if at < 0 {
            return None;
        }
        let head = &clean[at as usize..opening];
        for p in finditer(&parameter, head, 0, head.len()) {
            let pname = group(head, &p, 1).to_vec();
            let child = match rewrite(&text, name, &pname) {
                Ok(Some(ch)) if !ch.is_empty() => ch,
                Ok(_) => continue,
                Err(()) => return None,
            };
            let mut result: Vec<(String, Text)> = vec![(FAMILY.to_string(), child.clone())];
            let looped = loops(&child, name)?;
            result.extend(looped.iter().filter(|(f, _)| f == LOOP_ALL).map(|(_, t)| (LOOP_FAMILY.to_string(), t.clone())));
            if result.len() == 1 {
                result.extend(looped.into_iter().map(|(_, t)| (LOOP_FAMILY.to_string(), t)).take(1));
            }
            return Some(result);
        }
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "returned_gfx_loop.variants" => {
            if a.len() != 3 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[allow(dead_code)]
fn unused() -> Text {
    cs("")
}
