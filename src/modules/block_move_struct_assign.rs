//! block_move_struct_assign.py: m2c's expansion of a GCC block move (word loop, alignment test, `lwl`/`lwr` arm, tail
//! words) as the struct assignment the game wrote. Complete (`int('010', 0)` raising answers `ni`).
use super::c_scan::close as c_close;
use super::csource::{blank, find};
use super::pattern_repairs::{re, re_m, slice};
use super::wave13_c_util::*;
use super::wave3_m_util::strip;
use super::{cs, escape};

const FAMILY: &str = "block_move_struct_assign";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const EXPR: &str = r"[^;{}\n]+?";

fn word(n: &str) -> String {
    format!(r"M2C_FIELD\(\s*(?P<{n}>{ID})\s*,\s*(?P<{n}t>[su](?:8|16|32))\s*\*\s*,\s*(?P<{n}o>{NUM})\s*\)")
}
fn store_pat() -> String {
    format!(r"[ \t]*{}\s*=\s*(?:\(\s*[su](?:8|16|32)\s*\)\s*)?(?P<un>M2C_UNALIGNED(?:16|32)\(\s*)?{}\s*\)?\s*;[ \t]*\n", word("l"), word("r"))
}
fn zero_pat() -> String {
    format!(r"[ \t]*\*\(\s*(?P<lt>[su](?:8|16|32))\s*\*\s*\)\s*(?P<l>{ID})\s*=\s*(?:\(\s*[su](?:8|16|32)\s*\)\s*)?\*\(\s*(?P<rt>[su](?:8|16|32))\s*\*\s*\)\s*(?P<r>{ID})\s*;[ \t]*\n")
}

type Named = (Caps, std::collections::HashMap<String, usize>);
fn nm(pat: &str, t: &[char], pos: usize) -> Option<Named> {
    let r = super::rx(&[&cs(pat)], 0);
    let names = r.names.clone();
    r.match_at(t, pos).map(|c| (c, names))
}
fn ng<'a>(t: &'a [char], m: &Named, k: &str) -> &'a [char] { g(t, &m.0, m.1[k]) }
fn mend(m: &Named) -> usize { m.0[1].unwrap() }
fn mstart(m: &Named) -> usize { m.0[0].unwrap() }

fn set_eq(a: &[Text], b: &[&Text]) -> bool {
    a.iter().all(|x| b.contains(&x)) && b.iter().all(|x| a.contains(x))
}

/// `_stores(text, pos, dst, src)`: ([(offset, width)], end).
fn stores(text: &[char], mut pos: usize, dst: &[char], src: &[char]) -> R<(Vec<(i128, i128)>, usize)> {
    let mut found = vec![];
    loop {
        let (plain, m, l, r, lt, rt): (bool, Named, &[char], &[char], &[char], &[char]);
        if let Some(mm) = nm(&store_pat(), text, pos) {
            plain = false; l = ng(text, &mm, "l"); r = ng(text, &mm, "r"); lt = ng(text, &mm, "lt"); rt = ng(text, &mm, "rt"); m = mm;
        } else if let Some(mm) = nm(&zero_pat(), text, pos) {
            plain = true; l = ng(text, &mm, "l"); r = ng(text, &mm, "r"); lt = ng(text, &mm, "lt"); rt = ng(text, &mm, "rt"); m = mm;
        } else { break; }
        let zero = cs("0");
        let offset: &[char] = if plain { &zero } else { ng(text, &m, "lo") };
        if l != dst || r != src || (!plain && offset != ng(text, &m, "ro")) || lt[1..] != rt[1..] { break; }
        let width = match txt(&lt[1..]).as_str() { "8" => 1, "16" => 2, _ => 4 };
        found.push((num(offset)?, width));
        pos = mend(&m);
    }
    Ok((found, pos))
}

