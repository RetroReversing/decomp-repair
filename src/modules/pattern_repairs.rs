//! pattern_repairs.py: bounded source experiments learned from repair evidence (the hub ~850 modules import for `close`).
//! Texts are `&[char]` (Python code points), every index a code-point offset. Public Python-named functions: `close`,
//! `negate`, `redundant_jump`, `variants`. `IDENT` and `TYPE` are the module's pattern strings.
//!
//! This file also holds the small `str` and `re` helpers later ports share (`finditer`, `rstrip`, `lstrip`, `py_int`,
//! `contains`, `find_text`, `slice_from`, `splice`), so they need not be inlined again:
//! * `finditer(re, t, pos, endpos)` is `re.finditer(t, pos, endpos)` (endpos truncates the text, as Python does);
//! * `py_int(text, base)` is `int(text, base)` for results that fit an `i128` (`None`: Python raises, or the number is huge).
//! Python's `lru_cache` on `_brackets` is not reproduced (it only saves compiling a pattern).
//! Python-side siblings are all ported: `variants` returns `Err(Ni)` where `m2cfix.stack_array` hands over.
use super::call_result_repairs;
use super::csource::{blank, decimal_value, find, strip};

use super::expression_locals;
use super::loop_repairs;
use super::m2cfix::{self, R};
use super::temporary_repairs;
use super::value_repairs;
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

/// `IDENT`: an identifier.
pub const IDENT: &str = r"[A-Za-z_]\w*";
/// `TYPE`: the narrow integer and `void *` types the hypotheses read.
pub const TYPE: &str = r"(?:void\s*\*|[su](?:8|16|32)|unsigned\s+(?:char|short|int)|char|short|int)";

type Text = Vec<char>;
/// An edit `(start, end, replacement)`, as `variants` and `integer_repair_support.edit` take them.
pub type Edit = (usize, usize, Text);

/// Compile a pattern string (flags 0). `#[track_caller]`, here and in the modules' other shared wrappers of `rx`: a pattern
/// that doesn't compile named this line in an app's crash report (pattern_repairs.rs:35), not the repair that built it.
#[track_caller]
pub fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}

/// Compile with `re.M`.
#[track_caller]
pub fn re_m(p: &str) -> Regex {
    rx(&[&cs(p)], MULTILINE)
}

/// `pattern.finditer(text, pos, endpos)`: every match from `pos` in `text[:endpos]` (an `endpos` beyond the text is clipped).
pub fn finditer(re: &Regex, t: &[char], pos: usize, endpos: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..endpos.min(t.len())];
    let (mut out, mut at, mut adv) = (vec![], pos, false);
    while let Some(c) = re.search_from(t, at, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        at = e;
        out.push(c);
    }
    out
}

/// `text.lstrip()`.
pub fn lstrip(t: &[char]) -> &[char] {
    let mut a = 0;
    while a < t.len() && py_isspace(t[a]) {
        a += 1;
    }
    &t[a..]
}

/// `text.rstrip()`.
pub fn rstrip(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && py_isspace(t[b - 1]) {
        b -= 1;
    }
    &t[..b]
}

/// `needle in text` for a literal needle.
pub fn contains(t: &[char], needle: &str) -> bool {
    find_text(t, &cs(needle), 0).is_some()
}

/// `text.find(needle, start)` for a literal needle: the offset, `None` when absent.
pub fn find_text(t: &[char], needle: &[char], start: usize) -> Option<usize> {
    if needle.is_empty() {
        return (start <= t.len()).then_some(start);
    }
    if t.len() < needle.len() {
        return None;
    }
    (start..=t.len() - needle.len()).find(|&i| t[i..i + needle.len()] == *needle)
}

/// Python `t[a:]` for a non-negative `a` (empty when past the end).
pub fn slice_from(t: &[char], a: usize) -> &[char] {
    &t[a.min(t.len())..]
}

/// Python `t[a:b]` for non-negative `a`, `b` (clipped, empty when `a >= b`).
pub fn slice(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}

/// What `re.search(r"[ \t]*$", t)` finds, as its captures `[start, end]`: the spaces and tabs that end `t`, or that end it
/// just before a final newline. Scanned by hand: that regex search can give up once its step budget is spent on a long
/// source, and the repairs that unwrapped its "no match" to read an indentation panicked (an error report:
/// implied_loop_guard.rs:197). This never fails.
pub fn blank_tail(t: &[char]) -> Vec<Option<usize>> {
    let end = if t.last() == Some(&'\n') { t.len() - 1 } else { t.len() };
    let mut start = end;
    while start > 0 && matches!(t[start - 1], ' ' | '\t') {
        start -= 1;
    }
    vec![Some(start), Some(end)]
}

