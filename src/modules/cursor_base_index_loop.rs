//! cursor_base_index_loop.py: a cursor stepped beside a loop counter, written as a fixed base indexed by the counter.
//! Public Python-named function: `variants(source, name, header)`. Python raises `ValueError` for a step literal such as
//! `010` (`int(text, 0)` refuses it); that is the one `Err(())` here, answered `ni` by `dispatch`.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, py_int, re, rstrip, slice, slice_from, span, Edit};
use super::escape;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "cursor_base_index_loop";
const FOR_FAMILY: &str = "cursor_base_index_for";
const MAX_CHILDREN: usize = 6;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn esc(name: &[char]) -> String {
    escape(name).iter().collect()
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn step_q() -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>])({IDENT})\s*\+=\s*(0[xX][0-9a-fA-F]+|\d+)\s*;"))
}

fn increment_re(counter: &str) -> crate::pyre::Regex {
    re(&format!(r"(?:\+\+\s*{counter}|(?<![\w.>]){counter}\s*\+\+|(?<![\w.>]){counter}\s*\+=\s*1)\s*;"))
}

fn balanced(body: &[char], at: usize) -> bool {
    let before = &body[..at];
    before.iter().filter(|&&c| c == '{').count() == before.iter().filter(|&&c| c == '}').count()
}

struct Loop {
    do_at: usize,
    body_open: usize,
    body_end: usize,
    end: usize,
    counter: Text,
    bound: Text,
}

fn loops(part: &View) -> Vec<Loop> {
    let clean = &part.clean;
    let mut found = vec![];
    let compare_re = re(&format!(r"\s*({IDENT})\s*<\s*([\s\S]+?)\s*\Z"));
    for m in finditer(&re(r"\bdo\s*\{"), clean, part.opening + 1, part.end) {
        let body_open = m[1].unwrap() - 1;
        let body_end = match close(clean, body_open, '{', '}') {
            Some(e) if e != 0 => e,
            _ => continue,
        };
        let region = slice(clean, body_end, part.end);
        let Some(tail) = re(r"\s*while\s*\(").match_at(region, 0) else { continue };
        let cond_open = body_end + tail[1].unwrap() - 1;
        let cond_end = match close(clean, cond_open, '(', ')') {
            Some(e) if e != 0 => e,
            _ => continue,
        };
        let semi_re = re(r"\s*;");
        let Some(semi) = semi_re.match_at(slice_from(clean, cond_end), 0) else { continue };
        let inside = slice(clean, cond_open + 1, cond_end - 1);
        let Some(compare) = compare_re.match_at(inside, 0) else { continue };
        found.push(Loop {
            do_at: m[0].unwrap(),
            body_open,
            body_end,
            end: cond_end + semi[1].unwrap(),
            counter: group(inside, &compare, 1).to_vec(),
            bound: group(inside, &compare, 2).to_vec(),
        });
    }
    found
}

/// `_guard`: the `if (E)` that directly opens the loop: (start, end, E).
fn guard(clean: &[char], lp: &Loop, floor: usize) -> Option<(usize, usize, Text)> {
    let mut before = rstrip(slice(clean, floor, lp.do_at));
    let brace = before.last() == Some(&'{');
    if brace {
        before = rstrip(&before[..before.len() - 1]);
    }
    if before.last() != Some(&')') {
        return None;
    }
    let mut depth = 0i64;
    let mut start = None;
    for at in (0..before.len()).rev() {
        depth += match before[at] {
            ')' => 1,
            '(' => -1,
            _ => 0,
        };
        if depth == 0 {
            start = Some(at);
            break;
        }
    }
    let start = start?;
    let head = rstrip(&before[..start]);
    if !head.ends_with(&['i', 'f']) || (head.len() > 2 && re(r"\w").match_at(&head[head.len() - 3..head.len() - 2], 0).is_some()) {
        return None;
    }
    let condition = strip(&before[start + 1..before.len() - 1]).to_vec();
    let guard_start = floor + head.len() - 2;
    let mut end = lp.end;
    if brace {
        let rest = slice_from(clean, lp.end);
        let shut = re(r"\s*\}").match_at(rest, 0)?;
        end = lp.end + shut[1].unwrap();
    }
    Some((guard_start, end, condition))
}

type Zero = (usize, usize);