/// Steps `var += k;` lines from `pos`: (map var -> k in insertion order, end).
fn steps_at(text: &[char], mut pos: usize) -> R<(Vec<(Text, i128)>, usize)> {
    let mut steps: Vec<(Text, i128)> = vec![];
    let pat = format!(r"[ \t]*({ID})\s*\+=\s*({NUM})\s*;[ \t]*\n");
    while let Some(s) = re(&pat).match_at(text, pos) {
        let v = g(text, &s, 1).to_vec();
        let k = num(g(text, &s, 2))?;
        match steps.iter_mut().find(|(n, _)| *n == v) { Some(e) => e.1 = k, None => steps.push((v, k)) }
        pos = s[1].unwrap();
    }
    Ok((steps, pos))
}

fn distinct_values(steps: &[(Text, i128)]) -> usize {
    let mut v: Vec<i128> = steps.iter().map(|s| s.1).collect();
    v.sort();
    v.dedup();
    v.len()
}

fn range4(step: i128) -> Vec<i128> { let mut v = vec![]; let mut o = 0; while o < step { v.push(o); o += 4; } v }

/// `_loop(text, pos, dst, src, end)`: (step, end) or None.
fn loop_at(text: &[char], pos: usize, dst: &[char], src: &[char], end: &[char]) -> R<Option<(i128, usize)>> {
    let Some(m) = re(r"[ \t]*do\s*\{[ \t]*\n").match_at(text, pos) else { return Ok(None) };
    let (words, pos) = stores(text, m[1].unwrap(), dst, src)?;
    let (steps, pos) = steps_at(text, pos)?;
    let (d, s) = (dst.to_vec(), src.to_vec());
    let names: Vec<Text> = steps.iter().map(|x| x.0.clone()).collect();
    if words.is_empty() || !set_eq(&names, &[&d, &s]) || distinct_values(&steps) != 1 { return Ok(None); }
    let step = steps.iter().find(|x| x.0 == s).unwrap().1;
    if words.iter().map(|w| w.0).collect::<Vec<_>>() != range4(step) || words.iter().any(|w| w.1 != 4) { return Ok(None); }
    let tail = re(&format!(r"[ \t]*\}}\s*while\s*\(\s*{}\s*!=\s*{}\s*\)\s*;[ \t]*\n", txt(&escape(src)), txt(&escape(end)))).match_at(text, pos);
    Ok(tail.map(|t| (step, t[1].unwrap())))
}

fn plain(expr: &[char]) -> Text { expr.iter().copied().filter(|&c| !crate::scan::py_isspace(c) && c != '(' && c != ')' && c != '&').collect() }

fn word_cursors(text: &[char], names: &[&Text]) -> bool {
    names.iter().all(|n| re(&format!(r"\b(?:M2C_UNK|M2C_UNK32|s32|u32|int)\s*\*\s*{}\s*[;,]", txt(&escape(n)))).search(text, 0).is_some())
}

struct Bounded { dst: Text, src: Text, step: i128, n: i128, end: usize }