/// The span of capture group `k` of a match (the group must have taken part).
///
/// `#[track_caller]`: a group that didn't take part panics, and the error report named only this line (an app's crash
/// report, "pattern_repairs.rs:103"), not which of the hundreds of repairs that use it asked. The panic now names the
/// caller's line.
#[track_caller]
pub fn span(m: &[Option<usize>], k: usize) -> (usize, usize) {
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}

/// The text of capture group `k` of a match in `t`, empty when the group didn't take part (Python's `m.group(k) or ''`).
///
/// It used to panic like `span`, and repairs that read an optional group (`(?:... (?P<bval>...))?`, one branch of an
/// alternation) crashed the deep search on the source that left it out (error reports: loop_guard_continue_switch.rs:333,
/// struct_preinc_subscript.rs:260). Every such caller already treats an empty group as "not there".
pub fn group<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    match (m.get(2 * k).copied().flatten(), m.get(2 * k + 1).copied().flatten()) {
        (Some(a), Some(b)) => &t[a..b],
        _ => &t[0..0],
    }
}

/// Python `text[:start] + replacement + text[end:]` for each edit in `edits`, applied in the order given, with slices
/// clipped as Python clips them (the loop `variants` and `integer_repair_support.edit` run last-edit-first).
pub fn splice(mut text: Text, edits: &[Edit]) -> Text {
    for (start, end, replacement) in edits {
        let mut out = text[..(*start).min(text.len())].to_vec();
        out.extend_from_slice(replacement);
        out.extend_from_slice(slice_from(&text, *end));
        text = out;
    }
    text
}

/// The value of a Unicode decimal digit (`str.isdecimal`), `None` for any other character.
pub fn digit_value(c: char) -> Option<u32> {
    if c.is_ascii() {
        return c.is_ascii_digit().then(|| c as u32 - '0' as u32);
    }
    let cp = c as u32;
    crate::unicode_tables::DECIMAL.iter().any(|&(lo, hi)| cp >= lo && cp <= hi).then(|| decimal_value(c))
}

/// `int(text, base)` for `base` 10 or 16 (also the `0x` prefix Python allows with base 16, signs, surrounding
/// whitespace, single underscores between digits and Unicode decimal digits). `None`: Python raises `ValueError`,
/// or the value does not fit an `i128` (such a call keeps the Python).
pub fn py_int(text: &[char], base: u32) -> Option<i128> {
    let t = strip(text);
    let (neg, mut i) = match t.first() {
        Some('-') => (true, 1),
        Some('+') => (false, 1),
        _ => (false, 0),
    };
    if base == 16 && t.len() >= i + 2 && t[i] == '0' && (t[i + 1] == 'x' || t[i + 1] == 'X') {
        i += 2;
        if t.get(i) == Some(&'_') {
            i += 1; // `0x_1f` is valid
        }
    }
    let digits = &t[i..];
    if digits.is_empty() {
        return None;
    }
    let mut value: i128 = 0;
    let mut previous_digit = false;
    for (k, &c) in digits.iter().enumerate() {
        if c == '_' {
            if !previous_digit || k + 1 == digits.len() {
                return None;
            }
            previous_digit = false;
            continue;
        }
        let d = match c {
            'a'..='f' | 'A'..='F' if base == 16 => c.to_digit(16).unwrap(),
            _ => {
                let v = digit_value(c)?;
                if v >= base {
                    return None;
                }
                v
            }
        };
        previous_digit = true;
        value = value.checked_mul(base as i128)?.checked_add(d as i128)?;
    }
    Some(if neg { -value } else { value })
}

// ----------------------------------------------------------------------------------------------------------- close

/// `close(text, start, left='(', right=')')`: the position just past the bracket that closes the one at `start` (when
/// `start` is no bracket, `start + 1`); `None` when it never closes or `start` is beyond the text. This is
/// `_scan.close` / `_close`: only the brackets are visited. `start` is non-negative here (a negative `start` in
/// Python slices from the end: callers never pass one).
pub fn close(text: &[char], start: usize, left: char, right: char) -> Option<usize> {
    crate::scan::close(text, start as isize, &[left], &[right]).unwrap_or(None)
}

