//! counter_companion_repairs.py: pointers and byte offsets stepped beside a loop counter, written as the counter times the stride.
//! A cursor set afresh after its loop (the next loop reusing the local) is rewritten too; those children also come in a
//! spelling that keeps the local, set from the counter at the head of the body, and one child covers every loop.
//! A `for` loop whose integer offset is set to a literal and stepped once an iteration (in the header or as the body's last
//! statement) gets the offset written as `K + i * S` where it is read (func_801CC990 of an N64 game, 485 -> 0).
//! `ni`: an integer literal `int(text, 0)` rejects (a leading-zero decimal) or one beyond `i128`.
use super::c_scan;
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{fullmatch, int0, strip};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const IDENT: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][\da-fA-F]+|\d+)U?";

fn g(t: &[char]) -> String { t.iter().collect() }
fn rstrip_ws(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && py_isspace(t[b - 1]) { b -= 1; }
    &t[..b]
}
fn rfind_in(t: &[char], ch: char, lo: usize, hi: usize) -> isize {
    let hi = hi.min(t.len());
    (lo..hi).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

/// A step of a loop's tail: (position, name, stride or None for a plain `++`).
type Step = (usize, Text, Option<Text>);

fn step_re() -> String {
    format!(r"(?:({IDENT})\s*\+=\s*({NUM})|({IDENT})\s*=\s*\3\s*\+\s*({NUM}))\s*;")
}
fn count_re() -> String {
    format!(r"(?:({IDENT})\s*(?:\+\+|\+=\s*1U?|=\s*\1\s*\+\s*1U?)|\+\+\s*({IDENT}))\s*;")
}

fn run(body: &[char]) -> Option<(Vec<Step>, usize)> {
    let (sre, cre) = (step_re(), count_re());
    let mut steps: Vec<Step> = vec![];
    let mut end = rstrip_ws(body).len();
    while end > 0 {
        let text = &body[..end];
        if text[text.len() - 1] == '}' {
            let opening = c_scan::enclosing_block(text, text.len() as isize - 1, 0)?;
            if opening < 0 { break; }
            let opening = opening as usize;
            let (inside, stop) = run(&text[opening + 1..text.len() - 1])?;
            if !strip(slice(text, opening + 1, opening + 1 + stop)).is_empty() { break; }
            for (p, n, s) in inside.into_iter().rev() { steps.push((opening + 1 + p, n, s)); }
            end = rstrip_ws(&text[..opening]).len();
            continue;
        }
        let semi = if end >= 1 { rfind_in(text, ';', 0, end - 1) } else { -1 };
        let start = (semi.max(rfind_in(text, '{', 0, text.len())).max(rfind_in(text, '}', 0, text.len())) + 1) as usize;
        let statement = strip(&text[start..]);
        let lead = text[start..].iter().take_while(|&&c| py_isspace(c)).count();
        let (count, step) = (fullmatch(&[&cs(&cre)], 0, statement), fullmatch(&[&cs(&sre)], 0, statement));
        if let Some(c) = count {
            let name = if c[2].is_some() { group(statement, &c, 1) } else { group(statement, &c, 2) };
            steps.push((start + lead, name.to_vec(), None));
        } else if let Some(s) = step {
            let (n, st) = if s[2].is_some() { (group(statement, &s, 1), group(statement, &s, 2)) } else { (group(statement, &s, 3), group(statement, &s, 4)) };
            steps.push((start + lead, n.to_vec(), Some(st.to_vec())));
        } else {
            break;
        }
        end = start;
    }
    steps.reverse();
    Some((steps, end))
}

struct Lp { start: usize, body_open: usize, body_end: usize, cond_open: usize, cond_end: usize }

fn loops(clean: &[char], opening: usize, end: usize) -> Vec<Lp> {
    let region = slice(clean, opening, end);
    let tail_re = re(r"\s*while\s*\(");
    let semi = re(r"\s*;");
    let mut out = vec![];
    for l in finditer(&re(r"\bdo\s*\{"), region, 0, region.len()) {
        let start = opening + l[0].unwrap();
        let body_open = opening + l[1].unwrap() - 1;
        let body_end = close(clean, body_open, '{', '}');
        let tail = match body_end { Some(b) if b != 0 => tail_re.match_at(slice(clean, b, end), 0), _ => None };
        let Some(tail) = tail else { continue };
        let body_end = body_end.unwrap();
        let cond_open = body_end + tail[1].unwrap() - 1;
        let cond_end = close_paren(clean, cond_open);
        if let Some(ce) = cond_end {
            if ce != 0 && semi.match_at(slice(clean, ce, end), 0).is_some() {
                out.push(Lp { start, body_open, body_end, cond_open, cond_end: ce });
            }
        }
    }
    out
}

fn removal(clean: &[char], a: usize, b: usize) -> (usize, usize) {
    let line = (rfind_in(clean, '\n', 0, a) + 1) as usize;
    let alone = strip(&clean[line..a]).is_empty();
    let rest = slice_from(clean, b);
    let tail = re(r"[ \t]*(?:\n|$)").match_at(rest, 0);
    if alone {
        if let Some(t) = tail { return (line, b + t[1].unwrap()); }
        let ws = rest.iter().take_while(|&&c| c == ' ' || c == '\t').count();
        return (a, b + ws);
    }
    let pre = &clean[..a];
    let trailing = pre.iter().rev().take_while(|&&c| c == ' ' || c == '\t').count();
    (a - trailing, b)
}

/// `_int(text)`: `Err` when Python raises or the value does not fit.
fn int_(text: &[char]) -> Result<Option<i128>, ()> {
    let t = strip(text);
    let Some(m) = fullmatch(&[&cs(&format!(r"(-?)\s*({NUM})"))], 0, t) else { return Ok(None) };
    let mut digits = group(t, &m, 2).to_vec();
    while matches!(digits.last(), Some('u' | 'U')) { digits.pop(); }
    let v = int0(&digits)?.ok_or(())?;
    if v > i128::MAX as u128 { return Err(()); }
    let v = v as i128;
    Ok(Some(if m[2] != m[3] { -v } else { v }))
}

fn value(base: &[char], stride: &[char], counter: &[char], pointer: &[char], first: i128) -> Result<Text, ()> {
    let (c, st, b, ptr) = (g(counter), g(stride), g(base), g(pointer));
    let mut scaled = if first != 0 { format!("({c} {} {}) * {st}", if first > 0 { "-" } else { "+" }, first.abs()) } else { format!("{c} * {st}") };
    let mut base_s = b.clone();
    let start = int_(base)?;
    if first != 0 {
        if let Some(sv) = start {
            let mut d = stride.to_vec();
            while matches!(d.last(), Some('u' | 'U')) { d.pop(); }
            let n = int0(&d)?.ok_or(())?;
            if n > i128::MAX as u128 { return Err(()); }
            if first.checked_mul(n as i128) == Some(sv) {
                scaled = format!("{c} * {st}");
                base_s = "0".into();
            }
        }
    }
    Ok(cs(&if !ptr.is_empty() { format!("(({ptr} *) ({base_s}) + {scaled})") }
          else if base_s == "0" || base_s == "0U" { format!("({scaled})") } else { format!("({base_s} + {scaled})") }))
}

#[derive(Clone)]
struct Init { start: usize, end: usize, name: Text, value: Text }

fn init_of(clean: &[char], m: &[Option<usize>]) -> Init {
    Init { start: m[0].unwrap(), end: m[1].unwrap(), name: group(clean, m, 1).to_vec(), value: group(clean, m, 2).to_vec() }
}

fn fixed_base(clean: &[char], opening: usize, hit: &Init, val: &[char], start: usize) -> bool {
    if fullmatch(&[&cs(IDENT)], 0, val).is_none() { return false; }
    let v = g(val);
    let region = slice(clean, opening, start);
    let Some(declared) = re_m(&format!(
        r"(?m)^[ \t]*[A-Za-z_][\w ]*?(?:[ \t]+|[ \t]*\*+[ \t]*)\b{v}[ \t]*(\[[^\]\n]*\])?[ \t]*;")).search(region, 0) else { return false };
    if declared[2].is_some() { return true; }
    let body = (start..clean.len()).find(|&i| clean[i] == '{');
    let end = body.and_then(|b| close(clean, b, '{', '}'));
    let written = format!(r"(?<![\w.>]){v}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{v}\b|(?&)\s*{v}\b(?!\s*\[)");
    match end {
        Some(e) if e != 0 => re(&written).search(slice(clean, hit.end, e), 0).is_none(),
        _ => false,
    }
}

fn earlier_init(clean: &[char], opening: usize, start: usize, var: &str, reads: bool) -> Result<Option<Init>, ()> {
    let word = if reads {
        format!(r"(?<![\w.>]){var}\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{var}\b|\b{var}\s*(?:\+\+|--)|(?&)\s*{var}\b")
    } else {
        format!(r"(?<![\w.>]){var}\b")
    };
    let pre = slice(clean, 0, start);
    let hits: Vec<_> = finditer(&re(&format!(r"(?<![\w.>])({var})\s*=(?!=)\s*([^;{{}}]+);")), pre, 0, pre.len())
        .into_iter().filter(|h| h[0].unwrap() > opening).collect();
    let Some(h) = hits.last() else { return Ok(None) };
    let hit = init_of(pre, h);
    let val = strip(&hit.value).to_vec();
    if int_(&val)?.is_none() && fullmatch(&[&cs(&format!(r"(?&)\s*{IDENT}"))], 0, &val).is_none()
        && !fixed_base(clean, opening, &hit, &val, start) { return Ok(None); }
    if re(&word).search(slice(clean, hit.end, start), 0).is_some() { return Ok(None); }
    let mut block = c_scan::enclosing_block(clean, hit.start as isize, opening as isize).ok_or(())?;
    let close_of = |b: isize| -> Result<isize, ()> { c_scan::close(clean, b, &['{'], &['}']).ok_or(()) };
    while block > opening as isize && close_of(block)? < start as isize {
        let prev = rstrip_ws(&clean[..block as usize]);
        if !matches!(prev.last(), Some(';' | '{' | '}')) { break; }
        block = c_scan::enclosing_block(clean, block, opening as isize).ok_or(())?;
    }
    Ok(if block >= 0 && close_of(block)? > start as isize { Some(hit) } else { None })
}

/// Whether `var` is dead after the loop at `start`: nothing later names it, or the first that does sets it afresh
/// (`p = BASE;` for the next loop) in a block that also holds the loop, so every path out of the loop passes it.
fn dead_after(clean: &[char], opening: usize, start: usize, body_end: usize, end: usize, var: &str) -> bool {
    let after = slice(clean, body_end, end);
    let Some(first) = re(&format!(r"\b{var}\b")).search(after, 0) else { return true };
    let at = body_end + first[0].unwrap();
    if !matches!(rstrip_ws(&clean[..at]).last(), Some(';' | '{' | '}')) { return false; }
    let set = re(&format!(r"{var}\s*=(?!=)(?![^;{{}}]*\b{var}\b)[^;{{}}]*;"));
    if set.match_at(slice(clean, at, end), 0).is_none() { return false; }
    c_scan::enclosing_block(clean, at as isize, opening as isize).is_some_and(|block| block >= 0 && (block as usize) < start)
}

/// The other spelling: each cursor stays a local, set from the counter at the head of the body instead of stepped. A
/// compiler that keeps the cursor in its own register wants this one. `None` where the body does not open a line.
fn kept_cursors(source: &[char], clean: &[char], body_open: usize, group: &[&(Text, Text, Init, Text)], counter: &[char],
                first: i128) -> Result<Option<Vec<Edit>>, ()> {
    let Some(newline) = (body_open + 1..source.len()).find(|&i| source[i] == '\n') else { return Ok(None) };
    if !strip(slice(clean, body_open + 1, newline)).is_empty() { return Ok(None); }
    let indent: Text = source[newline + 1..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
    let (mut edits, mut sets): (Vec<Edit>, String) = (vec![], String::new());
    for (var, stride, init, pointer) in group {
        let val = value(strip(&init.value), stride, counter, pointer, first)?;
        sets.push_str(&format!("{}{} = {};\n", g(&indent), g(var), g(&val)));
        let step = re(&format!(r"\b{v}\s*(?:\+=\s*{NUM}|=\s*{v}\s*\+\s*{NUM}|\+\+)\s*;", v = g(var)));
        let end = close(clean, body_open, '{', '}').ok_or(())?;
        for m in finditer(&step, clean, body_open + 1, end) {
            let (a, b) = removal(clean, m[0].unwrap(), m[1].unwrap());
            edits.push((a, b, vec![]));
        }
        let (a, b) = removal(clean, init.start, init.end);
        edits.push((a, b, vec![]));
    }
    edits.push((newline + 1, newline + 1, cs(&sets)));
    edits.sort();
    Ok(Some(edits))
}

fn apply(source: &[char], mut edits: Vec<Edit>) -> Text {
    edits.sort();
    let mut text = source.to_vec();
    for (a, b, v) in edits.iter().rev() {
        let mut out = slice(&text, 0, *a).to_vec();
        out.extend_from_slice(v);
        out.extend_from_slice(slice_from(&text, *b));
        text = out;
    }
    text
}

/// An integer literal, as the number it names.
fn literal(text: &[char]) -> Option<i128> { int_(text).ok().flatten() }

/// The statements of a `for` header part, split at its top-level commas.
fn parts(text: &[char]) -> Vec<(usize, usize)> {
    let (mut depth, mut from, mut out) = (0i32, 0, vec![]);
    for (i, &c) in text.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => { out.push((from, i)); from = i + 1; }
            _ => {}
        }
    }
    out.push((from, text.len()));
    out
}

