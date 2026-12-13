//! counted_search_break_for.py: m2c's counted search written back as the `for` loop with a `break` it was.
//! `ni`: a number `int(text, 0)` rejects (a leading-zero decimal) or one beyond `u128`.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, int0, strip};
use super::cs;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const ID: &str = r"[A-Za-z_]\w*";

fn g(t: &[char]) -> String { t.iter().collect() }

fn width(kind: &str) -> Option<u128> {
    Some(match kind {
        "char" | "s8" | "u8" => 1,
        "short" | "s16" | "u16" => 2,
        "int" | "long" | "s32" | "u32" | "f32" | "float" => 4,
        "f64" | "double" | "s64" | "u64" => 8,
        _ => return None,
    })
}

fn num(t: &[char]) -> Result<u128, ()> { int0(t)?.ok_or(()) }

/// `_braced(clean, at)`: (inside start, end past the brace).
fn braced(clean: &[char], at: usize) -> Option<(usize, usize)> {
    let b = re(r"\s*\{").match_at(clean, at)?;
    let end = close(clean, b[1].unwrap() - 1, '{', '}')?;
    if end == 0 { return None; }
    Some((b[1].unwrap(), end))
}

struct Loop {
    label: usize,
    test: (usize, usize),
    found: (usize, usize),
    end: usize,
    counter: Text,
    steps: Vec<(Text, u128)>,
    bound: Text,
}

fn loops(clean: &[char], opening: usize, end: usize) -> Result<Vec<Loop>, ()> {
    let mut out = vec![];
    let head_re = re(&format!(r"(?<![\w.>?:])({ID})\s*:(?!:)\s*if\s*\("));
    let step_re = re(&format!(
        r"\s*(?:({ID})\s*(?:\+=\s*(0[xX][0-9a-fA-F]+|\d+)[uU]?|(\+\+))|({ID})\s*=\s*\4\s*\+\s*(0[xX][0-9a-fA-F]+|\d+)[uU]?)\s*;"));
    let again_re = re(&format!(
        r"\s*if\s*\(\s*({ID})\s*(<|!=)\s*(0[xX][0-9a-fA-F]+|\d+)([uU]?)\s*\)\s*(\{{\s*)?goto\s+({ID})\s*;"));
    let else_re = re(r"\s*else\b");
    let brace_close = re(r"\s*\}");
    let jumps = re(r"\b(?:goto|break|continue|for|while|do|switch|case)\b");
    for head in finditer(&head_re, clean, opening, end) {
        let label = group(clean, &head, 1).to_vec();
        let ls = g(&label);
        if finditer(&re(&format!(r"\bgoto\s+{ls}\s*;")), clean, 0, clean.len()).len() != 1 { continue; }
        let paren = head[1].unwrap() - 1;
        let stop = close(clean, paren, '(', ')');
        let found = match stop { Some(s) if s != 0 => braced(clean, s), _ => None };
        let Some(found) = found else { continue };
        let Some(other) = else_re.match_at(clean, found.1) else { continue };
        let Some(rest) = braced(clean, other[1].unwrap()) else { continue };
        let (mut at, mut steps) = (rest.0, Vec::<(Text, u128)>::new());
        while let Some(step) = step_re.match_at(clean, at) {
            let (name, n) = if step[2].is_some() {
                (group(clean, &step, 1).to_vec(), if step[6].is_some() { 1 } else { num(group(clean, &step, 2))? })
            } else {
                (group(clean, &step, 4).to_vec(), num(group(clean, &step, 5))?)
            };
            let n = if step[6].is_some() { 1 } else { n };
            steps.push((name, n));
            at = step[1].unwrap();
        }
        let Some(again) = again_re.match_at(clean, at) else { continue };
        if group(clean, &again, 6) != &label[..] { continue; }
        let mut tail = again[1].unwrap();
        if again[10].is_some() {
            let Some(b) = brace_close.match_at(clean, tail) else { continue };
            tail = b[1].unwrap();
        }
        let counter = group(clean, &again, 1).to_vec();
        let bound = num(group(clean, &again, 3))?;
        let names: Vec<&Text> = steps.iter().map(|(n, _)| n).collect();
        let mut uniq = names.clone();
        uniq.sort();
        uniq.dedup();
        let last = steps.iter().rev().find(|(n, _)| *n == counter).map(|(_, v)| *v);
        let body = slice(clean, found.0, found.1 - 1);
        if !strip(slice(clean, tail, rest.1 - 1)).is_empty() || bound < 1 || uniq.len() != names.len()
            || last != Some(1) || jumps.search(body, 0).is_some() { continue; }
        let mut bt = counter.clone();
        bt.extend(cs(" "));
        bt.extend(group(clean, &again, 2));
        bt.extend(cs(" "));
        bt.extend(group(clean, &again, 3));
        bt.extend(group(clean, &again, 4));
        out.push(Loop { label: head[2].unwrap(), test: (paren + 1, stop.unwrap() - 1), found: (found.0, found.1 - 1),
                        end: rest.1, counter, steps, bound: bt });
    }
    Ok(out)
}