/// `close(text, start)` with the default brackets `(` and `)`.
pub fn close_paren(text: &[char], start: usize) -> Option<usize> {
    close(text, start, '(', ')')
}

/// `_whole_group(text)`: `text` is one parenthesised group from its first character to its last.
pub fn whole_group(text: &[char]) -> bool {
    let mut depth = 0i64;
    for (index, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth == 0 {
            return index == text.len() - 1 && index > 0;
        }
    }
    false
}

/// `negate(condition)`: invert a single top-level comparison (`None`: not one this can invert). A condition that is
/// already one negated group (`!(a <= b)`) is inverted by dropping the `!`. The result can be empty (`!()`).
pub fn negate(condition: &[char]) -> Option<Text> {
    let group_text = strip(condition);
    if group_text.first() == Some(&'!') && lstrip(&group_text[1..]).first() == Some(&'(') {
        let inner = lstrip(&group_text[1..]);
        if whole_group(inner) {
            return Some(strip(slice(inner, 1, inner.len() - 1)).to_vec());
        }
    }
    let mut depth = 0i64;
    let tokens = re(r"[()]|->|<<|>>|==|!=|<=|>=|<|>|&&|\|\||[=?:;]");
    let compare = re(r"&&|\|\||==|!=|<=|>=|[<>]");
    for m in tokens.find_all(condition) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        let token: String = condition[a..b].iter().collect();
        if token == "(" {
            depth += 1;
        } else if token == ")" {
            depth -= 1;
        } else if depth == 0 {
            if token == "->" {
                continue;
            }
            if ["&&", "||", "<<", ">>", "=", "?", ":", ";"].contains(&token.as_str()) {
                return None;
            }
            let lhs = strip(&condition[..a]);
            let rhs = strip(&condition[b..]);
            if lhs.is_empty() || rhs.is_empty() || compare.search(rhs, 0).is_some() {
                return None;
            }
            let inverse = match token.as_str() {
                "==" => "!=",
                "!=" => "==",
                "<=" => ">",
                ">=" => "<",
                "<" => ">=",
                _ => "<=",
            };
            let mut out = lhs.to_vec();
            out.push(' ');
            out.extend(inverse.chars());
            out.push(' ');
            out.extend_from_slice(rhs);
            return Some(out);
        }
    }
    None
}

/// `redundant_jump(body, arm_start, arm_end, branch_end)`: only delete a sole terminal jump over closing if/else blocks.
/// Gives the two deletions `[(start, end, ''), (start, end, '')]`, or `None`.
pub fn redundant_jump(body: &[char], arm_start: usize, arm_end: usize, branch_end: usize) -> Option<Vec<Edit>> {
    let jump = re(&format!(r"\bgoto\s+({IDENT})\s*;\s*}}$")).search(slice(body, arm_start, arm_end), 0)?;
    let arm = slice(body, arm_start, arm_end);
    let label = group(arm, &jump, 1).to_vec();
    let word = format!(r"\b{}\b", escape(&label).iter().collect::<String>());
    if re(&word).find_all(body).len() != 2 {
        return None;
    }
    let after = slice_from(body, branch_end);
    let target = re(&format!(r"\b{}\s*:", escape(&label).iter().collect::<String>())).search(after, 0)?;
    let target_start = branch_end + target[0].unwrap();
    if !slice(body, branch_end, target_start).iter().all(|&c| py_isspace(c) || c == '}') {
        return None;
    }
    // Each crossed enclosing block must be an if/else, never a loop or switch.
    let mut stack: Vec<(usize, bool)> = vec![];
    let mut safe: BTreeSet<usize> = BTreeSet::new();
    let else_end = re(r"\belse$");
    let if_end = re(r"\bif\s*$");
    for (pos, &ch) in body[..target_start.min(body.len())].iter().enumerate() {
        if ch == '{' {
            let prefix = rstrip(&body[..pos]);
            let mut allowed = else_end.search(prefix, 0).is_some();
            if prefix.last() == Some(&')') {
                let mut depth = 1i64;
                let mut start = prefix.len() as isize - 2;
                while start >= 0 && depth != 0 {
                    depth += (prefix[start as usize] == ')') as i64 - (prefix[start as usize] == '(') as i64;
                    start -= 1;
                }
                allowed = if_end.search(slice(prefix, 0, (start + 1) as usize), 0).is_some();
            }
            stack.push((pos, allowed));
        } else if ch == '}' {
            if let Some((_, allowed)) = stack.pop() {
                if allowed {
                    safe.insert(pos);
                }
            }
        }
    }
    for (i, &ch) in slice(body, branch_end, target_start).iter().enumerate() {
        if ch == '}' && !safe.contains(&(branch_end + i)) {
            return None;
        }
    }
    let jump_start = arm_start + jump[0].unwrap();
    let semicolon = group(arm, &jump, 0).iter().position(|&c| c == ';').unwrap();
    Some(vec![
        (jump_start, jump_start + semicolon + 1, vec![]),
        (target_start, branch_end + target[1].unwrap(), vec![]),
    ])
}