/// The offset of a read at `[a, b)` written from the counter: without brackets where it is only added on the right of
/// a sum, so that `base + offset` reads `base + K + i * S`, the order the compiler adds in.
fn spelled(clean: &[char], a: usize, b: usize, value: &str) -> Text {
    let before = rstrip_ws(&clean[..a]);
    let summed = before.ends_with(&['+']) && !before.ends_with(&['+', '+']);
    let next = clean[b..].iter().find(|&&c| !py_isspace(c));
    let free = matches!(next, Some(')' | ',' | ';' | ']' | '+' | '-'));
    cs(&if summed && free || !value.contains(' ') { value.to_string() } else { format!("({value})") })
}

/// `for (i = 0; ..; i++)` with an integer set to a literal before it (or in the header) and stepped by a literal once
/// an iteration: one child for each loop, its offsets written as `K + i * S`.
fn for_loops(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Text> {
    let mut result = vec![];
    let region = slice(clean, opening, end);
    let trim = |a: usize, b: usize| -> (usize, usize) {
        let (mut a, mut b) = (a, b);
        while a < b && py_isspace(clean[a]) { a += 1; }
        while b > a && py_isspace(clean[b - 1]) { b -= 1; }
        (a, b)
    };
    let assign = cs(&format!(r"({IDENT})\s*=\s*({NUM})"));
    let advance = cs(&format!(r"({IDENT})\s*\+=\s*({NUM})"));
    for m in finditer(&re(r"\bfor\s*\("), region, 0, region.len()) {
        let start = opening + m[0].unwrap();
        let paren = opening + m[1].unwrap() - 1;
        let Some(after) = close_paren(clean, paren) else { continue };
        let Some(body_open) = (after..end).find(|&i| !py_isspace(clean[i])).filter(|&i| clean[i] == '{') else { continue };
        let Some(body_end) = close(clean, body_open, '{', '}') else { continue };
        let semis: Vec<usize> = (paren + 1..after - 1).filter(|&i| clean[i] == ';').collect();
        if semis.len() != 2 { continue; }
        let pieces = |a: usize, b: usize| -> Vec<(usize, usize)> {
            parts(&clean[a..b]).into_iter().map(|(x, y)| trim(a + x, a + y)).filter(|(x, y)| x < y).collect()
        };
        let (header, advances) = (pieces(paren + 1, semis[0]), pieces(semis[1] + 1, after - 1));
        // a `continue` runs the header's step but not the body's; a label lets a `goto` skip the setting
        let body = slice(clean, body_open + 1, body_end - 1);
        if re(r"\bcontinue\b").search(body, 0).is_some()
            || re_m(r"(?m)(?:^|[;{}])[ \t]*(?!default\b|case\b)[A-Za-z_]\w*[ \t]*:(?!:)").search(body, 0).is_some() { continue; }
        // the counter: what the header advances by one and the condition reads
        let counting = cs(&format!(r"(?:({IDENT})\s*(?:\+\+|\+=\s*1)|\+\+\s*({IDENT}))"));
        let counters: Vec<Text> = advances.iter().filter_map(|&(a, b)| {
            let t = &clean[a..b];
            let c = fullmatch(&[&counting], 0, t)?;
            Some(if c[2].is_some() { group(t, &c, 1) } else { group(t, &c, 2) }.to_vec())
        }).collect();
        if counters.len() != 1 { continue; }
        let counter = g(&counters[0]);
        let set_at = |name: &str| header.iter().copied().find(|&(a, b)| {
            let t = &clean[a..b];
            fullmatch(&[&assign], 0, t).is_some_and(|c| g(group(t, &c, 1)) == name)
        });
        let Some((ca, cb)) = set_at(&counter) else { continue };
        let first = fullmatch(&[&assign], 0, &clean[ca..cb]).and_then(|c| literal(group(&clean[ca..cb], &c, 2)));
        if first != Some(0) { continue; }
        let touched = |name: &str| re(&format!(
            r"(?<![\w.>]){name}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{name}\b"));
        let address = |name: &str| re(&format!(r"(?&)\s*{name}\b"));
        if touched(&counter).search(body, 0).is_some() || address(&counter).search(region, 0).is_some()
            || touched(&counter).search(slice(clean, semis[0] + 1, semis[1]), 0).is_some() { continue; }
        // the offsets: stepped in the header, or by the last statements of the body
        let mut stepped: Vec<(Text, i128, usize, usize, bool)> = vec![];
        for (n, &(a, b)) in advances.iter().enumerate() {
            let t = &clean[a..b];
            if let Some(c) = fullmatch(&[&advance], 0, t) {
                let Some(stride) = literal(group(t, &c, 2)) else { continue };
                if n == 0 { continue; }
                stepped.push((group(t, &c, 1).to_vec(), stride, a, b, true));
            }
        }
        let mut tail = trim(body_open + 1, body_end - 1).1;
        while tail > body_open + 1 && clean[tail - 1] == ';' {
            let from = (body_open + 1..tail - 1).rev().find(|&i| matches!(clean[i], ';' | '{' | '}')).map_or(body_open + 1, |i| i + 1);
            let (a, b) = trim(from, tail - 1);
            let t = &clean[a..b];
            let Some(c) = fullmatch(&[&advance], 0, t) else { break };
            let Some(stride) = literal(group(t, &c, 2)) else { break };
            stepped.push((group(t, &c, 1).to_vec(), stride, a, tail, false));
            tail = trim(body_open + 1, from).1;
        }
        let (mut edits, mut seen): (Vec<Edit>, Vec<Text>) = (vec![], vec![]);
        let mut header_drop: Vec<(usize, usize)> = vec![];
        for (var, stride, sa, sb, in_header) in &stepped {
            let v = g(var);
            if v == counter || seen.contains(var) || stepped.iter().filter(|s| &s.0 == var).count() != 1 { continue; }
            // a whole word only: a narrow offset would wrap where the product does not
            let whole = re_m(&format!(
                r"(?m)^[ \t]*(?:register[ \t]+)?(?:s32|u32|int|long|unsigned|unsigned[ \t]+int)[ \t]+{v}[ \t]*;"));
            if whole.search(region, 0).is_none() || address(&v).search(region, 0).is_some() { continue; }
            // named by its declaration and the loop alone (and the setting before it): nothing else can read what it held
            let word = re(&format!(r"\b{v}\b"));
            let outer = word.find_all(slice(clean, opening, start)).len() + word.find_all(slice(clean, body_end, end)).len();
            if outer != if set_at(&v).is_some() { 1 } else { 2 } { continue; }
            let named = |p: &(usize, usize)| word.search(slice(clean, p.0, p.1), 0).is_some();
            if header.iter().filter(|p| named(p)).count() > 1 || advances.iter().filter(|p| named(p)).count() != *in_header as usize
                || word.search(slice(clean, semis[0] + 1, semis[1]), 0).is_some() { continue; }
            // set in the header, or by a statement just before the loop among its other settings
            let (value_at, outside) = match set_at(&v) {
                Some(at) => (at, false),
                None => {
                    let before = slice(clean, 0, start);
                    let hits = finditer(&re(&format!(r"(?<![\w.>]){v}\s*=\s*{NUM}\s*;")), before, opening, start);
                    let Some(hit) = hits.last() else { continue };
                    let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
                    let between = slice(clean, b, start);
                    if fullmatch(&[&cs(&format!(r"(?:\s*{IDENT}\s*=(?!=)[^;{{}}]+;)*\s*"))], 0, between).is_none()
                        || re(&format!(r"\b{v}\b")).search(between, 0).is_some() { continue; }
                    if !matches!(rstrip_ws(&clean[..a]).last(), Some(';' | '{' | '}' | ':')) { continue; }
                    ((a, b - 1), true)
                }
            };
            let t = &clean[value_at.0..value_at.1];
            let Some(c) = fullmatch(&[&assign], 0, t) else { continue };
            let Some(base) = literal(group(t, &c, 2)) else { continue };
            // every other mention: a plain read inside the body, ahead of the step
            let limit = if *in_header { body_end - 1 } else { tail };
            if touched(&v).find_all(slice(clean, body_open + 1, limit)).len() != 0 { continue; }
            let text = if base == 0 { format!("{counter} * {}", hex(*stride)) }
                       else { format!("{} + {counter} * {}", hex(base), hex(*stride)) };
            let reads = finditer(&re(&format!(r"(?<![\w.>]){v}\b")), clean, body_open + 1, limit);
            if reads.is_empty() { continue; }
            for u in &reads {
                let (a, b) = (u[0].unwrap(), u[1].unwrap());
                edits.push((a, b, spelled(clean, a, b, &text)));
            }
            if outside {
                let (a, b) = removal(clean, value_at.0, value_at.1 + 1);
                edits.push((a, b, vec![]));
            } else {
                header_drop.push(value_at);
            }
            if *in_header {
                header_drop.push((*sa, *sb));
            } else {
                let (a, b) = removal(clean, *sa, *sb);
                edits.push((a, b, vec![]));
            }
            seen.push(var.clone());
        }
        if seen.is_empty() { continue; }
        for (from, to) in [(paren + 1, semis[0]), (semis[1] + 1, after - 1)] {
            let all = pieces(from, to);
            if !all.iter().any(|p| header_drop.contains(p)) { continue; }
            let keep: Vec<String> = all.iter().filter(|p| !header_drop.contains(p)).map(|&(a, b)| g(&source[a..b])).collect();
            let lead = if from == paren + 1 { "" } else { " " };
            edits.push((from, to, cs(&format!("{lead}{}", keep.join(", ")))));
        }
        result.push(apply(source, edits));
    }
    result
}

fn hex(v: i128) -> String { if v < 10 { v.to_string() } else { format!("0x{v:X}") } }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    rewrite(source, name).ok()
}