/// `_bounded(text, pos, inits)`.
fn bounded(text: &[char], pos: usize, inits: &[(Text, Text)]) -> R<Option<Bounded>> {
    let Some(opened) = re(r"[ \t]*do\s*\{[ \t]*\n").match_at(text, pos) else { return Ok(None) };
    let o_end = opened[1].unwrap();
    let first: Option<(Text, Text)> = if let Some(m) = nm(&store_pat(), text, o_end) { Some((ng(text, &m, "l").to_vec(), ng(text, &m, "r").to_vec())) }
        else { nm(&zero_pat(), text, o_end).map(|m| (ng(text, &m, "l").to_vec(), ng(text, &m, "r").to_vec())) };
    let Some((dst, src)) = first else { return Ok(None) };
    let init_names: Vec<Text> = inits.iter().map(|x| x.0.clone()).collect();
    if dst == src || !set_eq(&init_names, &[&dst, &src]) { return Ok(None); }
    let (words, pos) = stores(text, o_end, &dst, &src)?;
    let (mut steps, pos) = steps_at(text, pos)?;
    let names: Vec<Text> = steps.iter().map(|x| x.0.clone()).collect();
    if !set_eq(&names, &[&dst, &src]) || distinct_values(&steps) != 1 { return Ok(None); }
    let sstep = steps.iter().find(|x| x.0 == src).unwrap().1;
    if words.len() as i128 == sstep && sstep > 1 && word_cursors(text, &[&dst, &src]) {
        for s in &mut steps { s.1 *= 4; }
    }
    let sstep = steps.iter().find(|x| x.0 == src).unwrap().1;
    if words.iter().map(|w| w.0).collect::<Vec<_>>() != range4(sstep) || words.iter().any(|w| w.1 != 4) { return Ok(None); }
    let pat = format!(r"[ \t]*\}}\s*while\s*\(\s*{}\s*!=\s*([^;{{}}\n]+?)\s*\+\s*({NUM})\s*\)*\s*;[ \t]*\n", txt(&escape(&src)));
    let Some(test) = re(&pat).match_at(text, pos) else { return Ok(None) };
    let init_src = &inits.iter().find(|x| x.0 == src).unwrap().1;
    let bound = plain(g(text, &test, 1));
    if bound != plain(init_src) && bound != src { return Ok(None); }
    let n = num(g(text, &test, 2))?;
    if sstep == 0 { return Err(()); }
    if n % sstep != 0 { return Ok(None); }
    Ok(Some(Bounded { dst, src, step: sstep, n, end: test[1].unwrap() }))
}

struct Run { start: usize, stop: usize, indent: Text, dinit: Text, sinit: Text, size: i128, tested: bool, names: Vec<Text> }

fn max_tail(tail: &[(i128, i128)]) -> i128 { tail.iter().map(|(o, w)| o + w).max().unwrap_or(0) }

/// `_inline_end(text, at)`.
fn inline_end(text: &[char], at: usize) -> R<Option<Run>> {
    let pair = format!(r"([ \t]*)({ID})\s*=\s*({EXPR})\s*;[ \t]*\n[ \t]*({ID})\s*=\s*({EXPR})\s*;[ \t]*\n");
    let Some(head) = re(&pair).match_at(text, at) else { return Ok(None) };
    let mut inits: Vec<(Text, Text)> = vec![];
    for (k, v) in [(2, 3), (4, 5)] {
        let (name, init) = (g(text, &head, k).to_vec(), strip(g(text, &head, v)).to_vec());
        match inits.iter_mut().find(|(n, _)| *n == name) { Some(e) => e.1 = init, None => inits.push((name, init)) }
    }
    let test = re(r"[ \t]*if\s*\(([^{};\n]*)&\s*3\s*\)\s*\)?\s*\{[ \t]*\n").match_at(text, head[1].unwrap());
    let from = test.as_ref().map_or(head[1].unwrap(), |t| t[1].unwrap());
    let Some(lp) = bounded(text, from, &inits)? else { return Ok(None) };
    let mut pos = lp.end;
    if test.is_some() {
        let Some(middle) = re(r"[ \t]*\}\s*else\s*\{[ \t]*\n").match_at(text, pos) else { return Ok(None) };
        let Some(other) = bounded(text, middle[1].unwrap(), &inits)? else { return Ok(None) };
        let Some(closing) = re(r"[ \t]*\}[ \t]*\n").match_at(text, other.end) else { return Ok(None) };
        if other.dst != lp.dst || other.src != lp.src || other.step != lp.step || other.n != lp.n { return Ok(None); }
        pos = closing[1].unwrap();
    }
    let (tail, pos) = stores(text, pos, &lp.dst, &lp.src)?;
    let size = lp.n + max_tail(&tail);
    let get = |n: &Text| inits.iter().find(|x| x.0 == *n).unwrap().1.clone();
    Ok(Some(Run { start: head[0].unwrap(), stop: pos, indent: g(text, &head, 1).to_vec(), dinit: get(&lp.dst), sinit: get(&lp.src), size, tested: test.is_some(), names: vec![lp.dst.clone(), lp.src.clone()] }))
}