/// `_rewrite`: the edits that index this loop's cursor by its counter (None: refused; Err: Python raises).
fn rewrite(source: &[char], part: &View, lp: &Loop) -> Result<Option<(Vec<Edit>, Zero)>, ()> {
    let clean = &part.clean;
    let body = slice(clean, lp.body_open + 1, lp.body_end - 1);
    let counter = string(&lp.counter);
    let c = esc(&lp.counter);
    if re(r"\b(?:continue|break|goto|return|switch|case|default)\b").search(body, 0).is_some() {
        return Ok(None);
    }
    let steps: Vec<_> = finditer(&step_q(), body, 0, body.len()).into_iter().filter(|h| balanced(body, h[0].unwrap()) && !super::pointer_walk_to_index::follows_pointer_cast(body, h[0].unwrap())).collect();
    if steps.len() != 1 {
        return Ok(None);
    }
    let step = &steps[0];
    let q = group(body, step, 1).to_vec();
    let literal = group(body, step, 2);
    // `int(text, 0)`
    let size: i128 = if literal.len() > 1 && (literal[1] == 'x' || literal[1] == 'X') {
        py_int(&literal[2..], 16).ok_or(())?
    } else {
        if literal.len() > 1 && literal[0] == '0' && literal.iter().any(|&d| d != '0') {
            return Err(());
        }
        py_int(literal, 10).ok_or(())?
    };
    if size <= 0 || q == lp.counter {
        return Ok(None);
    }
    let q_text = string(&q);
    let qe = esc(&q);
    let incs: Vec<_> = finditer(&increment_re(&c), body, 0, body.len()).into_iter().filter(|h| !super::pointer_walk_to_index::follows_pointer_cast(body, h[0].unwrap())).collect();
    if incs.len() != 1 || !balanced(body, incs[0][0].unwrap()) {
        return Ok(None);
    }
    let writes = re(&format!(
        r"(?<![\w.>]){c}\s*(?:=(?!=)|[-*/|&^%]=|<<=|>>=|\+=(?!\s*1\s*;))|--\s*{c}\b|(?<![\w.>]){c}\s*--|(?&)\s*{c}\b"
    ));
    if writes.search(body, 0).is_some() {
        return Ok(None);
    }
    let q_use = re(&format!(r"(?<![\w.>]){qe}\b"));
    let wrapped_re = re(r"(?:\s*\))*");
    let index_re = re(r"\s*\[");
    let mut reads: Vec<(usize, usize, Text)> = vec![];
    for u in finditer(&q_use, body, 0, body.len()) {
        let (us, ue) = span(&u, 0);
        if us == step[2].unwrap() {
            continue;
        }
        let wrapped_end = wrapped_re.match_at(slice_from(body, ue), 0).unwrap()[1].unwrap();
        let Some(indexed) = index_re.match_at(slice_from(body, ue + wrapped_end), 0) else { return Ok(None) };
        let mut first = us;
        let closers = slice(body, ue, ue + wrapped_end).iter().filter(|&&x| x == ')').count();
        for _ in 0..closers {
            let held = rstrip(&body[..first]);
            if held.last() != Some(&'(') {
                return Ok(None);
            }
            first = held.len() - 1;
        }
        let at = ue + wrapped_end + indexed[1].unwrap() - 1;
        let shut = match close(body, at, '[', ']') {
            Some(s) if s != 0 => s,
            _ => return Ok(None),
        };
        let index = slice(body, at + 1, shut - 1).to_vec();
        if q_use.search(&index, 0).is_some() {
            return Ok(None);
        }
        if us > step[0].unwrap() {
            return Ok(None);
        }
        reads.push((first, shut, index));
    }
    if reads.is_empty() {
        return Ok(None);
    }
    let floor = part.opening + 1;
    let before = slice(clean, floor, lp.do_at);
    let assigned = finditer(&re(&format!(r"(?<![\w.>]){qe}\s*=(?!=)[^;]*;")), before, 0, before.len());
    let zero = finditer(&re(&format!(r"(?<![\w.>]){c}\s*=\s*0\s*;")), before, 0, before.len());
    if assigned.is_empty() || zero.is_empty() {
        return Ok(None);
    }
    let zl = zero.last().unwrap();
    let counter_use = re(&format!(r"(?<![\w.>]){c}\b"));
    if counter_use.search(slice_from(before, zl[1].unwrap()), 0).is_some() && guard(clean, lp, floor).is_none() {
        return Ok(None);
    }
    let after = slice(clean, lp.end, part.end);
    if let Some(later) = q_use.search(after, 0) {
        if re(r"\s*=(?!=)").match_at(slice_from(after, later[1].unwrap()), 0).is_none() {
            return Ok(None);
        }
    }
    let base = lp.body_open + 1;
    let mut edits: Vec<Edit> = vec![];
    for (start, shut, index) in &reads {
        let inner = strip(index);
        let scaled = if size != 1 { format!("{counter} * {size}") } else { counter.clone() };
        let new = if inner == ['0'] { format!("{q_text}[{scaled}]") } else { format!("{q_text}[{scaled} + {}]", string(inner)) };
        edits.push((base + start, base + shut, chars(&new)));
    }
    edits.push((base + step[0].unwrap(), base + step[1].unwrap(), vec![]));
    let _ = source;
    Ok(Some((edits, (zl[0].unwrap(), zl[1].unwrap()))))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut plain: Vec<Vec<Edit>> = vec![];
    let mut forms: Vec<Vec<Edit>> = vec![];
    let zero_test = re(r"([\s\S]+?)\s*(?:>\s*0|!=\s*0)\Z");
    for lp in loops(&part) {
        if lp.counter == strip(&lp.bound) {
            continue;
        }
        let Some((edits, zero)) = rewrite(source, &part, &lp)? else { continue };
        plain.push(edits.clone());
        let g = guard(&part.clean, &lp, part.opening + 1);
        let body = slice(&part.clean, lp.body_open + 1, lp.body_end - 1);
        let steps: Vec<_> = finditer(&increment_re(&esc(&lp.counter)), body, 0, body.len()).into_iter().filter(|h| !super::pointer_walk_to_index::follows_pointer_cast(body, h[0].unwrap())).collect();
        let Some(g) = g else { continue };
        if steps.is_empty() {
            continue;
        }
        let rest = slice_from(body, steps[0][1].unwrap());
        // `re.search(r'\S', _STEP_Q.sub('', rest))`
        let mut leftover = false;
        let mut at = 0;
        for h in finditer(&step_q(), rest, 0, rest.len()).into_iter().filter(|h| !super::pointer_walk_to_index::follows_pointer_cast(rest, h[0].unwrap())) {
            leftover |= rest[at..h[0].unwrap()].iter().any(|&ch| !py_isspace(ch));
            at = h[1].unwrap();
        }
        leftover |= rest[at..].iter().any(|&ch| !py_isspace(ch));
        if leftover {
            continue;
        }
        let condition = &g.2;
        let bound = strip(&lp.bound).to_vec();
        let zt = zero_test.match_at(condition, 0);
        let e: &[char] = match &zt {
            Some(z) => group(condition, z, 1),
            None => condition,
        };
        let squash = |t: &[char]| -> Text { t.iter().filter(|&&ch| !py_isspace(ch)).cloned().collect() };
        let equal = squash(e) == squash(&bound);
        // `_IMPURE.search(re.sub(r'\[[^\]]*\]', '', bound))`
        let mut stripped: Text = vec![];
        let mut at = 0;
        for h in finditer(&re(r"\[[^\]]*\]"), &bound, 0, bound.len()) {
            stripped.extend_from_slice(&bound[at..h[0].unwrap()]);
            at = h[1].unwrap();
        }
        stripped.extend_from_slice(&bound[at..]);
        if !equal || re(r"\+\+|--|[^=!<>]=[^=]|\(|\bsizeof\b").search(&stripped, 0).is_some() {
            continue;
        }
        let base = lp.body_open + 1;
        let zero_start = part.opening + 1 + zero.0;
        let zero_end = part.opening + 1 + zero.1;
        let mut keep: Vec<Edit> = edits.clone();
        keep.push((base + steps[0][0].unwrap(), base + steps[0][1].unwrap(), vec![]));
        let rel: Vec<Edit> = keep.into_iter().map(|(s, e, r)| (s - base, e - base, r)).collect();
        let inside = edit(slice(source, base, lp.body_end - 1), &rel);
        let counter = string(&lp.counter);
        let text = format!("for ({counter} = 0; {counter} < {}; {counter}++) {{{}}}", string(&bound), string(&inside));
        forms.push(vec![(zero_start, zero_end, vec![]), (g.0, g.1, chars(&text))]);
    }
    let mut out: Vec<(String, Text)> = vec![];
    if !plain.is_empty() {
        let all: Vec<Edit> = plain.iter().flatten().cloned().collect();
        out.push((FAMILY.to_string(), edit(source, &all)));
    }
    if !forms.is_empty() {
        let all: Vec<Edit> = forms.iter().flatten().cloned().collect();
        out.push((FOR_FAMILY.to_string(), edit(source, &all)));
    }
    if plain.len() > 1 {
        for g in plain.iter().take(2) {
            out.push((FAMILY.to_string(), edit(source, g)));
        }
    }
    let mut unique: Vec<(String, Text)> = vec![];
    for o in out {
        if !unique.contains(&o) {
            unique.push(o);
        }
    }
    unique.truncate(MAX_CHILDREN);
    Ok(unique)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_base_index_loop.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}
