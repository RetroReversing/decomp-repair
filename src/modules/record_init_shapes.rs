//! record_init_shapes.py: three shapes of a record-initialising loop that GCC 2.7.2 (KMC) schedules differently from
//! m2c's spelling. Public Python-named functions: `counter_stride_inline`, `call_window_global_local`,
//! `staged_float_constant` and `variants(source, name, arch='mips', asm='')`. The typed `_scan.statements_record_init`
//! kernel answers as the pure Python `_statements` loop does, so the loop is ported. `Err(())` is "keep the Python"
//! (an `int()` that does not fit an `i128`, or an `IndexError` Python would raise).
use super::cs;
use super::csource::{blank, find, sub};
use super::escape;
use super::pattern_repairs::{close, finditer, group, py_int, re, slice, slice_from, span};
use super::rx;
use crate::pyre::IGNORECASE;
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][\da-fA-F]+|[1-9]\d*|0)";
const KEYWORDS: [&str; 8] = ["if", "while", "for", "switch", "return", "sizeof", "else", "do"];
const COUNTER_STRIDE: &str = "counter_stride_inline";
const CALL_WINDOW: &str = "call_window_global_local";
const STAGED_FLOAT: &str = "staged_float_constant";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn t_of(s: &str) -> Text {
    s.chars().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn has(pattern: &str, t: &[char]) -> bool {
    re(pattern).search(t, 0).is_some()
}
fn count(pattern: &str, t: &[char]) -> usize {
    re(pattern).find_all(t).len()
}
fn contains(t: &[char], needle: &str) -> bool {
    super::pattern_repairs::contains(t, needle)
}
/// `int(text, 0)` for NUM.
fn int0(t: &[char]) -> R<i128> {
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(&t[2..], 16).ok_or(());
    }
    py_int(t, 10).ok_or(())
}
fn concat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_function(source, name)`: `(clean, opening, end)`.
fn function(source: &[char], name: &[char]) -> Option<(Text, usize, usize)> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = slice(&clean, sp.0, sp.1).iter().position(|c| *c == '{').map(|p| p + sp.0)?;
    let end = close(&clean, opening, '{', '}')?;
    Some((clean, opening, end))
}

fn increment(var: &str, step: &str) -> String {
    if step == "1" {
        format!(r"\b{var}\s*(?:\+=\s*{step}|=\s*{var}\s*\+\s*{step}|\+\+)\s*;")
    } else {
        format!(r"\b{var}\s*(?:\+=\s*{step}|=\s*{var}\s*\+\s*{step})\s*;")
    }
}

/// `counter_stride_inline(source, name, arch, asm)`.
pub fn counter_stride_inline(source: &[char], name: &[char], arch: &[char], asm: &[char]) -> R<Vec<(String, Text)>> {
    if arch != t_of("mips") {
        return Ok(vec![]);
    }
    let Some((clean, start, end)) = function(source, name) else { return Ok(vec![]) };
    let lp = re(&format!(r"\bdo\s*\{{([^{{}}]*)\}}\s*while\s*\(\s*({ID})\s*<\s*({NUM})\s*\)\s*;"));
    let target = sub(&re(r"/\*[^\n]*?\*/"), asm, &[]);
    let step_re = re(&format!(r"\b({ID})\s*(?:\+=\s*|=\s*\1\s*\+\s*)({NUM})\s*;"));
    for hit in finditer(&lp, &clean, start, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let (bs, be) = span(&hit, 1);
        let body = slice(&clean, bs, be);
        let count_v = group(&clean, &hit, 2).to_vec();
        let cnt = st(&count_v);
        for step in step_re.find_all(body) {
            let off_v = group(body, &step, 1).to_vec();
            let off = st(&off_v);
            let stride = int0(group(body, &step, 2))?;
            if off_v == count_v || stride < 2 {
                continue;
            }
            let bound = int0(group(&clean, &hit, 3))?;
            if !(0 < stride * bound && stride * bound <= 0x7fffffff) {
                continue;
            }
            let addiu = rx(&[&cs(&format!(r"\baddiu\s+(\$\w+),\s*\1,\s*(?:{stride}|0[xX]{stride:x})\b"))], IGNORECASE);
            if addiu.search(&target, 0).is_none() {
                continue;
            }
            let tick_pat = increment(&cnt, "1");
            let Some(tick) = re(&tick_pat).search(body, 0) else { continue };
            let (ss, se) = (step[0].unwrap(), step[1].unwrap());
            if tick[0].unwrap() > ss || count(&tick_pat, body) != 1 {
                continue;
            }
            let dirty = format!(r"(?:(?&)\s*{off}\b|\b{off}\s*(?:\+\+|--|(?:[-*/%&|^]|<<|>>)=|=(?!=)))");
            let outside = concat(&[slice(body, 0, ss), slice_from(body, se)]);
            if count(&format!(r"\b{off}\s*(?:\+=|=\s*{off}\s*\+)"), body) != 1 || has(&dirty, &outside) {
                continue;
            }
            let word = format!(r"\b{off}\b");
            if has(&word, slice(body, tick[1].unwrap(), ss)) || has(&word, slice_from(body, se)) {
                continue;
            }
            let head = slice(&clean, start, hs);
            let Some(inits) = re(&format!(r"((?:\b{ID}\s*=\s*{NUM}\s*;\s*)+)$")).search(head, 0) else { continue };
            let init_text = group(head, &inits, 1);
            if !(has(&format!(r"\b{cnt}\s*=\s*0\s*;"), init_text) && has(&format!(r"\b{off}\s*=\s*0\s*;"), init_text)) {
                continue;
            }
            let after = slice(&clean, he, end);
            let mut drop: Option<Vec<(usize, usize, Text)>> = None;
            if has(&word, after) {
                let uses: Vec<(usize, usize, Text)> = re(&format!(r"\b({ID})\s*\(\s*{off}\s*\)"))
                    .find_all(after)
                    .iter()
                    .map(|m| (m[0].unwrap(), m[1].unwrap(), group(after, m, 1).to_vec()))
                    .collect();
                if count(&word, after) != uses.len()
                    || uses.is_empty()
                    || uses.iter().any(|u| !has(&format!(r"\b{}\s*\(\s*\)\s*;", st(&u.2)), &clean))
                {
                    continue;
                }
                drop = Some(uses);
            }
            let text = inline(source, (hs, he), (bs, be), body, (ss, se), &off, &cnt, stride, &drop)?;
            return Ok(vec![(COUNTER_STRIDE.to_string(), text)]);
        }
    }
    Ok(vec![])
}

#[allow(clippy::too_many_arguments)]
fn inline(
    source: &[char],
    hit: (usize, usize),
    body_span: (usize, usize),
    body: &[char],
    step: (usize, usize),
    off: &str,
    count_v: &str,
    stride: i128,
    drop: &Option<Vec<(usize, usize, Text)>>,
) -> R<Text> {
    let base = body_span.0;
    let new_body0 = concat(&[slice(body, 0, step.0), slice_from(body, step.1)]);
    let hex = format!("0x{:X}", stride);
    let new_body = sub(&re(&format!(r"\b{off}\b")), &new_body0, &t_of(&format!("({count_v} * {hex})")));
    let mut text = concat(&[slice(source, 0, base), &new_body, slice_from(source, body_span.1)]);
    let shift = new_body.len() as isize - body.len() as isize;
    for u in drop.iter().flatten().rev() {
        let a = (hit.1 as isize + shift + u.0 as isize) as usize;
        let b = (hit.1 as isize + shift + u.1 as isize) as usize;
        text = concat(&[slice(&text, 0, a), &u.2, &t_of("()"), slice_from(&text, b)]);
    }
    let head = slice(&text, 0, hit.0).to_vec();
    let zeros = re(&format!(r"[ \t]*\b{off}\s*=\s*0\s*;[ \t]*\n?")).find_all(&head);
    let zero = zeros.last().ok_or(())?;
    let head2 = concat(&[slice(&head, 0, zero[0].unwrap()), slice_from(&head, zero[1].unwrap())]);
    let whole = concat(&[&head2, slice_from(&text, hit.0)]);
    let decl = re(&format!(r"\n[ \t]*(?:s32|u32|int)\s+{off}\s*;[ \t]*(?=\n)"));
    Ok(match decl.search(&whole, 0) {
        Some(m) => concat(&[slice(&whole, 0, m[0].unwrap()), slice_from(&whole, m[1].unwrap())]),
        None => whole,
    })
}

/// `_statements(clean, start, end)`: `(begin, end)` of each top-level statement; a braced block is one statement.
fn statements(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let tail = re(r"\s*(?:else|while)\b");
    let (mut out, mut begin, mut depth, mut parens, mut pos) = (vec![], None::<usize>, 0i64, 0i64, start);
    while pos < end {
        let ch = clean[pos];
        if begin.is_none() && !py_isspace(ch) {
            begin = Some(pos);
        }
        if ch == '(' {
            parens += 1;
        } else if ch == ')' {
            parens -= 1;
        } else if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 && tail.match_at(slice(clean, pos + 1, end), 0).is_none() {
                out.push((begin.unwrap_or(0), pos + 1));
                begin = None;
            }
        } else if ch == ';' && depth == 0 && parens == 0 {
            out.push((begin.unwrap_or(0), pos + 1));
            begin = None;
        }
        pos += 1;
    }
    out
}

fn has_call(text: &[char]) -> bool {
    re(&format!(r"(?<![\w)\]])\b({ID})\s*\(")).find_all(text).iter().any(|m| !KEYWORDS.iter().any(|k| group(text, m, 1) == t_of(k)))
}

/// `call_window_global_local(source, name)`.
pub fn call_window_global_local(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((clean, start, end)) = function(source, name) else { return vec![] };
    let mut pointers: Vec<(Text, Text)> = vec![];
    let star = re(r"\s*(\*+)$");
    for m in re(&format!(r"\bextern\s+([A-Za-z_][\w \t]*?\*)\s*({ID})\s*;")).find_all(&clean) {
        let ty = group(&clean, &m, 1);
        if contains(ty, "volatile") {
            continue;
        }
        let g = group(&clean, &m, 2).to_vec();
        let stripped = super::csource::strip(ty).to_vec();
        let mut kind: Text = vec![];
        let mut at = 0;
        for s in star.find_all(&stripped) {
            kind.extend_from_slice(&stripped[at..s[0].unwrap()]);
            kind.push(' ');
            kind.extend_from_slice(group(&stripped, &s, 1));
            at = s[1].unwrap();
        }
        kind.extend_from_slice(&stripped[at..]);
        match pointers.iter_mut().find(|(k, _)| *k == g) {
            Some(slot) => slot.1 = kind,
            None => pointers.push((g, kind)),
        }
    }
    if pointers.is_empty() || contains(&clean, "__repair_gptr") {
        return vec![];
    }
    let stmts = statements(&clean, start + 1, end - 1);
    let calls: Vec<usize> = stmts
        .iter()
        .enumerate()
        .filter(|(_, (a, b))| has_call(slice(&clean, *a, *b)) && !slice(&clean, *a, *b).contains(&'{'))
        .map(|(i, _)| i)
        .collect();
    let mut found: Vec<(usize, Text, Text, usize, Vec<(usize, usize)>)> = vec![];
    let mut seconds: Vec<usize> = calls.iter().skip(1).copied().collect();
    seconds.push(stmts.len());
    for (&first, &second) in calls.iter().zip(seconds.iter()) {
        let hi = if second < stmts.len() { second + 1 } else { second };
        let window: Vec<(usize, usize)> = stmts.iter().skip(first + 1).take(hi.saturating_sub(first + 1)).copied().collect();
        if window.is_empty() || window.iter().any(|(a, b)| slice(&clean, *a, *b).contains(&'{')) {
            continue;
        }
        for (g, kind) in &pointers {
            let ge = esc(g);
            let uses: Vec<usize> = window.iter().map(|(a, b)| count(&format!(r"\b{ge}\b"), slice(&clean, *a, *b))).collect();
            if uses.iter().sum::<usize>() < 2 || uses.iter().filter(|n| **n > 0).count() < 2 {
                continue;
            }
            let assigned = re(&format!(r"(?&)\s*{ge}\b|\b{ge}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)"));
            if window.iter().any(|(a, b)| assigned.search(slice(&clean, *a, *b), 0).is_some()) {
                continue;
            }
            found.push((uses.iter().sum(), g.clone(), kind.clone(), first, window.clone()));
        }
    }
    found.sort_by_key(|item| std::cmp::Reverse(item.0));
    let mut result: Vec<(String, Text)> = vec![];
    for (_, g, kind, first, window) in found.into_iter().take(4) {
        let local = format!("__repair_gptr{}", result.len());
        let mut text = source.to_vec();
        let word = re(&format!(r"\b{}\b", esc(&g)));
        for &(a, b) in window.iter().rev() {
            let piece = sub(&word, slice(&text, a, b), &t_of(&local));
            text = concat(&[slice(&text, 0, a), &piece, slice_from(&text, b)]);
        }
        let at = stmts[first].1;
        text = concat(&[slice(&text, 0, at), &t_of(&format!("\n    {local} = {};", st(&g))), slice_from(&text, at)]);
        text = concat(&[slice(&text, 0, start + 1), &t_of(&format!("\n    {}{local};", st(&kind))), slice_from(&text, start + 1)]);
        result.push((CALL_WINDOW.to_string(), text));
    }
    result
}

/// `float(lit.rstrip('f')) == 0.0` for a literal `-?\d+\.\d*f`.
fn zero_literal(lit: &[char]) -> bool {
    lit.iter().all(|c| !c.is_ascii_digit() || *c == '0')
}

/// `staged_float_constant(source, name)`.
pub fn staged_float_constant(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((clean, start, end)) = function(source, name) else { return vec![] };
    if contains(&clean, "__repair_fconst") {
        return vec![];
    }
    let lp = re(r"\bdo\s*\{([^{}]*)\}\s*while\s*\(");
    let store_re = rx(&[&cs(r"(.*?\))\s*=\s*(-?\d+\.\d*f)\s*;$")], crate::pyre::DOTALL);
    let mut result: Vec<(String, Text)> = vec![];
    for hit in finditer(&lp, &clean, start, end) {
        let (bs, be) = span(&hit, 1);
        let stmts = statements(&clean, bs, be);
        for (i, &(a, b)) in stmts.iter().enumerate() {
            let region = slice(&clean, a, b);
            let Some(store) = store_re.match_at(region, 0) else { continue };
            let lhs = group(region, &store, 1).to_vec();
            let lit = group(region, &store, 2).to_vec();
            if zero_literal(&lit) || !lhs.contains(&'*') {
                continue;
            }
            let lit_re = re(&esc(&lit));
            if stmts[..i].iter().any(|&(x, y)| lit_re.search(slice(&clean, x, y), 0).is_some()) {
                continue;
            }
            let assign = re(&format!(r"{ID}\s*=\s*[^=]"));
            let copy = re(&format!(r"{ID}\s*=\s*{ID}\s*;"));
            let later = (i + 1..stmts.len()).find(|&j| {
                let r = slice(&clean, stmts[j].0, stmts[j].1);
                assign.match_at(r, 0).is_some() && copy.match_at(r, 0).is_none()
            });
            let Some(later) = later else { continue };
            let local = format!("__repair_fconst{}", result.len() / 3);
            let (lhs_s, lit_s) = (st(&lhs), st(&lit));
            let moved = format!("{lhs_s} = {local};");
            let staged_here = format!("{local} = {lit_s};");
            let plain = format!("{lhs_s} = {lit_s};");
            let sink_at = stmts[later].1;
            let options = [
                ("stage+sink", staged_here.clone(), moved.clone()),
                ("sink", String::new(), plain),
                ("stage", format!("{staged_here}\n        {moved}"), String::new()),
            ];
            for (label, here, there) in options {
                let add = if there.is_empty() { String::new() } else { format!("\n        {there}") };
                let mut text = concat(&[slice(source, 0, sink_at), &t_of(&add), slice_from(source, sink_at)]);
                text = concat(&[slice(&text, 0, a), &t_of(&here), slice_from(&text, b)]);
                if label != "sink" {
                    text = concat(&[slice(&text, 0, start + 1), &t_of(&format!("\n    f32 {local};")), slice_from(&text, start + 1)]);
                }
                result.push((STAGED_FLOAT.to_string(), text));
            }
            if result.len() >= 12 {
                return result;
            }
        }
    }
    result
}

/// `variants(source, name, arch='mips', asm='')`.
pub fn variants(source: &[char], name: &[char], arch: &[char], asm: &[char]) -> R<Vec<(String, Text)>> {
    let mut out = counter_stride_inline(source, name, arch, asm)?;
    out.extend(call_window_global_local(source, name));
    out.extend(staged_float_constant(source, name));
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let o = |r: R<Vec<(String, Text)>>| match r {
        Err(()) => "ni".to_string(),
        Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
    };
    match name {
        "record_init_shapes.counter_stride_inline" => Some(o(counter_stride_inline(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])))),
        "record_init_shapes.call_window_global_local" => Some(o(Ok(call_window_global_local(&text(a[0]), &text(a[1]))))),
        "record_init_shapes.staged_float_constant" => Some(o(Ok(staged_float_constant(&text(a[0]), &text(a[1]))))),
        "record_init_shapes.variants" => Some(o(variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])))),
        _ => None,
    }
}