/// `_run(text, at)`.
fn run(text: &[char], at: usize) -> R<Option<Run>> {
    let head_pat = format!(r"([ \t]*)({ID})\s*=\s*({EXPR})\s*;[ \t]*\n[ \t]*({ID})\s*=\s*({EXPR})\s*;[ \t]*\n[ \t]*({ID})\s*=\s*({EXPR})\s*\+\s*({NUM})\s*;[ \t]*\n");
    let Some(head) = re(&head_pat).match_at(text, at) else { return Ok(None) };
    let (dst, src, end) = (g(text, &head, 2).to_vec(), g(text, &head, 4).to_vec(), g(text, &head, 6).to_vec());
    if dst == src || dst == end || src == end { return Ok(None); }
    let ebase = strip(g(text, &head, 7));
    if ebase != strip(g(text, &head, 5)) && ebase != src.as_slice() { return Ok(None); }
    let mut pos = head[1].unwrap();
    let mut tested = false;
    let test = re(r"[ \t]*if\s*\(([^{};\n]*)&\s*3\s*\)\s*\)?\s*\{[ \t]*\n").match_at(text, pos);
    if let Some(t) = test {
        let Some(first) = loop_at(text, t[1].unwrap(), &dst, &src, &end)? else { return Ok(None) };
        let Some(middle) = re(r"[ \t]*\}\s*else\s*\{[ \t]*\n").match_at(text, first.1) else { return Ok(None) };
        let Some(second) = loop_at(text, middle[1].unwrap(), &dst, &src, &end)? else { return Ok(None) };
        let Some(closing) = re(r"[ \t]*\}[ \t]*\n").match_at(text, second.1) else { return Ok(None) };
        if first.0 != second.0 { return Ok(None); }
        pos = closing[1].unwrap();
        tested = true;
    } else {
        let Some(lp) = loop_at(text, pos, &dst, &src, &end)? else { return Ok(None) };
        pos = lp.1;
    }
    let (tail, pos) = stores(text, pos, &dst, &src)?;
    let size = num(g(text, &head, 8))? + max_tail(&tail);
    Ok(Some(Run { start: head[0].unwrap(), stop: pos, indent: g(text, &head, 1).to_vec(), dinit: strip(g(text, &head, 3)).to_vec(), sinit: strip(g(text, &head, 5)).to_vec(), size, tested, names: vec![dst, src, end] }))
}