/// `_set_before`: (start, end, value).
fn set_before(clean: &[char], opening: usize, at: usize, name: &[char]) -> Option<(usize, usize, Text)> {
    let n = g(name);
    let region = slice(clean, opening, at);
    let sets = finditer(&re_m(&format!(r"(?m)^[ \t]*{n}\s*=(?!=)\s*([^;{{}}]+);[ \t]*\n")), region, 0, region.len());
    let last = sets.last()?;
    let (start, stop) = (opening + last[0].unwrap(), opening + last[1].unwrap());
    let between = slice(clean, stop, at);
    let mut depth = 0i32;
    for &c in between {
        depth += match c { '{' => 1, '}' => -1, _ => 0 };
        if depth < 0 { return None; }
    }
    if depth != 0 || re(&format!(r"\b{n}\b|\bgoto\b|(?<![\w.>?:]){ID}\s*:(?!:)")).search(between, 0).is_some() { return None; }
    Some((start, stop, strip(group(region, last, 1)).to_vec()))
}

/// `_declared`: (type name, stars).
fn declared(clean: &[char], name: &[char]) -> Option<(Text, usize)> {
    let hit = re_m(&format!(r"(?m)^[ \t]*(?:extern\s+|static\s+)?({ID})\b[ \t]*(\**)[ \t]*{}\s*(?:;|\[)", g(name))).search(clean, 0)?;
    Some((group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).len()))
}

fn indexed(source: &[char], clean: &[char], span: (usize, usize), lp: &Loop, name: &[char], step: u128,
           setting: &(usize, usize, Text)) -> Option<Vec<Edit>> {
    let ns = g(name);
    let (kind, stars) = declared(slice(clean, span.0, span.1), name)?;
    let kind_s = g(&kind);
    let unit: u128 = if stars == 0 { 1 } else if stars > 1 { 4 } else { width(&kind_s)? };
    let base = &setting.2;
    let amp = format!(r"(?&)\s*{ID}(?:\[\w+\])?");
    if fullmatch(&[&cs(&amp)], 0, base).is_none() {
        if fullmatch(&[&cs(ID)], 0, base).is_none()
            || re(&format!(r"\b{}\s*\[", g(base))).search(slice(clean, 0, span.0), 0).is_none() {
            return None;
        }
    }
    let w = unit * step;
    let counter = g(&lp.counter);
    let bs = g(base);
    let mut edits: Vec<Edit> = vec![];
    let cast = re(&format!(r"\*\s*\(\s*({ID})\s*(\**)\s*\*\s*\)\s*{ns}\b(?!\s*[+\-\[.]|\s*->)"));
    let plain = re(&format!(r"(?<![\w)\]])(?<![\w)\]]\s)\*\s*{ns}\b(?!\s*[+\-\[.]|\s*->)"));
    let member = re(&format!(r"\b{ns}\s*->"));
    for (start, stop) in [lp.test, lp.found] {
        for hit in finditer(&cast, clean, start, stop) {
            let cw = if hit[5] != hit[4] { 4 } else { width(&g(group(clean, &hit, 1)))? };
            if cw != w { return None; }
            let kind_read = g(strip(slice(source, hit[2].unwrap(), hit[5].unwrap())));
            edits.push((hit[0].unwrap(), hit[1].unwrap(), cs(&format!("(({kind_read} *) {bs})[{counter}]"))));
        }
        if stars > 0 && step == 1 {
            let element = format!("{kind_s}{}", if stars > 1 { format!(" {}", "*".repeat(stars - 1)) } else { String::new() });
            for hit in finditer(&plain, clean, start, stop) {
                edits.push((hit[0].unwrap(), hit[1].unwrap(), cs(&format!("(({element} *) {bs})[{counter}]"))));
            }
            if stars == 1 {
                for hit in finditer(&member, clean, start, stop) {
                    edits.push((hit[0].unwrap(), hit[1].unwrap(), cs(&format!("(({kind_s} *) {bs})[{counter}]."))));
                }
            }
        }
    }
    let word = re(&format!(r"\b{ns}\b"));
    let mentions = word.find_all(slice(clean, span.0, span.1)).len();
    let stepped = word.find_all(slice(clean, lp.found.1, lp.end)).len();
    if edits.is_empty() || mentions != 2 + stepped + edits.len() { return None; }
    Some(edits)
}

