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

/// Just past the bracket closing the one at `opening`.
fn past(clean: &[char], opening: usize, left: char, right: char) -> Option<usize> {
    c_close(clean, opening as isize, &[left], &[right]).filter(|&e| e > 0).map(|e| e as usize + 1)
}

/// One copy m2c spelled loosely: the lines it covers, both ends' first addresses, the cursors and the size.
struct Copy { start: usize, stop: usize, dst: Text, src: Text, dinit: Option<Text>, sinit: Option<Text>, size: i128, tested: bool, after: Text, carry: Vec<Text>, scratch: Vec<Text> }

/// A 16-byte loop: the two cursors, how many bytes it moves, where it ends.
struct Loop { dst: Text, src: Text, bytes: i128, stop: usize, scratch: Vec<Text> }

/// The statements of a loop body or tail, through the fences searches leave round them (`{ s; }`, `do { s; } while (0);`).
fn flat(text: &[char]) -> Vec<Text> {
    let open = super::csource::sub(&re(r"\bwhile\s*\(\s*0\s*\)\s*;|\bdo\b|[{}]"), text, &cs(" "));
    open.split(|&c| c == ';').map(|part| strip(part).to_vec()).filter(|part| !part.is_empty()).collect()
}

/// A statement in the spellings a search leaves (#1798135562, #1798136292 of the request list), as the `M2C_FIELD` move the
/// rest reads: the field macro written out (`(*(T *)((s8 *)p + K))`) and a word moved by `__builtin_memcpy`.
fn normal(statement: &[char]) -> Text {
    let side = format!(r"\(\s*(?:s8|char)\s*\*\s*\)\s*\(\s*\(\s*(?:s8|char)\s*\*\s*\)\s*\(?\s*({ID})\s*\)?\s*\+\s*({NUM})\s*\)");
    if let Some(m) = full(&format!(r"__builtin_memcpy\(\s*{side}\s*,\s*{side}\s*,\s*4\s*\)"), statement) {
        let field = |k: usize| format!("M2C_FIELD({}, s32 *, {})", txt(g(statement, &m, k)), txt(g(statement, &m, k + 1)));
        return cs(&format!("{} = M2C_UNALIGNED32({})", field(1), field(3)));
    }
    let core = format!(r"\*\s*\(\s*(\w+)\s*\*\s*\)\s*\(\s*\(\s*(?:s8|char)\s*\*\s*\)\s*({ID})\s*\+\s*({NUM})\s*\)");
    let field = |t: &[char], m: &[Option<usize>]| cs(&format!("M2C_FIELD({}, {} *, {})", txt(g(t, m, 2)), txt(g(t, m, 1)), txt(g(t, m, 3))));
    let text = super::csource::sub_with(&re(&format!(r"(?<!\w)\(\s*{core}\s*\)")), statement, field);
    super::csource::sub_with(&re(&core), &text, field)
}

/// The tail word as m2c writes it through the cursors themselves, `*d = *s;` with both declared word pointers (or
/// `*(s32 *)d = *(s32 *)s;`), in the field spelling: the word at offset 0 of where the loop left them.
fn cursor_word(statement: &[char], body: &[char], dst: &[char], src: &[char]) -> Option<Text> {
    let side = format!(r"\*\s*(\(\s*(?:s32|u32|int|M2C_UNK|M2C_UNK32)\s*\*\s*\)\s*)?({ID})");
    let m = full(&format!(r"{side}\s*=\s*{side}"), statement)?;
    let (d, s) = (g(statement, &m, 2), g(statement, &m, 4));
    // an uncast `*d = *s` is a word only through word pointers
    if d != dst || s != src || ((m[2].is_none() || m[6].is_none()) && !word_cursors(body, &[&d.to_vec(), &s.to_vec()])) { return None; }
    Some(cs(&format!("M2C_FIELD({}, s32 *, 0) = M2C_FIELD({}, s32 *, 0)", txt(d), txt(s))))
}

/// `K` of `BASE + K` or `BASE - K`, signed, for a match of `sum()`.
fn signed(text: &[char], m: &Caps) -> Option<i128> {
    let k = num(g(text, m, 3)).ok()?;
    Some(if g(text, m, 2) == ['-'] { -k } else { k })
}
fn sum() -> String { format!(r"\(*([^;]*?)([+-])\s*({NUM})\s*\)*") }