fn drop_locals(mut text: Text, names: &[Text], start: usize, mut stop: usize) -> Text {
    for name in names {
        let decl = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*?\**[ \t]*\(?\**[ \t]*{}\b[^;\n]*;[ \t]*\n", txt(&escape(name))));
        let found = decl.search(&text[..stop.min(text.len())], start);
        if let Some(f) = found {
            let (a, b) = (f[0].unwrap(), f[1].unwrap());
            let mut t = text[..a].to_vec();
            t.extend_from_slice(&text[b..]);
            text = t;
            stop -= b - a;
        }
    }
    text
}

/// `_retype_local`: `Ok(None)` is Python's None, `Ok(Some(None))` is False, `Ok(Some(Some(text)))` the new text.
fn retype_local(text: &[char], init: &[char], record: &str, start: usize, stop: usize) -> Option<Option<Text>> {
    let local = full(&format!(r"\(?\s*(?&)\s*({ID})\s*\)?"), init)?;
    let lname = g(init, &local, 1);
    let decl = re_m(&format!(r"^([ \t]*)(?:M2C_UNK|M2C_UNK32|s32|u32|int)[ \t]+{}[ \t]*;", txt(lname)));
    let found = decl.search(&text[..stop.min(text.len())], start)?;
    let body = slice(text, found[1].unwrap(), stop);
    if re(&format!(r"(?<![&\w.]){}\b", txt(lname))).search(body, 0).is_some() { return Some(None); }
    let mut out = text[..found[0].unwrap()].to_vec();
    out.extend(cs(&format!("{}{} {};", txt(g(text, &found, 1)), record, txt(lname))));
    out.extend_from_slice(&text[found[1].unwrap()..]);
    Some(Some(out))
}

fn single(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[span.0.min(clean.len())..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| span.0 + p) else { return Ok(vec![]) };
    let end = match c_close(&clean, opening as isize, &cs("{"), &cs("}")) { Some(e) if e > 0 => e as usize, _ => return Ok(vec![]) };
    let mut result: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    let mut pos = opening + 1;
    while pos < end {
        let Some(line) = clean[pos..end].iter().position(|&c| c == '\n').map(|p| pos + p) else { break };
        let r = match run(&clean, line + 1)? { Some(r) => Some(r), None => inline_end(&clean, line + 1)? };
        pos = line + 1;
        let Some(r) = r else { continue };
        let outside: Text = [&clean[opening..r.start], &clean[r.stop..end]].concat();
        if r.names.iter().any(|n| re(&format!(r"\b{}\b", txt(&escape(n)))).find_all(&outside).len() > 1) { pos = r.stop; continue; }
        let kinds: Vec<&str> = if r.size % 4 != 0 { vec!["bytes"] } else if r.tested { vec!["bytes", "words"] } else { vec!["words", "bytes"] };
        for kind in kinds {
            let record = format!("__repair_block{:X}{}", r.size, if kind == "bytes" { "" } else { "w" });
            let member = if kind == "bytes" { format!("u8 data[0x{:X}]", r.size) } else { format!("s32 data[0x{:X}]", r.size / 4) };
            let typedef = cs(&format!("typedef struct {{ {member}; }} {record};\n"));
            let line_text = cs(&format!("{}*({record} *)({}) = *({record} *)({});\n", txt(&r.indent), txt(&r.dinit), txt(&r.sinit)));
            let mut text: Text = [&source[..r.start], line_text.as_slice(), &source[r.stop..]].concat();
            let mut body_end = end as i128 + line_text.len() as i128 - (r.stop - r.start) as i128;
            let before = text.len();
            text = drop_locals(text, &r.names, span.0, body_end as usize);
            body_end -= before as i128 - text.len() as i128;
            let stepped = re(&format!(r"(?<![\w.>]){}\s*\+=\s*4\s*;", txt(&escape(&r.names[0])))).search(slice(&clean, r.start, r.stop), 0).is_some();
            let retyped = if stepped { retype_local(&text, &r.dinit, &record, span.0, body_end as usize) } else { None };
            match retyped { Some(None) => continue, Some(Some(t)) if !t.is_empty() => text = t, _ => {} }
            let at = source[..span.0.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            if !has(source, &txt(&typedef)) {
                let mut t = text[..at.min(text.len())].to_vec();
                t.extend_from_slice(&typedef);
                t.extend_from_slice(&text[at.min(text.len())..]);
                text = t;
            }
            if !seen.contains(&text) { seen.push(text.clone()); result.push((cs(FAMILY), text)); }
        }
        pos = r.stop;
    }
    result.truncate(6);
    Ok(result)
}

/// `variants(source, name)`: each block move written as its assignment, then all of them in one child.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let mut out = single(source, name)?;
    let mut texts: Vec<Text> = vec![];
    let mut text = source.to_vec();
    for _ in 0..4 {
        let children = single(&text, name)?;
        let Some(first) = children.into_iter().next() else { break };
        text = first.1;
        texts.push(text.clone());
    }
    if texts.len() > 1 { out.push((cs(FAMILY), texts.pop().unwrap())); }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "block_move_struct_assign.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            Err(()) => "ni".into(),
        }),
        _ => None,
    }
}