fn contains_text(hay: &[char], needle: &str) -> bool {
    contains(hay, needle)
}

/// `variants(source, name, debug_lines=False)`: `[(family, new_source)]`, at most 44 candidates of the families
/// `branch_orientation`, `typed_temporary`, `source_lines` and those of the sibling modules, in Python's order.
/// `Err(Ni)`: `m2cfix.stack_array` handed over.
pub fn variants(source: &[char], name: &[char], debug_lines: bool) -> R<Vec<(String, Text)>> {
    let Some(span_) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(open) = slice(&clean, span_.0, span_.1).iter().position(|&c| c == '{') else { return Ok(vec![]) };
    let opening = span_.0 + open;
    if clean[opening..span_.1.min(clean.len())].contains(&'#') {
        return Ok(vec![]);
    }
    let body: &[char] = slice(&clean, opening, span_.1);
    let mut result: Vec<(String, Text)> = vec![];
    let src_slice = |a: usize, b: usize| slice(source, opening + a, opening + b).to_vec();
    let mut add = |result: &mut Vec<(String, Text)>, family: &str, edits: Vec<Edit>| {
        let mut sorted = edits;
        sorted.sort();
        sorted.reverse();
        let shifted: Vec<Edit> = sorted.into_iter().map(|(a, b, r)| (opening + a, opening + b, r)).collect();
        let text = splice(source.to_vec(), &shifted);
        if text != source && !result.iter().any(|(_, v)| *v == text) {
            result.push((family.to_string(), text));
        }
    };

    // Swap braced branches and negate the comparison; no dangling-else reconstruction.
    let mut branches: Vec<(usize, Vec<Edit>)> = vec![];
    let arm_open = re(r"\s*\{");
    let else_open = re(r"\s*else\s*\{");
    for m in re(r"\bif\s*\(").find_all(body) {
        let m_end = m[1].unwrap();
        let Some(end) = close_paren(body, m_end - 1) else { continue };
        let Some(arm) = arm_open.match_at(slice_from(body, end), 0) else { continue };
        let a = end + arm[1].unwrap() - 1;
        let b = close(body, a, '{', '}');
        let other = match b {
            Some(b) if b != 0 => else_open.match_at(slice_from(body, b), 0),
            _ => None,
        };
        let Some(other) = other else { continue };
        let b = b.unwrap();
        let c = b + other[1].unwrap() - 1;
        let d = close(body, c, '{', '}');
        let cond = slice(body, m_end, end - 1);
        let newcond = negate(cond);
        let (Some(d), Some(newcond)) = (d, newcond) else { continue };
        if newcond.is_empty() {
            continue;
        }
        let edits: Vec<Edit> = vec![(m_end, end - 1, newcond.clone()), (a, b, src_slice(c, d)), (c, d, src_slice(a, b))];
        for (arm_start, arm_end) in [(a, b), (c, d)] {
            if let Some(cleanup) = redundant_jump(body, arm_start, arm_end, d) {
                add(&mut result, "branch_orientation", cleanup.clone());
                // Remove the jump within its swapped arm; never overlap edit ranges.
                let (x, y) = (cleanup[0].0, cleanup[0].1);
                let mut arm_a = src_slice(a, b);
                let mut arm_c = src_slice(c, d);
                let target = if arm_start == a { &mut arm_a } else { &mut arm_c };
                let mut shortened = slice(target, 0, x - arm_start).to_vec();
                shortened.extend_from_slice(slice_from(target, y - arm_start));
                *target = shortened;
                add(
                    &mut result,
                    "branch_orientation",
                    vec![(m_end, end - 1, newcond.clone()), (a, b, arm_c), (c, d, arm_a), cleanup[1].clone()],
                );
            }
        }
        branches.push((b - a + d - c, edits));
    }
    branches.sort_by_key(|item| item.0); // stable, as `sorted` is
    for (_, edits) in branches.into_iter().take(12) {
        add(&mut result, "branch_orientation", edits);
    }

    for candidate in temporary_repairs::variants(source, name) {
        if !result.iter().any(|(_, v)| *v == candidate) {
            result.push(("typed_temporary".to_string(), candidate));
        }
    }

    // Narrow stores: introduce a same-width local in the existing block rather than retain an inline cast.
    let store = re(&format!(
        r"(\*\s*\(\s*([su](?:8|16)|unsigned\s+(?:char|short))\s*\*\s*\)\s*{IDENT})\s*=\s*([^;{{}}]+);"
    ));
    for m in store.find_all(body).into_iter().take(2) {
        let rhs_span = span(&m, 3);
        let mut rhs = strip(slice(source, opening + rhs_span.0, opening + rhs_span.1)).to_vec();
        let t = group(body, &m, 2).to_vec();
        let cast = re(&format!(r"^\(\s*{}\s*\)\s*", escape(&t).iter().collect::<String>()));
        if let Some(c) = cast.match_at(&rhs, 0) {
            rhs = rhs[c[1].unwrap()..].to_vec();
        }
        let variable = "__repair_narrow";
        if contains_text(&clean, variable) {
            continue;
        }
        let lhs_span = span(&m, 1);
        let lhs = slice(source, opening + lhs_span.0, opening + lhs_span.1);
        let text = format!(
            "{{ {} {variable} = {}; {} = {variable}; }}",
            t.iter().collect::<String>(),
            rhs.iter().collect::<String>(),
            lhs.iter().collect::<String>()
        );
        add(&mut result, "typed_temporary", vec![(m[0].unwrap(), m[1].unwrap(), cs(&text))]);
    }

    // Hoist a dereferenced argument immediately ahead of a preceding simple store. Never cross
    // another call or control-flow statement, and retain the typed load exactly as submitted.
    let call = re(&format!(r"(\b{IDENT}\s*=\s*{IDENT}\s*;)\s*\b{IDENT}\s*\("));
    let typed_re = re(&format!(r"\*\s*\(\s*({TYPE})\s*\*\s*\)"));
    let busy = re(&format!(r"\+\+|--|\bvolatile\b|\b{IDENT}\s*\("));
    for m in call.find_all(body).into_iter().take(2) {
        let (m_start, m_end) = (m[0].unwrap(), m[1].unwrap());
        let Some(end) = close_paren(body, m_end - 1) else { continue };
        let expr = strip(slice(source, opening + m_end, opening + end - 1)).to_vec();
        let Some(typed) = typed_re.match_at(&expr, 0) else { continue };
        if expr.contains(&',') || busy.search(slice(body, m_end, end - 1), 0).is_some() {
            continue;
        }
        let var = "__repair_argument";
        if contains_text(&clean, var) {
            continue;
        }
        let typed_text: String = group(&expr, &typed, 1).iter().collect();
        let expr_text: String = expr.iter().collect();
        add(
            &mut result,
            "typed_temporary",
            vec![
                (1, 1, cs(&format!("\n{typed_text} {var};\n"))),
                (m_start, m_start, cs(&format!("{var} = {expr_text};\n"))),
                (m_end, end - 1, cs(var)),
            ],
        );
        // Reuse an already declared compatible local when it has not been used yet and is
        // assigned again before its later uses. This also keeps old C89 compilers happy.
        let type_pattern = escape(&cs(&typed_text)).iter().collect::<String>().replace("\\ ", r"\s*");
        let before = slice(body, 0, m_start);
        for decl in re(&format!(r"{type_pattern}\s*({IDENT})\s*;")).find_all(before) {
            let local: Text = group(before, &decl, 1).to_vec();
            let word = format!(r"\b{}\b", escape(&local).iter().collect::<String>());
            if re(&word).find_all(before).len() != 1 {
                continue;
            }
            let rest = slice_from(body, end);
            if let Some(next_use) = re(&word).search(rest, 0) {
                if re(r"\s*=").match_at(slice_from(body, end + next_use[1].unwrap()), 0).is_some() {
                    let local_text: String = local.iter().collect();
                    add(
                        &mut result,
                        "typed_temporary",
                        vec![
                            (m_start, m_start, cs(&format!("{local_text} = {expr_text};\n"))),
                            (m_end, end - 1, local),
                        ],
                    );
                    break;
                }
            }
        }
    }

    if debug_lines {
        // Imported build flags are not known here: callers leave this phase off until per-file
        // invocation metadata is available. This text-only phase preserves/debug-label experiments.
        let assignment = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*(0x[0-9a-fA-F]+|\d+)\s*;[ \t]*\n"));
        for m in assignment.find_all(body).into_iter().take(2) {
            let (m_start, m_end) = (m[0].unwrap(), m[1].unwrap());
            let suffix = slice_from(body, m_end);
            let ident = escape(group(body, &m, 1)).iter().collect::<String>();
            let use_ = re_m(&format!(r"^[ \t]*[^;{{}}\n]+\*\s*{ident}\s*;")).search(suffix, 0);
            if let Some(use_) = use_ {
                let use_start = use_[0].unwrap();
                if re(&format!(r"[{{}}]|\b{ident}\b")).search(slice(suffix, 0, use_start), 0).is_none() {
                    let at = m_end + use_start;
                    let mut statement = strip(slice(source, opening + m_start, opening + m_end)).to_vec();
                    statement.push(' ');
                    add(&mut result, "source_lines", vec![(m_start, m_end, vec![]), (at, at, statement)]);
                }
            }
        }
        // Debug line boundaries can affect branch delay-slot scheduling without changing tokens.
        for m in re(r";[ \t]*\n[ \t]*(?=\}\s*else\b)").find_all(body).into_iter().take(4) {
            add(&mut result, "source_lines", vec![(m[0].unwrap(), m[1].unwrap(), cs("; "))]);
        }
        // Join/split adjacent statement lines without changing token order.
        for m in re(&format!(r";[ \t]*\n[ \t]*(?={IDENT}\s*=)")).find_all(body).into_iter().take(2) {
            add(&mut result, "source_lines", vec![(m[0].unwrap(), m[1].unwrap(), cs("; "))]);
        }
    }
    for (family, candidate) in expression_locals::variants(source, name) {
        if !result.iter().any(|(_, v)| *v == candidate) {
            result.push((family, candidate));
        }
    }
    for canonical in [false, true] {
        if let Some(candidate) = m2cfix::stack_array(source, name, canonical)? {
            if !candidate.is_empty() {
                result.push(("stack_array".to_string(), candidate));
            }
        }
    }
    for candidate in loop_repairs::variants(source, name) {
        result.push(("loop_induction".to_string(), candidate));
    }
    result.extend(value_repairs::variants(source, name));
    for candidate in call_result_repairs::variants(source, name) {
        result.push(("call_result_inline".to_string(), candidate));
    }
    result.truncate(44);
    Ok(result)
}