/// `M2C_FIELD(d, T *, K) = M2C_FIELD(s, U *, K)`: (d, s, K, width). Under `M2C_UNALIGNED32` it is a word whatever `T` says.
fn moved(statement: &[char]) -> Option<(Text, Text, i128, i128)> {
    let field = format!(r"M2C_FIELD\(\s*({ID})\s*,\s*((?:const\s+)?\w+)\s*\*\s*,\s*({NUM})\s*\)");
    let m = full(&format!(r"{field}\s*=\s*(?:\(\s*\w+\s*\)\s*)?(M2C_UNALIGNED(?:16|32)\(\s*)?{field}(\s*\))?"), statement)?;
    let offset = num(g(statement, &m, 3)).ok()?;
    if num(g(statement, &m, 7)).ok()? != offset || m[8].is_some() != m[16].is_some() { return None; }
    let width = |k: usize| match txt(g(statement, &m, k)).trim_start_matches("const").trim() {
        "s8" | "u8" | "char" | "M2C_UNK8" => 1,
        "s16" | "u16" | "M2C_UNK16" => 2,
        "s32" | "u32" | "int" | "M2C_UNK" | "M2C_UNK32" => 4,
        // the word record an earlier repair wrote a run of words as
        t => t.strip_prefix("__repair_words").and_then(|n| n.parse::<i128>().ok()).filter(|n| (1..=4).contains(n)).map_or(0, |n| 4 * n),
    };
    let width = match m[8].map(|_| txt(g(statement, &m, 4))) {
        Some(t) if t.contains("32") => 4,
        Some(_) => 2,
        None if width(2) == width(6) => width(2),
        None => 0,
    };
    (width > 0).then(|| (g(statement, &m, 1).to_vec(), g(statement, &m, 5).to_vec(), offset, width))
}

/// What the last `name = VALUE;` before `at` gives a local: the value and where the statement starts and ends.
fn set_before(clean: &[char], opening: usize, at: usize, name: &[char]) -> Option<(Text, usize, usize)> {
    let sets = re(&format!(r"(?<![\w.>*]){}\s*=(?!=)\s*([^;{{}}]*);", txt(&escape(name)))).find_all(&clean[opening..at]);
    let m = sets.last()?;
    Some((strip(g(&clean[opening..at], m, 1)).to_vec(), opening + m[0]?, opening + m[1]?))
}

/// The loop at `at`, where its `do` or its label starts.
fn loose_loop(clean: &[char], opening: usize, at: usize, end: usize) -> Option<Loop> {
    let head = re(&format!(r"(?:do\s*\{{|({ID})\s*:(?!:)\s*(\{{)?)")).match_at(&clean[at..end], 0)?;
    let jump = |label: &[char]| {
        let label = txt(&escape(label));
        format!(r"(?<!\w)if\s*\(\s*(\w+)\s*!=\s*([^;{{}}]*)\)\s*(?:\{{\s*goto\s+{label}\s*;\s*\}}|goto\s+{label}\s*;)")
    };
    let (body, left, right, stop): (&[char], &[char], &[char], usize) = if head[2].is_some() && head[4].is_none() {
        // a bare label, as m2c writes it: the loop is the statements up to the jump back
        let from = at + head[1]?;
        let rest = &clean[from..end];
        let m = re(&jump(g(&clean[at..end], &head, 1))).search(rest, 0)?;
        (&rest[..m[0]?], g(rest, &m, 1), g(rest, &m, 2), from + m[1]?)
    } else {
        let open = at + head[1]? - 1;
        let close = past(clean, open, '{', '}')?;
        let rest = &clean[close..end];
        let m = if head[2].is_none() {
            re(r"\s*while\s*\(\s*(\w+)\s*!=\s*([^;{}]*)\)\s*;").match_at(rest, 0)?
        } else {
            re(&format!(r"\s*{}", jump(g(&clean[at..end], &head, 1)))).match_at(rest, 0)?
        };
        (&clean[open + 1..close - 1], g(rest, &m, 1), g(rest, &m, 2), close + m[1]?)
    };
    let (mut words, mut steps): (Vec<i128>, Vec<(Text, i128)>) = (vec![], vec![]);
    let mut ends: Option<(Text, Text)> = None;
    // a word loaded into a scratch local first and stored from it later in the body
    let (mut staged, mut scratch): (Vec<(Text, Text)>, Vec<Text>) = (vec![], vec![]);
    for statement in flat(body) {
        let mut statement = normal(&statement);
        // a scratch word declared in the loop's own block goes with the loop
        if full(&format!(r"(?:M2C_UNK(?:8|16|32)?|[su](?:8|16|32)|int)\s+{ID}"), &statement).is_some() { continue; }
        if let Some(m) = full(&format!(r"({ID})\s*=\s*((?:\(\s*\w+\s*\)\s*)?(?:M2C_UNALIGNED32\(\s*)?M2C_FIELD\([^;]*)"), &statement) {
            staged.push((g(&statement, &m, 1).to_vec(), g(&statement, &m, 2).to_vec()));
            continue;
        }
        if let Some(m) = full(&format!(r"(M2C_FIELD\([^;=]*\)\s*=\s*)(?:\(\s*\w+\s*\)\s*)?({ID})"), &statement) {
            let at = staged.iter().position(|x| x.0 == g(&statement, &m, 2))?;
            let (word, load) = staged.remove(at);
            statement = [g(&statement, &m, 1), &load].concat();
            scratch.push(word);
        }
        if let Some((d, s, offset, width)) = moved(&statement).filter(|x| x.3 % 4 == 0) {
            if !steps.is_empty() || ends.get_or_insert((d.clone(), s.clone())) != &(d, s) { return None; }
            words.extend((0..width / 4).map(|k| offset + 4 * k));
        } else {
            let m = full(&format!(r"({ID})\s*\+=\s*({NUM})"), &statement)?;
            steps.push((g(&statement, &m, 1).to_vec(), num(g(&statement, &m, 2)).ok()?));
        }
    }
    if !staged.is_empty() { return None; }
    let (dst, src) = ends?;
    let step = |name: &Text| steps.iter().find(|s| s.0 == *name).map(|s| s.1);
    // (4 is the same step counted in the words of an `M2C_UNK *`)
    if words != [0, 4, 8, 12] || steps.len() != 2 || ![&dst, &src].iter().all(|n| matches!(step(n), Some(4 | 16))) { return None; }
    if left != &src[..] && left != &dst[..] { return None; }
    let scale = 16 / step(&left.to_vec())?;
    let mut bound = strip(right).to_vec();
    // the end in a local, which may itself be a copy of another local's value at that point (`e = d;` after `d = b + K;`)
    let mut seen = at;
    for _ in 0..3 {
        if full(ID, &bound).is_none() { break; }
        let (value, from, _) = set_before(clean, opening, seen, &bound)?;
        (bound, seen) = (value, from);
    }
    let m = full(&sum(), &bound)?;
    let mut length = signed(&bound, &m)?;
    // an end written `BASE + K` with the source cursor set to `BASE + C` is `K - C` bytes away, not `K`; both may be
    // written back from the destination (`s = d - 0x48; e = d - 8;`)
    if let Some((init, ..)) = set_before(clean, opening, at, &src) {
        if let Some(from) = full(&sum(), &init) {
            if plain(g(&init, &from, 1)) == plain(g(&bound, &m, 1)) {
                length -= signed(&init, &from)?;
            }
        }
    }
    let bytes = length * scale;
    (bytes >= 16 && bytes % 16 == 0).then_some(Loop { dst, src, bytes, stop, scratch })
}