fn rewrite(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Ok(vec![]) };
    if end == 0 { return Ok(vec![]); }
    let mut result: Vec<(Text, Text)> = for_loops(source, &clean, opening, end).into_iter()
        .map(|text| (cs("counter_companion"), text)).collect();
    // the whole group of each loop, for one child that rewrites them all: uses written out, and cursors kept
    let mut every: Vec<Vec<Edit>> = vec![];
    let mut kept: Vec<Vec<Edit>> = vec![];
    // whether some loop's cursor is used again afterwards: only then are the two children below worth offering
    let mut reused = false;
    let inits_re = re(&format!(r"(?:[ \t\n]*{IDENT}\s*=(?!=)[^;{{}}]+;)+[ \t\n]*$"));
    let init_re = re(&format!(r"({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    for lp in loops(&clean, opening, end) {
        let (body_open, body_end, cond_open, cond_end, start) = (lp.body_open, lp.body_end, lp.cond_open, lp.cond_end, lp.start);
        let body = slice(&clean, body_open + 1, body_end - 1);
        let (steps, _) = run(body).ok_or(())?;
        let cond = slice(&clean, cond_open, cond_end);
        let counters: Vec<&Step> = steps.iter()
            .filter(|s| s.2.is_none() && re(&format!(r"\b{}\b", g(&s.1))).search(cond, 0).is_some()).collect();
        let mut uniq: Vec<&Text> = steps.iter().map(|s| &s.1).collect();
        uniq.sort();
        uniq.dedup();
        if counters.len() != 1 || uniq.len() != steps.len() { continue; }
        let counter = counters[0].1.clone();
        let steps: Vec<Step> = steps.into_iter().map(|(at, n, st)| {
            let st = if n == counter { None } else { Some(st.unwrap_or_else(|| cs("1"))) };
            (at, n, st)
        }).collect();
        let pre = slice(&clean, 0, start);
        let mut region = if opening <= pre.len() { inits_re.search(pre, opening) } else { None };
        if let Some(r) = &region {
            let before = rstrip_ws(slice(&clean, opening, r[0].unwrap()));
            if !matches!(before.last(), Some(';' | '{' | '}')) { region = None; }
        }
        let mut inits: Vec<(Text, Init)> = vec![];
        let put = |inits: &mut Vec<(Text, Init)>, i: Init| {
            if let Some(e) = inits.iter_mut().find(|(n, _)| *n == i.name) { e.1 = i; } else { inits.push((i.name.clone(), i)); }
        };
        if let Some(r) = &region {
            for m in finditer(&init_re, pre, r[0].unwrap(), start) { put(&mut inits, init_of(pre, &m)); }
        }
        let mut names: Vec<&Text> = steps.iter().map(|s| &s.1).collect();
        names.sort();
        for n in names {
            if inits.iter().any(|(k, _)| k == n) { continue; }
            if let Some(h) = earlier_init(&clean, opening, start, &g(n), *n == counter)? { put(&mut inits, h); }
        }
        let first = match inits.iter().find(|(k, _)| *k == counter) { Some((_, i)) => int_(&i.value)?, None => None };
        let Some(first) = first else { continue };
        let body_first = body_open + 1 + steps[0].0;
        let mut companions: Vec<(Text, Text, Init, Text)> = vec![];
        for (_, var, stride) in &steps {
            let init = inits.iter().find(|(k, _)| k == var).map(|(_, i)| i.clone());
            let (Some(stride), Some(init)) = (stride, init) else { continue };
            let v = g(var);
            let region_d = slice(&clean, opening, init.start);
            let declared = re_m(&format!(r"(?m)^[ \t]*([A-Za-z_][\w ]*?)[ \t]*(\*?)[ \t]*\b{v}[ \t]*;")).search(region_d, 0);
            let word = re(&format!(r"\b{v}\b"));
            let written = re(&format!(
                r"(?<![\w.>*]){v}\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{v}\b|\b{v}\s*(?:\+\+|--)"));
            let Some(declared) = declared else { continue };
            if !dead_after(&clean, opening, start, body_end, end, &v) || word.search(cond, 0).is_some()
                || re(&format!(r"(?&)\s*{v}\b")).search(slice(&clean, opening, end), 0).is_some()
                || written.search(slice(&clean, body_open + 1, body_first), 0).is_some()
                || word.find_all(slice(&clean, init.start, start)).len() != 1 { continue; }
            let pointee: Vec<&[char]> = group(region_d, &declared, 1).split(|&c| py_isspace(c)).filter(|p| !p.is_empty()).collect();
            let pointee: Text = pointee.join(&' ');
            let pointer = if declared[5] != declared[4] { if g(&pointee) == "void" { cs("char") } else { pointee } } else { vec![] };
            companions.push((var.clone(), stride.clone(), init, pointer));
        }
        if companions.is_empty() { continue; }
        let mut groups: Vec<Vec<&(Text, Text, Init, Text)>> = vec![companions.iter().collect()];
        if companions.len() > 1 { for c in &companions { groups.push(vec![c]); } }
        reused |= groups[0].iter().any(|c| re(&format!(r"\b{}\b", g(&c.0))).search(slice(&clean, body_end, end), 0).is_some());
        kept.extend(kept_cursors(source, &clean, body_open, &groups[0], &counter, first)?);
        for (nth, grp) in groups.into_iter().enumerate() {
            let mut edits: Vec<Edit> = vec![];
            for (var, stride, init, pointer) in grp {
                let val = value(strip(&init.value), stride, &counter, pointer, first)?;
                let region_u = slice(&clean, body_open + 1, body_first);
                let v = g(var);
                for u in finditer(&re(&format!(r"(?<![\w.>]){v}\b")), region_u, 0, region_u.len()) {
                    edits.push((body_open + 1 + u[0].unwrap(), body_open + 1 + u[1].unwrap(), val.clone()));
                }
                for (position, n, _) in &steps {
                    if n == var {
                        let at = body_open + 1 + position;
                        let semi = (at..clean.len()).find(|&i| clean[i] == ';').ok_or(())?;
                        let (a, b) = removal(&clean, at, semi + 1);
                        edits.push((a, b, vec![]));
                    }
                }
                let (a, b) = removal(&clean, init.start, init.end);
                edits.push((a, b, vec![]));
            }
            if nth == 0 { every.push(edits.clone()); }
            result.push((cs("counter_companion"), apply(source, edits)));
        }
    }
    if reused {
        for edits in &kept { result.push((cs("counter_companion"), apply(source, edits.clone()))); }
    } else {
        return Ok(result);
    }
    for loops in [every, kept] {
        if loops.len() < 2 { continue; }
        let mut edits: Vec<Edit> = loops.concat();
        edits.sort();
        if edits.windows(2).all(|w| w[0].1 <= w[1].0) {
            result.push((cs("counter_companion"), apply(source, edits)));
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counter_companion_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &['f']).unwrap().into_iter().map(|(_, t)| g(&t)).collect()
    }

    const TWO: &str = "void f(void) {\n    char *p;\n    int i;\n    i = 0;\n    p = first;\n    do {\n        g(p);\n        i++;\n        p += 0x10;\n    } while (i < 4);\n    i = 0;\n    p = second;\n    do {\n        g(p);\n        i++;\n        p += 0x20;\n    } while (i < 4);\n}\n";

    #[test]
    fn a_cursor_set_again_for_the_next_loop_is_still_written_from_the_counter() {
        let all = children(TWO);
        assert!(all.iter().any(|c| c.contains("g(((char *) (first) + i * 0x10));") && c.contains("p = second;")), "{all:?}");
        assert!(all.iter().any(|c| c.contains("g(((char *) (first) + i * 0x10));") && c.contains("g(((char *) (second) + i * 0x20));")), "{all:?}");
        let kept = "do {\n        p = ((char *) (first) + i * 0x10);\n        g(p);\n        i++;\n    }";
        assert!(all.iter().any(|c| c.contains(kept) && c.contains("p = ((char *) (second) + i * 0x20);\n        g(p);") && !c.contains("p +=")), "{all:?}");
    }

    const FOR: &str = "void f(void) {\n    s32 i;\n    s32 step;\n\n    step = 0x20;\n    for (i = 0; i < 3; i++) {\n        g((u8 *) d + step);\n        h(step * 2);\n        step += 0x60;\n    }\n}\n";

    #[test]
    fn an_offset_stepped_in_a_for_loop_is_written_from_the_counter() {
        let all = children(FOR);
        assert!(all.iter().any(|c| c.contains("g((u8 *) d + 0x20 + i * 0x60);") && c.contains("h((0x20 + i * 0x60) * 2);")
            && !c.contains("step +=") && !c.contains("step =")), "{all:?}");
        let header = "void f(void) {\n    s32 i;\n    s32 step;\n    for (i = 0, step = 0x20; i < 3; i++, step += 0x60) {\n        g(step);\n    }\n}\n";
        assert!(children(header).iter().any(|c| c.contains("for (i = 0; i < 3; i++) {\n        g((0x20 + i * 0x60));")
            || c.contains("for (i = 0; i < 3; i++) {\n        g(0x20 + i * 0x60);")), "{:?}", children(header));
    }

    #[test]
    fn an_offset_that_is_not_the_counter_times_the_step_stays() {
        for (from, to) in [("    s32 step;\n", "    u8 step;\n"), ("        g(", "        if (c) continue;\n        g("),
                           ("        h(step * 2);\n", "        h(&step);\n"), ("i = 0; i < 3", "i = 1; i < 3"),
                           ("        h(step * 2);\n", "        step = h();\n"), ("    }\n}", "    }\n    g(step);\n}"),
                           ("        h(step * 2);\n", "        i++;\n"), ("        step += 0x60;\n", "        if (c) {\n            step += 0x60;\n        }\n"),
                           ("        step += 0x60;\n", "        if (c) step += 0x60;\n"), ("i = 0; i < 3", "i = 0; i++ < 3"),
                           ("    step = 0x20;\n", "back:\n    g(step);\n    step = 0x20;\n")] {
            let source = FOR.replace(from, to);
            assert_ne!(source, FOR);
            assert!(children(&source).is_empty(), "{source}");
        }
    }

    #[test]
    fn a_cursor_read_after_the_loop_stays() {
        let read = TWO.replace("    i = 0;\n    p = second;", "    g(p);\n    i = 0;\n    p = second;");
        assert!(children(&read).iter().all(|c| !c.contains("i * 0x10")));
        let arm = TWO.replace("    p = second;\n", "    if (i) {\n        p = second;\n    }\n");
        assert!(children(&arm).iter().all(|c| !c.contains("i * 0x10")));
    }
}