/// Answers `moddiff` lines (see `fmt.rs`). `close` and `redundant_jump` with a negative index stay with the Python.
pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let ni = || "ni".to_string();
    Some(match name {
        "pattern_repairs._close" | "pattern_repairs.close" => {
            let (start, l, r) = (int(a[1]), text(a[2]), text(a[3]));
            if start < 0 || l.len() != 1 || r.len() != 1 {
                ni()
            } else {
                opt(close(&text(a[0]), start as usize, l[0], r[0]), i)
            }
        }
        "pattern_repairs._whole_group" => b(whole_group(&text(a[0]))),
        "pattern_repairs.negate" => opt(negate(&text(a[0])), |x| s(&x)),
        "pattern_repairs.redundant_jump" => {
            let (x, y, z) = (int(a[1]), int(a[2]), int(a[3]));
            if x < 0 || y < 0 || z < 0 {
                ni()
            } else {
                opt(redundant_jump(&text(a[0]), x as usize, y as usize, z as usize), |v| {
                    list(&v, |(p, q, r)| tuple(&[p.to_string(), q.to_string(), s(r)]))
                })
            }
        }
        "pattern_repairs.variants" => match variants(&text(a[0]), &text(a[1]), boolean(a[2])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(_) => ni(),
        },
        _ => return None,
    })
}

#[cfg(test)]
mod blank_tail_tests {
    use super::*;

    #[test]
    fn blank_tail_finds_what_the_regex_finds() {
        for text in ["x  ", "x\t \n", "x\n", "", "x\n  ", "  \n\n", "  ", "\n", "a \n b\t"] {
            let t = cs(text);
            assert_eq!(blank_tail(&t), re(r"[ \t]*$").search(&t, 0).unwrap(), "{text:?}");
        }
    }
}