/// Whether `statement` only steps a scalar local of the function that the copy does not use and nothing takes the address of.
fn local_step(clean: &[char], opening: usize, end: usize, statement: &[char], found: &Loop) -> bool {
    let Some(m) = full(&format!(r"({ID})\s*[+-]=\s*{NUM}"), statement) else { return false };
    let name = g(statement, &m, 1);
    if name == &found.dst[..] || name == &found.src[..] || found.scratch.iter().any(|x| x == name) { return false; }
    let named = txt(&escape(name));
    let body = &clean[opening..end];
    re_m(&format!(r"^[ \t]*(?:M2C_UNK(?:8|16|32)?|[su](?:8|16|32)|int)[ \t]+{named}[ \t]*;")).search(body, 0).is_some()
        && re(&format!(r"(?&)\s*{named}\b")).search(body, 0).is_none()
}

/// The block move at `at`: both arms of an alignment test or the one loop, and the words after it.
fn loose_copy(clean: &[char], opening: usize, at: usize, end: usize) -> Option<Copy> {
    let skip = |i: usize| (i..end).find(|&k| !clean[k].is_whitespace()).unwrap_or(end);
    let mut after: Text = vec![];
    let (found, mut stop, tested) = if let Some(head) = re(r"if\s*\(").match_at(&clean[at..end], 0) {
        let paren = past(clean, at + head[1]? - 1, '(', ')')?;
        let test = &clean[at + head[1]?..paren - 1];
        if !test.contains(&'|') || re(r"\)\s*&\s*3\s*\Z").search(test, 0).is_none() { return None; }
        let open = skip(paren);
        if clean.get(open) != Some(&'{') { return None; }
        let close = past(clean, open, '{', '}')?;
        let other = re(r"\s*else\s*\{").match_at(&clean[close..end], 0)?;
        let second = close + other[1]?;
        let shut = past(clean, second - 1, '{', '}')?;
        let mut a = loose_loop(clean, opening, skip(open + 1), close)?;
        let b = loose_loop(clean, opening, skip(second), shut)?;
        if (&a.dst, &a.src, a.bytes) != (&b.dst, &b.src, b.bytes) { return None; }
        a.scratch.extend(b.scratch);
        // what an arm does after its loop: the same in both, or in one of them a jump to where the other's is
        let tails = [strip(&clean[a.stop..close - 1]).to_vec(), strip(&clean[b.stop..shut - 1]).to_vec()];
        after = if tails[0] == tails[1] {
            tails[0].clone()
        } else {
            let jump = tails.iter().position(|x| full(&format!(r"goto\s+{ID}\s*;"), x).is_some())?;
            if !lands_on(clean, shut, end, &tails[jump], &tails[1 - jump]) { return None; }
            tails[jump].clone()
        };
        (a, shut, true)
    } else {
        let a = loose_loop(clean, opening, at, end)?;
        let stop = a.stop;
        (a, stop, false)
    };
    let mut size = found.bytes;
    // a local's own step that m2c left between the loop and its tail words moves past them
    let (mut carry, mut waiting, mut read): (Vec<Text>, Option<Text>, usize) = (vec![], None, stop);
    while after.is_empty() {
        let from = skip(read);
        let Some(semi) = clean[from..end].iter().position(|&c| c == ';').map(|n| from + n) else { break };
        let statement = cursor_word(strip(&clean[from..semi]), &clean[opening..end], &found.dst, &found.src)
            .unwrap_or_else(|| normal(strip(&clean[from..semi])));
        let Some((d, s, offset, width)) = moved(&statement) else {
            if waiting.is_some() || size != found.bytes || !local_step(clean, opening, end, &statement, &found) { break; }
            waiting = Some([&statement[..], &[';']].concat());
            read = semi + 1;
            continue;
        };
        if d != found.dst || s != found.src || offset != size - found.bytes || size - found.bytes + width > 15 { break; }
        size += width;
        read = semi + 1;
        stop = read;
        carry.extend(waiting.take());
    }
    if !tested && size % 4 != 0 { return None; }
    // the cursors' and the bound's own statements, right before the copy, go into it
    let mut start = at;
    let (mut dinit, mut sinit) = (None, None);
    loop {
        let Some(before) = clean[opening + 1..start].iter().rposition(|c| !c.is_whitespace()).map(|n| opening + 2 + n) else { break };
        if clean[before - 1] != ';' { break; }
        let from = clean[opening + 1..before - 1].iter().rposition(|c| matches!(c, ';' | '{' | '}')).map_or(opening + 1, |n| opening + 2 + n);
        let from = skip(from);
        let Some(m) = full(&format!(r"({ID})\s*=(?!=)\s*([\s\S]*);"), &clean[from..before]) else { break };
        let (name, value) = (g(&clean[from..before], &m, 1), strip(g(&clean[from..before], &m, 2)).to_vec());
        let reads = |x: &[char]| [&found.dst, &found.src].iter().any(|n| re(&format!(r"\b{}\b", txt(&escape(n)))).search(x, 0).is_some());
        if name == &found.dst[..] && dinit.is_none() && !reads(&value) {
            dinit = Some(value);
        } else if name == &found.src[..] && sinit.is_none() && !reads(&value) {
            sinit = Some(value);
        } else if !(reads(&value) && full(&format!(r"\(*[^;]*?\+\s*{NUM}\s*\)*"), &value).is_some()) {
            break;
        }
        start = from;
        if dinit.is_some() && sinit.is_some() { break; }
    }
    Some(Copy { start, stop, dst: found.dst, src: found.src, dinit, sinit, size, tested, after, carry, scratch: found.scratch })
}