fn rfind_nl(t: &[char], hi: usize) -> isize {
    (0..hi.min(t.len())).rev().find(|&i| t[i] == '\n').map_or(-1, |i| i as isize)
}

fn rewrite(source: &[char], name: &[char], index: bool) -> Result<Option<Text>, ()> {
    let Some(span) = find(source, name) else { return Ok(None) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(None) };
    let (mut edits, mut folded): (Vec<Edit>, usize) = (vec![], 0);
    for lp in loops(&clean, opening, span.1)? {
        let Some(zero) = set_before(&clean, opening, lp.label, &lp.counter) else { continue };
        if !["0", "0U", "0u"].contains(&g(&zero.2).as_str()) { continue; }
        let (mut header, mut body): (Vec<String>, Vec<Edit>) = (vec![], vec![]);
        for (stepped, step) in &lp.steps {
            let setting = if *stepped == lp.counter { None } else { set_before(&clean, opening, lp.label, stepped) };
            let reads = match (&setting, index) {
                (Some(s), true) => indexed(source, &clean, span, &lp, stepped, *step, s),
                _ => None,
            };
            let Some(reads) = reads else {
                header.push(if *step == 1 { format!("{}++", g(stepped)) } else { format!("{} += {step}", g(stepped)) });
                continue;
            };
            folded += 1;
            let s = setting.unwrap();
            edits.push((s.0, s.1, vec![]));
            body.extend(reads);
        }
        if index { edits.push((zero.0, zero.1, vec![])); }
        let first = if index { format!("{} = 0", g(&lp.counter)) } else { String::new() };
        let mut sorted_body = body.clone();
        sorted_body.sort();
        let spliced = |piece: (usize, usize)| -> Text {
            let (mut text, mut at) = (vec![], piece.0);
            for (start, stop, repl) in &sorted_body {
                if piece.0 <= *start && *stop <= piece.1 {
                    text.extend_from_slice(slice(source, at, *start));
                    text.extend_from_slice(repl);
                    at = *stop;
                }
            }
            text.extend_from_slice(slice(source, at, piece.1));
            text
        };
        let line = (rfind_nl(source, lp.label) + 1) as usize;
        let indented = (rfind_nl(source, lp.end - 1) + 1) as usize;
        let indent: String = source[indented.min(source.len())..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
        let found_text = spliced(lp.found);
        let found: Vec<String> = found_text.split(|&c| c == '\n').map(|p| g(strip(p))).filter(|p| !p.is_empty()).collect();
        let mut text = format!("{indent}for ({first}; {}; {}) {{\n{indent}    if ({}) {{\n", g(&lp.bound), header.join(", "),
                               g(strip(&spliced(lp.test))));
        for part in &found { text += &format!("{indent}        {part}\n"); }
        text += &format!("{indent}        break;\n{indent}    }}\n{indent}}}");
        edits.push((line, lp.end, cs(&text)));
    }
    if edits.is_empty() || (index && folded == 0) { return Ok(None); }
    edits.sort();
    let mut source = source.to_vec();
    for (start, stop, repl) in edits.iter().rev() {
        let mut out = slice(&source, 0, *start).to_vec();
        out.extend_from_slice(repl);
        out.extend_from_slice(slice(&source, *stop, usize::MAX));
        source = out;
    }
    Ok(Some(source))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let mut out = vec![];
    for (family, index) in [("counted_search_index_for", true), ("counted_search_cursor_for", false)] {
        if let Some(t) = rewrite(source, name, index).ok()? { out.push((cs(family), t)); }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counted_search_break_for.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