/// Whether `jump` (`goto L;`) reaches the same statements as `tail`, which stands in the arm of an `if` that ends at `from`:
/// `L` is in that `if`'s `else`, with `tail` and nothing more after it.
fn lands_on(clean: &[char], from: usize, end: usize, jump: &[char], tail: &[char]) -> bool {
    let plain = |x: &[char]| -> Text { x.iter().copied().filter(|c| !c.is_whitespace()).collect() };
    let label = strip(&jump[4..jump.len() - 1]);
    let Some(other) = re(r"\s*\}\s*else\s*\{").match_at(&clean[from..end], 0) else { return false };
    let open = from + other[1].unwrap();
    let Some(close) = past(clean, open - 1, '{', '}') else { return false };
    let at = re(&format!(r"(?<![\w?]){}\s*:(?!:)", txt(&escape(label)))).search(&clean[open..close], 0);
    at.is_some_and(|m| plain(&clean[open + m[1].unwrap()..close - 1]) == plain(tail))
}

/// Whether nothing needs the end a cursor was stepped to: after the copy it is assigned before it is read, or m2c passes it on
/// as a later argument (the registers the copy left behind, which the callee does not take).
fn left_behind(clean: &[char], from: usize, end: usize, name: &[char]) -> bool {
    for m in re(&format!(r"(?<![\w.>]){}\b", txt(&escape(name)))).find_all(&clean[from..end]) {
        let (a, b) = (from + m[0].unwrap(), from + m[1].unwrap());
        if re(r"\s*=(?!=)").match_at(&clean[b..end], 0).is_some() { return true; }
        if re(r",\s*(?:\(\s*[\w ]+\**\s*\)\s*)?\Z").search(&clean[from..a], 0).is_none() || re(r"\s*[,)]").match_at(&clean[b..end], 0).is_none() { return false; }
    }
    true
}

/// Where the `if` at `at`, its `else` with it, ends.
fn if_end(clean: &[char], at: usize, end: usize) -> Option<usize> {
    let open = at + clean[at..end].iter().position(|&c| c == '{')?;
    let close = past(clean, open, '{', '}')?;
    match re(r"\s*else\s*\{").match_at(&clean[close..end], 0) {
        Some(m) => past(clean, close + m[1]? - 1, '{', '}'),
        None => Some(close),
    }
}

/// The loose spellings (#1797950373, #1797982701, #1797977387, #1797983819 of the request list): untyped words, a cursor
/// stepped in elements, no alignment test, a tail in each arm, fences a search left, a destination m2c gave one byte.
fn loose(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| span.0 + p)?;
    let end = c_close(&clean, opening as isize, &cs("{"), &cs("}")).filter(|&e| e > 0)? as usize;
    let mut copies: Vec<Copy> = vec![];
    let mut done = opening;
    let mut starts: Vec<usize> = re(&format!(r"\bif\s*\(|\bdo\s*\{{|\b{ID}\s*:\s*\{{")).find_all(&clean[opening..end]).iter().filter_map(|m| m[0]).collect();
    // m2c's own labels, each on a line of its own
    starts.extend(re_m(&format!(r"^[ \t]*({ID})[ \t]*:[ \t]*$")).find_all(&clean[opening..end]).iter().filter_map(|m| m[2]));
    starts.sort();
    for at in starts {
        let at = opening + at;
        if at < done { continue; }
        let left = |c: &Copy| [&c.dst, &c.src].into_iter().chain(&c.scratch).all(|n| left_behind(&clean, c.stop, end, n));
        if let Some(found) = loose_copy(&clean, opening, at, end).filter(left) {
            done = found.stop;
            copies.push(found);
        } else if re(r"if\s*\([^{};]*\|[^{};]*\)\s*&\s*3\s*\)\s*\{").match_at(&clean[at..end], 0).is_some() {
            // a block move this cannot read whole: its loops are not two copies
            done = if_end(&clean, at, end).unwrap_or(end);
        }
    }
    if copies.is_empty() { return None; }
    let mut result: Vec<(Text, Text)> = vec![];
    for keep in [false, true] {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut types: Vec<String> = vec![];
        for c in &copies {
            let record = format!("__repair_block{:X}{}", c.size, if c.tested { "" } else { "w" });
            let member = if c.tested { format!("u8 data[0x{:X}]", c.size) } else { format!("s32 data[0x{:X}]", c.size / 4) };
            let typedef = format!("typedef struct {{ {member}; }} {record};\n");
            if !has(source, &typedef) && !types.contains(&typedef) { types.push(typedef); }
            // a cursor named again after the copy keeps its own statement
            let gone = |n: &Text| {
                let hits = re(&format!(r"\b{}\b", txt(&escape(n)))).find_all(&clean[opening..end]);
                hits.iter().filter(|h| !(c.start..c.stop).contains(&(opening + h[0].unwrap()))).count() <= 1
            };
            let own = |n: &Text, init: &Option<Text>| if keep || !gone(n) { None } else { init.clone() };
            let (d, s) = (own(&c.dst, &c.dinit), own(&c.src, &c.sinit));
            let line = source[..c.start].iter().rposition(|&x| x == '\n').map_or(0, |n| n + 1);
            let indent: Text = source[line..c.start].iter().copied().take_while(|x| x.is_whitespace()).collect();
            let mut lines: Vec<String> = vec![];
            for (n, init, used) in [(&c.dst, &c.dinit, &d), (&c.src, &c.sinit, &s)] {
                if let (Some(value), None) = (init, used) { lines.push(format!("{} = {};", txt(n), txt(value))); }
            }
            let mut to = d.as_ref().map_or(txt(&c.dst), |x| format!("({})", txt(x)));
            // a frame local of one scalar's size is the record itself
            let local = c.dinit.as_ref().and_then(|x| full(&format!(r"\(?\s*(?:\(\s*\w+\s*\*\)\s*)?&\s*({ID})\s*\)?"), x).map(|m| g(x, &m, 1).to_vec()));
            if let Some(local) = &local {
                let named = txt(&escape(local));
                let decl = re_m(&format!(r"^[ \t]*((?:M2C_UNK(?:8|16|32)?|[su](?:8|16|32)|char|int))[ \t]+{named}[ \t]*;")).search(&clean[opening..end], 0);
                if let Some(m) = decl {
                    let taken = re(&format!(r"(?&)\s*{named}\b")).find_all(&clean[opening..end]);
                    let named_at = re(&format!(r"\b{named}\b")).find_all(&clean[opening..end]);
                    if named_at.len() != taken.len() + 1 { return None; }
                    let own = txt(g(&clean[opening..end], &m, 1));
                    edits.push((opening + m[2]?, opening + m[3]?, cs(&record)));
                    for x in &taken {
                        let (a, b) = (opening + x[0]?, opening + x[1]?);
                        if !(c.start..c.stop).contains(&a) { edits.push((a, b, cs(&format!("({own} *) &{}", txt(local))))); }
                    }
                    if d.is_some() { to = format!("(&{})", txt(local)); }
                }
            }
            lines.push(format!("*({record} *){to} = *({record} *){};", s.as_ref().map_or(txt(&c.src), |x| format!("({})", txt(x)))));
            lines.extend(c.carry.iter().map(|x| txt(x)));
            if !c.after.is_empty() { lines.push(txt(&c.after)); }
            edits.push((c.start, c.stop, cs(&lines.join(&format!("\n{}", txt(&indent))))));
        }
        edits.sort_by_key(|e| e.0);
        if edits.windows(2).any(|e| e[0].1 > e[1].0) { continue; }
        let mut text = super::integer_repair_support::edit(source, &edits);
        let at = source[..span.0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        text.splice(at..at, cs(&types.concat()));
        if result.iter().all(|r| r.1 != text) { result.push((cs(FAMILY), text)); }
    }
    Some(result)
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
    if out.is_empty() { out = loose(source, name).unwrap_or_default(); }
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

#[cfg(test)]
mod loose_tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &['f']).unwrap().into_iter().map(|(_, t)| txt(&t)).collect()
    }

    const WORDS: &str = "M2C_FIELD(d, s32 *, 0) = (s32) M2C_FIELD(s, const s32 *, 0);\n M2C_FIELD(d, s32 *, 4) = (s32) M2C_FIELD(s, const s32 *, 4);\n M2C_FIELD(d, s32 *, 8) = (s32) M2C_FIELD(s, const s32 *, 8);\n M2C_FIELD(d, s32 *, 0xC) = (s32) M2C_FIELD(s, const s32 *, 0xC);\n";

    fn unaligned() -> String {
        WORDS.replace("(s32) M2C_FIELD(s, const s32 *, ", "M2C_UNALIGNED32(M2C_FIELD(s, M2C_UNK *, ").replace(");", "));").replace("(d, s32", "(d, M2C_UNK")
    }

    #[test]
    fn a_word_loop_without_an_alignment_test_is_a_word_record() {
        let source = format!("void f(void) {{\n    void *s;\n    void *d;\n    void *e;\n    s = gA;\n    d = i * 0x5DC + gB;\n    e = s + 0x20;\n    loop_0: {{\n {WORDS} {{ s += 0x10; }}\n {{ d += 0x10; }}\n }} if (s != e) {{ goto loop_0; }}\n    M2C_FIELD(d, s32 *, 0) = (s32) M2C_FIELD(s, const s32 *, 0);\n    M2C_FIELD(d, s32 *, 4) = (s32) M2C_FIELD(s, const s32 *, 4);\n    g(1, d);\n}}\n");
        let out = children(&source);
        assert!(out[0].starts_with("typedef struct { s32 data[0xA]; } __repair_block28w;\nvoid f(void) {"), "{}", out[0]);
        assert!(out[0].contains("    d = i * 0x5DC + gB;\n    *(__repair_block28w *)d = *(__repair_block28w *)(gA);\n    g(1, d);\n"), "{}", out[0]);
        assert!(out[1].contains("    s = gA;\n    *(__repair_block28w *)d = *(__repair_block28w *)s;\n"), "{}", out[1]);
        assert!(children(&source.replace("M2C_FIELD(s, const s32 *, 8)", "M2C_FIELD(s, const s32 *, 0xC)")).is_empty());
        assert!(children(&source.replace("g(1, d)", "return d")).is_empty(), "the stepped cursor is read");
    }

    #[test]
    fn a_tail_word_through_the_cursors_themselves() {
        let source = format!("void f(void) {{\n    s32 *d;\n    s32 *s;\n    d = g();\n    if (d != 0) {{\n    s = &gS;\n    h();\n    do {{\n {WORDS} s += 0x10;\n d += 0x10;\n }} while (s != (&gS + 0x40));\n    *d = *s;\n    }}\n}}\n");
        let out = children(&source);
        assert!(out[0].starts_with("typedef struct { s32 data[0x11]; } __repair_block44w;\n"), "{}", out[0]);
        assert!(out[0].contains("*(__repair_block44w *)d = *(__repair_block44w *)s;\n    }"), "{}", out[0]);
        let cast = source.replace("*d = *s;", "*(s32 *)d = *(s32 *)s;");
        assert!(children(&cast)[0].contains("__repair_block44w"));
        // a byte pointer's `*d = *s` is one byte, not the tail word
        assert!(children(&source.replace("s32 *d;", "u8 *d;")).iter().all(|c| !c.contains("__repair_block44w")));
    }

    #[test]
    fn a_tested_copy_with_untyped_words_and_its_arms_tails() {
        let source = format!("void f(void) {{\n    M2C_UNK *d;\n    s32 s;\n    s32 e;\n    if (k) {{\n    s = h();\n    d = &gBlock;\n    e = s + 0x200;\n    if ((s | (s32) &gBlock) & 3) {{\n do {{\n {} s += 0x10;\n d += 4;\n }} while (s != e);\n x = 0;\n }} else {{\n do {{\n {WORDS} s += 0x10;\n d += 0x10;\n }} while (s != e);\n goto out;\n }}\n }} else {{\nout:\n x = 0;\n }}\n}}\n", unaligned());
        let out = children(&source);
        assert!(out[0].contains("typedef struct { u8 data[0x200]; } __repair_block200;") && out[0].contains("    *(__repair_block200 *)(&gBlock) = *(__repair_block200 *)(h());\n    goto out;\n }"), "{}", out[0]);
        assert!(children(&source.replace("goto out;", "x = 1;")).is_empty(), "the arms end differently");
        assert!(children(&source.replace("out:\n x = 0;", "out:\n x = 2;")).is_empty(), "the jump lands on something else");
    }

    #[test]
    fn a_word_staged_through_a_scratch_local_is_part_of_the_copy() {
        let arm = |text: String| text.replacen("M2C_FIELD(d, ", "w = M2C_FIELD(s, s32 *, 0xC);\n M2C_FIELD(d, ", 1);
        let last = |text: String| { let at = text.find("(d, s32 *, 0xC) = ").or_else(|| text.find("(d, M2C_UNK *, 0xC) = ")).unwrap(); let eq = at + text[at..].find("= ").unwrap(); format!("{}= w;\n", &text[..eq]) };
        let source = format!("void f(void) {{\n    s32 w;\n    s32 *d;\n    s32 *s;\n    d = &gD;\n    s = &gS;\n    if (((s32) d | (s32) s) & 3) {{\n do {{\n {} s += 0x10;\n d += 0x10;\n }} while (s != (&gS + 0x40));\n }} else {{\n do {{\n {} s += 0x10;\n d += 0x10;\n }} while (s != (&gS + 0x40));\n }}\n    g(1, w, (void *) s, d);\n}}\n", last(arm(unaligned())), last(arm(WORDS.into())));
        assert!(children(&source)[0].contains("    *(__repair_block40 *)d = *(__repair_block40 *)s;\n    g(1, w, (void *) s, d);\n"), "{:?}", children(&source));
        assert!(children(&source.replace("g(1, w, (void *) s, d)", "g(w)")).is_empty(), "the scratch word is read");
    }

    #[test]
    fn an_end_and_a_start_off_one_base_give_their_difference() {
        let source = format!("void f(s32 a) {{\n    s32 s;\n    s32 d;\n    s32 e;\n    d = a + 0x96C;\n    s = a + 0x20;\n    e = a + 0x960;\n    do {{\n {WORDS} s += 0x10;\n d += 0x10;\n }} while (s != e);\n    g(1);\n}}\n");
        let out = children(&source);
        assert!(out[0].contains("s32 data[0x250];"), "{:?}", out);
    }

    #[test]
    fn a_frame_local_of_one_byte_becomes_the_record() {
        let source = format!("void f(void) {{\n    u8 sp10;\n    M2C_UNK *s;\n    u8 *d;\n    d = &sp10;\n    s = &gT;\n    if (((s32) d | (s32) &gT) & 3) {{\n do {{\n {} s += 0x10;\n d += 0x10;\n }} while (s != (&gT + 0x40));\n }} else {{\n do {{\n {WORDS} s += 0x10;\n d += 0x10;\n }} while (s != (&gT + 0x40));\n }}\n    M2C_FIELD(d, u8 *, 0) = M2C_UNALIGNED32(M2C_FIELD(s, M2C_UNK *, 0));\n    p = &sp10;\n}}\n", unaligned());
        let out = children(&source);
        assert!(out[0].contains("    __repair_block44 sp10;\n") && out[0].contains("    *(__repair_block44 *)(&sp10) = *(__repair_block44 *)(&gT);\n    p = (u8 *) &sp10;\n"), "{}", out[0]);
    }

    #[test]
    fn a_bare_label_loop_with_its_end_written_back_from_the_destination() {
        let source = format!("void f(void) {{\n    s32 n;\n    s32 e;\n    void *d;\n    void *s;\n    d = (gI * 0x48) + gT;\n    s = d - 0x48;\n    e = d - 8;\n    gA = 1;\nloop_2:\n {WORDS}    s += 0x10;\n    d += 0x10;\n    if (s != e) {{\n        goto loop_2;\n    }}\n    n += 1;\n    M2C_FIELD(d, s32 *, 0) = (s32) M2C_FIELD(s, const s32 *, 0);\n    M2C_FIELD(d, s32 *, 4) = (s32) M2C_FIELD(s, const s32 *, 4);\n    gI += 1;\n}}\n");
        let out = children(&source);
        assert!(out[0].starts_with("typedef struct { s32 data[0x12]; } __repair_block48w;\nvoid f(void) {"), "{}", out[0]);
        assert!(out[0].contains("    gA = 1;\n*(__repair_block48w *)d = *(__repair_block48w *)s;\nn += 1;\n    gI += 1;\n"), "{}", out[0]);
        assert!(children(&source.replace("    n += 1;\n", "    gN += 1;\n")).is_empty(), "a global's step stays where it is");
        assert!(children(&source.replace("e = d - 8;", "e = gT - 8;")).is_empty(), "the end is off another base");
    }

    #[test]
    fn written_out_fields_staged_words_and_a_word_record_tail() {
        let load = |w: &str, k: &str| format!("    {w} = ( s32 ) ( * ( s32 * ) ( ( s8 * ) s + {k} ) ) ;\n");
        let store = |w: &str, k: &str| format!("    ( * ( s32 * ) ( ( s8 * ) d + {k} ) ) = {w} ;\n");
        let body = [load("w0", "0"), load("w2", "8"), load("w1", "4"), load("w3", "0xC"), store("w0", "0"), store("w1", "4"), store("w2", "8"), store("w3", "0xC")].concat();
        let source = format!("typedef struct {{\ns32 w [ 2 ] ;\n}}\n__repair_words2 ;\nvoid f ( void * a ) {{\n    s32 w0 ;\n    s32 w1 ;\n    s32 w2 ;\n    s32 w3 ;\n    void * e ;\n    void * s ;\n    void * d ;\n    do {{\n    s = a ;\n    }}\n    while ( 0 ) ;\n    do {{\n    e = s + 0x30 ;\n    }}\n    while ( 0 ) ;\n    gA = 1 ;\n    d = gT ;\n    rows : {{\n{body}    do {{\n    s += 0x10 ;\n    }}\n    while ( 0 ) ;\n    d += 0x10 ;\n    }}\n    if ( s != e ) goto rows ;\n    ( * ( __repair_words2 * ) ( ( s8 * ) d + 0x0 ) ) = * ( __repair_words2 * ) ( ( s8 * ) s + 0x0 ) ;\n    gA += 1 ;\n}}\n");
        let out = children(&source);
        assert!(out[0].contains("typedef struct { s32 data[0xE]; } __repair_block38w;\nvoid f ( void * a ) {"), "{}", out[0]);
        assert!(out[0].contains("    gA = 1 ;\n    *(__repair_block38w *)(gT) = *(__repair_block38w *)s;\n    gA += 1 ;\n"), "{}", out[0]);
        assert!(children(&source.replace("s8 * ) s + 8", "s8 * ) s + 4")).is_empty(), "a word is moved twice");
    }

    #[test]
    fn memcpy_pieces_a_word_record_view_and_an_end_copied_from_a_local() {
        let first = "    b = gB;\n    d = b + 0x368;\n    s = b + 0x338;\n    e = d;\n    gA = 0;\n    loop_0: {\n        s32 t0;\n        w = M2C_FIELD(s, s32 *, 0);\n        t0 = M2C_FIELD(s, s32 *, 4);\n        M2C_FIELD(d, s32 *, 0) = w;\n        M2C_FIELD(d, s32 *, 4) = t0;\n        M2C_FIELD(d, s32 *, 8) = M2C_FIELD(s, s32 *, 8);\n        do { M2C_FIELD(d, s32 *, 0xC) = M2C_FIELD(s, s32 *, 0xC); s += 0x10; } while (0);\n        do { d += 0x10; } while (0);\n    } if (s != e) { goto loop_0; }\n";
        let piece = |k: &str| format!("            __builtin_memcpy((char *) ((char *) (q) + {k}), (char *) ((char *) (p) + {k}), 4);\n");
        let second = format!("    q = gB + 0x1C;\n    p = gS + 0x2E;\n    h = gS + 0x2EE;\n    if (((s32) p | (s32) q) & 3) {{\n        loop_1: {{\n            w = M2C_UNALIGNED32(M2C_FIELD(p, s32 *, 0));\n            M2C_FIELD(q, s32 *, 0) = w;\n{}{}{}            do {{ p += 0x10; }} while (0);\n            do {{ q += 0x10; }} while (0);\n        }} if (p != h) {{ goto loop_1; }}\n    }} else {{\n        do {{\n            M2C_FIELD(q, __repair_words4 *, 0x0) = *(__repair_words4 *) ((s8 *) p + 0x0);\n            do {{ p += 0x10; }} while (0);\n            do {{ q += 0x10; }} while (0);\n        }} while (p != h);\n    }}\n", piece("4"), piece("8"), piece("0xC"));
        let source = format!("typedef struct {{ s32 w[4]; }} __repair_words4;\nvoid f(void) {{\n    s32 w;\n    void *b;\n    void *d;\n    void *s;\n    void *e;\n    void *q;\n    void *p;\n    void *h;\n{first}{second}    gA = 1;\n}}\n");
        let out = children(&source);
        assert!(out[0].contains("typedef struct { s32 data[0xC]; } __repair_block30w;\ntypedef struct { u8 data[0x2C0]; } __repair_block2C0;\nvoid f(void) {"), "{}", out[0]);
        assert!(out[0].contains("    gA = 0;\n    *(__repair_block30w *)d = *(__repair_block30w *)s;\n"), "{}", out[0]);
        assert!(out[0].contains("    h = gS + 0x2EE;\n    *(__repair_block2C0 *)q = *(__repair_block2C0 *)p;\n    gA = 1;\n"), "{}", out[0]);
        assert!(children(&source.replace("(char *) (p) + 8), 4)", "(char *) (p) + 8), 2)")).len() < 2 || !children(&source.replace("(char *) (p) + 8), 4)", "(char *) (p) + 8), 2)"))[0].contains("__repair_block2C0"), "half a word is no word of the copy");
    }
}
