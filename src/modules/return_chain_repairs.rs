//! Rust-only repair: four statement shapes of a KMC GCC 2.7.2 `-O1` neighbour classifier (a 1,612-instruction
//! track-piece function with no frame), each a step of its 19815 -> 0 match the permuter had no form of.
//!
//! - `return_tail_else_chain`: a run of sibling `if (c) { ...; return x; }` blocks followed by `return r;`, joined
//!   into one `else if` chain whose arms drop their own trailing `return r;`, so they fall out to the shared one.
//!   Each `return r;` is its own `r = ...; goto end` until cross-jumping; written once, every arm's exit is the
//!   function's last block and reorg takes its `move $v0, $zero` into the branches' delay slots (2075 -> 690).
//! - `guard_conjunct_return`: `if (!a) return z; return b ? k : z;` as `if (a && b) return k; return z;`. The
//!   conditional expression compiles to a store-flag tail (`negu; andi`) that the early return jumps around; the `&&`
//!   form tests `a` into `$v1` and returns through the shared `return z` (3235 -> 2075).
//! - `disjunct_tail_else_if`: `if (a || b || c) X else Y` as `if (a || b) X else if (!c) Y else X`. The label the
//!   copied arm makes stops cse from reusing what the earlier tests computed (a sign-extended byte) in the last
//!   test's block, so the table index re-extends the variable as the target does; cross-jumping merges the two `X`
//!   arms again (690 -> 110 with the arms in that order).
//! - `return_choice_branches`: `return c ? k1 : k2;` between two nonzero constants as `{ if (c) return k1; return k2; }`.
//!   The conditional expression is a set into a temporary and one return; the target branches to two returns, and the
//!   three range tests feeding it share one tail (12995 -> 6005). A choice with a zero arm is left alone: that one is
//!   the target's `negu; andi` store-flag tail.
//! - `assigned_char_param_widen`: a `s8`/`u8`/`s16`/`u16` parameter the body assigns, declared `s32`/`u32` with its
//!   compares cast back to the narrow type. A narrow parameter that is assigned gets a second pseudo copied from the
//!   promoted one, and cse rewrites the assignment's operand to the incoming register, keeping `$a0` live: the target
//!   copies the argument once and reuses `$a0` (110 -> 0).
use super::integer_repair_support::view;
use super::pattern_repairs::negate;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "return_chain_repairs",
    families: &[
        "return_tail_else_chain",
        "guard_conjunct_return",
        "disjunct_tail_else_if",
        "return_choice_branches",
        "assigned_char_param_widen",
    ],
    needs: &["source", "name"],
    order: 161,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 12;

type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn skip_ws(t: &[char], mut i: usize, end: usize) -> usize {
    while i < end && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The index just past the bracket closing the one at `i`.
fn close_at(t: &[char], i: usize, end: usize) -> Option<usize> {
    let (open, shut) = match t.get(i)? {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        '[' => ('[', ']'),
        _ => return None,
    };
    let mut depth = 0i64;
    let mut k = i;
    while k < end {
        if t[k] == open {
            depth += 1;
        } else if t[k] == shut {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
        k += 1;
    }
    None
}

fn word_at(t: &[char], i: usize, end: usize, w: &str) -> bool {
    let n = w.chars().count();
    i + n <= end && s(&t[i..i + n]) == w && (i + n == end || !is_word(t[i + n])) && (i == 0 || !is_word(t[i - 1]))
}

/// One statement starting at `i` (after whitespace): its end (just past it).
fn statement_end(t: &[char], i: usize, end: usize) -> Option<usize> {
    if i >= end {
        return None;
    }
    if t[i] == '{' {
        return close_at(t, i, end);
    }
    if t[i] == ';' {
        return Some(i + 1);
    }
    if word_at(t, i, end, "if") {
        let p = skip_ws(t, i + 2, end);
        let c = close_at(t, p, end)?;
        let body = skip_ws(t, c, end);
        let mut stop = statement_end(t, body, end)?;
        let after = skip_ws(t, stop, end);
        if word_at(t, after, end, "else") {
            let e = skip_ws(t, after + 4, end);
            stop = statement_end(t, e, end)?;
        }
        return Some(stop);
    }
    for w in ["while", "for", "switch"] {
        if word_at(t, i, end, w) {
            let p = skip_ws(t, i + w.len(), end);
            let c = close_at(t, p, end)?;
            return statement_end(t, skip_ws(t, c, end), end);
        }
    }
    if word_at(t, i, end, "do") {
        let body = skip_ws(t, i + 2, end);
        let stop = statement_end(t, body, end)?;
        let w = skip_ws(t, stop, end);
        if !word_at(t, w, end, "while") {
            return None;
        }
        let p = skip_ws(t, w + 5, end);
        let c = close_at(t, p, end)?;
        let semi = skip_ws(t, c, end);
        return if t.get(semi) == Some(&';') { Some(semi + 1) } else { None };
    }
    // a label `name:` (not `::`) stands alone
    let mut k = i;
    while k < end && is_word(t[k]) {
        k += 1;
    }
    if k > i {
        let j = skip_ws(t, k, end);
        if t.get(j) == Some(&':') && t.get(j + 1) != Some(&':') && !word_at(t, i, end, "default") && !word_at(t, i, end, "case") {
            return Some(j + 1);
        }
    }
    let mut depth = 0i64;
    let mut k = i;
    while k < end {
        match t[k] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ';' if depth == 0 => return Some(k + 1),
            _ => {}
        }
        k += 1;
    }
    None
}

/// The statements of a block whose contents run from `a` to `b`: `(start, end)` pairs, `None` when one does not parse.
fn statements(t: &[char], a: usize, b: usize) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![];
    let mut i = skip_ws(t, a, b);
    while i < b {
        let e = statement_end(t, i, b)?;
        out.push((i, e));
        i = skip_ws(t, e, b);
    }
    Some(out)
}

/// Every braced block in `[a, b)`, as the span of its contents.
fn blocks(t: &[char], a: usize, b: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for i in a..b {
        if t[i] == '{' {
            if let Some(e) = close_at(t, i, b) {
                out.push((i + 1, e - 1));
            }
        }
    }
    out
}

/// `if (cond) { body }` with no `else`: (condition span inside the parens, body contents span).
fn plain_if(t: &[char], st: (usize, usize)) -> Option<((usize, usize), (usize, usize))> {
    let (a, b) = st;
    if !word_at(t, a, b, "if") {
        return None;
    }
    let p = skip_ws(t, a + 2, b);
    let c = close_at(t, p, b)?;
    let body = skip_ws(t, c, b);
    if t.get(body) != Some(&'{') {
        return None;
    }
    let be = close_at(t, body, b)?;
    if skip_ws(t, be, b) != b {
        return None; // an else follows
    }
    Some(((p + 1, c - 1), (body + 1, be - 1)))
}

fn squash(t: &[char]) -> String {
    let mut out = String::new();
    let mut space = false;
    for &c in t {
        if c.is_whitespace() {
            space = true;
        } else {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        }
    }
    out
}

fn is_return(t: &[char], st: (usize, usize)) -> bool {
    word_at(t, st.0, st.1, "return")
}

fn apply(source: &[char], mut edits: Vec<Edit>) -> Text {
    edits.sort_by(|x, y| y.0.cmp(&x.0));
    let mut out = source.to_vec();
    for (a, b, r) in edits {
        out.splice(a..b, r);
    }
    out
}

fn return_tail_else_chain(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Text> {
    let mut runs: Vec<Vec<Edit>> = vec![];
    let mut all_blocks = vec![(opening + 1, end - 1)];
    all_blocks.extend(blocks(clean, opening + 1, end - 1));
    for (a, b) in all_blocks {
        let Some(sts) = statements(clean, a, b) else { continue };
        let mut i = 0;
        while i < sts.len() {
            let mut j = i;
            while j < sts.len() {
                let Some((_, body)) = plain_if(clean, sts[j]) else { break };
                let Some(inner) = statements(clean, body.0, body.1) else { break };
                if inner.last().map(|x| is_return(clean, *x)) != Some(true) {
                    break;
                }
                j += 1;
            }
            if j - i >= 2 {
                let follow = sts.get(j).filter(|x| is_return(clean, **x)).map(|x| squash(&clean[x.0..x.1]));
                let mut edits: Vec<Edit> = vec![];
                for k in i..j {
                    if k > i {
                        edits.push((sts[k - 1].1, sts[k].0, cs(" else ")));
                    }
                    let (_, body) = plain_if(clean, sts[k]).unwrap();
                    let inner = statements(clean, body.0, body.1).unwrap();
                    let last = *inner.last().unwrap();
                    if inner.len() >= 2 && follow.as_deref() == Some(squash(&clean[last.0..last.1]).as_str()) {
                        let prev = inner[inner.len() - 2].1;
                        edits.push((prev, last.1, vec![]));
                    }
                }
                runs.push(edits);
                i = j;
            } else {
                i += 1;
            }
        }
    }
    let mut out = vec![];
    for r in runs.iter().take(LIMIT) {
        out.push(apply(source, r.clone()));
    }
    if runs.len() > 1 {
        out.push(apply(source, runs.concat()));
    }
    out
}

/// `if (n) return z;` or `if (n) { return z; }`: (condition, returned expression).
fn guard_return(t: &[char], st: (usize, usize)) -> Option<(Text, Text)> {
    let (a, b) = st;
    if !word_at(t, a, b, "if") {
        return None;
    }
    let p = skip_ws(t, a + 2, b);
    let c = close_at(t, p, b)?;
    let mut body = skip_ws(t, c, b);
    let mut stop = b;
    if t.get(body) == Some(&'{') {
        stop = close_at(t, body, b)? - 1;
        body = skip_ws(t, body + 1, stop);
    }
    let inner = statements(t, body, stop)?;
    if inner.len() != 1 || !is_return(t, inner[0]) || statement_end(t, body, stop) != Some(inner[0].1) {
        return None;
    }
    let after = skip_ws(t, inner[0].1, b);
    if after != b && !(t.get(after) == Some(&'}') && skip_ws(t, after + 1, b) == b) {
        return None;
    }
    let r = &t[inner[0].0 + 6..inner[0].1 - 1];
    Some((t[p + 1..c - 1].to_vec(), squash(r).chars().collect()))
}

/// `return b ? k : z;` split at its top-level `?` and `:`.
fn return_choice(t: &[char], st: (usize, usize)) -> Option<(Text, Text, Text)> {
    if !is_return(t, st) {
        return None;
    }
    let e = &t[st.0 + 6..st.1 - 1];
    let (mut q, mut colon, mut depth) = (None, None, 0i64);
    for (k, &c) in e.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '?' if depth == 0 => {
                if q.is_some() {
                    return None;
                }
                q = Some(k)
            }
            ':' if depth == 0 && q.is_some() => {
                if colon.is_some() {
                    return None;
                }
                colon = Some(k)
            }
            _ => {}
        }
    }
    let (q, colon) = (q?, colon?);
    Some((squash(&e[..q]).chars().collect(), squash(&e[q + 1..colon]).chars().collect(), squash(&e[colon + 1..]).chars().collect()))
}

fn has_top_level(t: &[char], ops: &[&str]) -> bool {
    let mut depth = 0i64;
    for k in 0..t.len() {
        match t[k] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth == 0 => {
                for op in ops {
                    let n = op.chars().count();
                    if k + n <= t.len() && s(&t[k..k + n]) == *op {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

fn guard_conjunct_return(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Text> {
    let mut out = vec![];
    let mut all_blocks = vec![(opening + 1, end - 1)];
    all_blocks.extend(blocks(clean, opening + 1, end - 1));
    let mut every: Vec<(&str, Edit)> = vec![];
    for (a, b) in all_blocks {
        let Some(sts) = statements(clean, a, b) else { continue };
        for w in sts.windows(2) {
            let Some((n, z)) = guard_return(clean, w[0]) else { continue };
            let Some((cond, k, z2)) = return_choice(clean, w[1]) else { continue };
            if z != z2 || squash(&k) == squash(&z) {
                continue;
            }
            let Some(mut pos) = negate(&n) else { continue };
            if has_top_level(&pos, &["||", "?"]) {
                pos = format!("({})", s(&pos)).chars().collect();
            }
            let mut c2 = cond.clone();
            if has_top_level(&c2, &["||", "?"]) {
                c2 = format!("({})", s(&c2)).chars().collect();
            }
            let mut line = w[1].0;
            while line > 0 && clean[line - 1] != '\n' {
                line -= 1;
            }
            let indent = s(&source[line..w[1].0]);
            let indent = if indent.trim().is_empty() { indent } else { String::new() };
            let text = format!("if ({} && {}) return {};\n{}return {};", s(&pos), s(&c2), s(&k), indent, s(&z));
            let edit = (w[0].0, w[1].1, text.chars().collect());
            out.push(apply(source, vec![edit.clone()]));
            // the guard's own comparison: sites written the same way are offered together too
            let op = [" >= ", " <= ", " == ", " != ", " < ", " > "].iter().find(|o| s(&n).contains(**o)).copied().unwrap_or("");
            every.push((op, edit));
        }
    }
    out.truncate(LIMIT);
    let mut ops: Vec<&str> = every.iter().map(|(o, _)| *o).collect();
    ops.dedup();
    if ops.len() > 1 {
        let mut seen = vec![];
        for (o, _) in &every {
            if seen.contains(o) {
                continue;
            }
            seen.push(*o);
            let group: Vec<Edit> = every.iter().filter(|(x, _)| x == o).map(|(_, e)| e.clone()).collect();
            if group.len() > 1 {
                out.push(apply(source, group));
            }
        }
    }
    if every.len() > 1 {
        out.push(apply(source, every.into_iter().map(|(_, e)| e).collect()));
    }
    out
}

/// The top-level `||` operands of a condition.
fn disjuncts(t: &[char]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let (mut depth, mut start, mut k) = (0i64, 0usize, 0usize);
    while k < t.len() {
        match t[k] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '|' if depth == 0 && t.get(k + 1) == Some(&'|') => {
                out.push((start, k));
                start = k + 2;
                k += 1;
            }
            '?' if depth == 0 => return vec![],
            _ => {}
        }
        k += 1;
    }
    out.push((start, t.len()));
    out
}

/// An arm that is one statement, braced or not: the statement's span.
fn single_arm(t: &[char], i: usize, b: usize) -> Option<((usize, usize), usize)> {
    if t.get(i) == Some(&'{') {
        let e = close_at(t, i, b)?;
        let sts = statements(t, i + 1, e - 1)?;
        if sts.len() != 1 || word_at(t, sts[0].0, sts[0].1, "if") {
            return None;
        }
        return Some((sts[0], e));
    }
    let e = statement_end(t, i, b)?;
    if word_at(t, i, b, "if") || t[i] == '{' {
        return None;
    }
    Some(((i, e), e))
}

fn disjunct_tail_else_if(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Text> {
    let mut out = vec![];
    let mut every: Vec<Edit> = vec![];
    let mut i = opening + 1;
    while i < end - 1 {
        if !word_at(clean, i, end, "if") {
            i += 1;
            continue;
        }
        let try_one = || -> Option<Edit> {
            let p = skip_ws(clean, i + 2, end);
            let c = close_at(clean, p, end)?;
            let cond = &clean[p + 1..c - 1];
            let parts = disjuncts(cond);
            if parts.len() < 2 {
                return None;
            }
            let then_at = skip_ws(clean, c, end);
            let (x, then_end) = single_arm(clean, then_at, end)?;
            let e = skip_ws(clean, then_end, end);
            if !word_at(clean, e, end, "else") {
                return None;
            }
            let else_at = skip_ws(clean, e + 4, end);
            let (y, else_end) = single_arm(clean, else_at, end)?;
            let last = parts[parts.len() - 1];
            let last_text: Text = squash(&cond[last.0..last.1]).chars().collect();
            let neg = negate(&last_text).unwrap_or_else(|| format!("!({})", s(&last_text)).chars().collect());
            let head = squash(&cond[..parts[parts.len() - 2].1]);
            let mut line = i;
            while line > 0 && clean[line - 1] != '\n' {
                line -= 1;
            }
            let indent = s(&source[line..i]);
            let indent = if indent.trim().is_empty() { indent } else { String::new() };
            let xs = s(&source[x.0..x.1]);
            let ys = s(&source[y.0..y.1]);
            let text = format!(
                "if ({head}) {{\n{indent}    {xs}\n{indent}}} else if ({}) {{\n{indent}    {ys}\n{indent}}} else {{\n{indent}    {xs}\n{indent}}}",
                s(&neg)
            );
            Some((i, else_end, text.chars().collect()))
        };
        if let Some(edit) = try_one() {
            out.push(apply(source, vec![edit.clone()]));
            i = edit.1;
            every.push(edit);
        } else {
            i += 2;
        }
    }
    out.truncate(LIMIT);
    if every.len() > 1 {
        out.push(apply(source, every));
    }
    out
}

fn is_nonzero_literal(t: &[char]) -> bool {
    let x = s(t);
    let x = x.trim().trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
    let v = if let Some(h) = x.strip_prefix("0x").or_else(|| x.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        x.parse::<i64>().ok()
    };
    matches!(v, Some(n) if n != 0)
}

fn return_choice_branches(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Text> {
    let mut edits: Vec<Edit> = vec![];
    let mut k = opening + 1;
    while k < end {
        if word_at(clean, k, end, "return") {
            if let Some(e) = statement_end(clean, k, end) {
                if let Some((c, a, b)) = return_choice(clean, (k, e)) {
                    if is_nonzero_literal(&a) && is_nonzero_literal(&b) {
                        let text = format!("{{ if ({}) return {}; return {}; }}", s(&c), s(&a), s(&b));
                        edits.push((k, e, text.chars().collect()));
                    }
                }
                k = e;
                continue;
            }
        }
        k += 1;
    }
    let mut out: Vec<Text> = edits.iter().take(LIMIT).map(|x| apply(source, vec![x.clone()])).collect();
    if edits.len() > 1 {
        out.push(apply(source, edits));
    }
    out
}

const NARROW: [(&str, &str, &str); 8] = [
    ("s8", "s32", "s8"),
    ("u8", "u32", "u8"),
    ("s16", "s32", "s16"),
    ("u16", "u32", "u16"),
    ("signed char", "s32", "signed char"),
    ("unsigned char", "u32", "unsigned char"),
    ("short", "s32", "short"),
    ("unsigned short", "u32", "unsigned short"),
];

/// Whether the mention at `at` sits under a cast to a narrow type: `(T)name` or `(T)(... name ...)`.
fn under_narrow_cast(t: &[char], at: usize, lo: usize) -> bool {
    let casts: Vec<String> = NARROW.iter().map(|(n, _, _)| format!("({n})")).collect();
    let ends_with_cast = |k: usize| {
        let mut j = k;
        while j > lo && t[j - 1].is_whitespace() {
            j -= 1;
        }
        casts.iter().any(|c| {
            let n = c.chars().count();
            j >= n + lo && s(&t[j - n..j]) == *c
        })
    };
    if ends_with_cast(at) {
        return true;
    }
    let mut depth = 0i64;
    let mut k = at;
    while k > lo {
        k -= 1;
        match t[k] {
            ')' => depth += 1,
            '(' => {
                if depth == 0 {
                    if ends_with_cast(k) {
                        return true;
                    }
                } else {
                    depth -= 1;
                }
            }
            ';' | '{' | '}' => return false,
            _ => {}
        }
    }
    false
}

fn assigned_char_param_widen(source: &[char], clean: &[char], name: &[char], opening: usize, end: usize) -> Vec<Text> {
    let mut out = vec![];
    // the parameter list: the parenthesis before the body's `{`
    let mut close_p = opening;
    while close_p > 0 && clean[close_p - 1] != ')' {
        close_p -= 1;
    }
    if close_p == 0 {
        return out;
    }
    let close_p = close_p - 1;
    let mut depth = 0i64;
    let mut open_p = close_p;
    loop {
        match clean[open_p] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        if open_p == 0 {
            return out;
        }
        open_p -= 1;
    }
    let head = s(&clean[..open_p]);
    if !head.trim_end().ends_with(&s(name)) {
        return out;
    }
    let mut start = open_p + 1;
    let params_end = close_p;
    let mut pieces = vec![];
    for k in open_p + 1..=params_end {
        if k == params_end || clean[k] == ',' {
            pieces.push((start, k));
            start = k + 1;
        }
    }
    for (pa, pb) in pieces {
        let text = squash(&clean[pa..pb]);
        let Some((ty, var)) = text.rsplit_once(' ') else { continue };
        if !var.chars().all(is_word) || var.is_empty() {
            continue;
        }
        let Some(&(_, wide, narrow)) = NARROW.iter().find(|(n, _, _)| *n == ty) else { continue };
        let v: Text = var.chars().collect();
        // every mention in the body
        let mut mentions = vec![];
        let mut k = opening + 1;
        while k + v.len() <= end {
            if clean[k..k + v.len()] == v[..] && !is_word(clean[k - 1]) && (k + v.len() == end || !is_word(clean[k + v.len()])) && clean[k - 1] != '.' && !(clean[k - 1] == '>' && clean[k - 2] == '-') {
                mentions.push(k);
                k += v.len();
            } else {
                k += 1;
            }
        }
        let mut assigned = false;
        let mut edits: Vec<Edit> = vec![];
        let mut ok = true;
        for &m in &mentions {
            let after = skip_ws(clean, m + v.len(), end);
            let rest: String = clean[after..(after + 3).min(end)].iter().collect();
            let before = {
                let mut j = m;
                while j > opening && clean[j - 1].is_whitespace() {
                    j -= 1;
                }
                s(&clean[j.saturating_sub(2)..j])
            };
            let is_assign = (rest.starts_with('=') && !rest.starts_with("=="))
                || ["+=", "-=", "*=", "/=", "&=", "|=", "^=", "++", "--"].iter().any(|o| rest.starts_with(o))
                || before.ends_with("++")
                || before.ends_with("--");
            if is_assign {
                assigned = true;
                continue;
            }
            if under_narrow_cast(clean, m, opening + 1) {
                continue;
            }
            let compares_after = ["==", "!=", "<=", ">="].iter().any(|o| rest.starts_with(o))
                || ((rest.starts_with('<') || rest.starts_with('>')) && !rest.starts_with("<<") && !rest.starts_with(">>") && !rest.starts_with("->"));
            let compares_before = ["==", "!=", "<=", ">="].iter().any(|o| before.ends_with(o))
                || ((before.ends_with('<') || before.ends_with('>')) && !before.ends_with("<<") && !before.ends_with(">>") && !before.ends_with("->"));
            if compares_after || compares_before {
                edits.push((m, m, format!("({narrow})").chars().collect()));
            } else {
                ok = false;
                break;
            }
        }
        if !ok || !assigned || edits.is_empty() {
            continue;
        }
        // the declaration's type
        let decl_text = s(&source[pa..pb]);
        let Some(type_at) = decl_text.find(ty.split(' ').next().unwrap()) else { continue };
        let type_end = decl_text[type_at..].rfind(var).map(|x| type_at + x);
        let Some(type_end) = type_end else { continue };
        let ta = pa + decl_text[..type_at].chars().count();
        let tb = pa + decl_text[..type_end].chars().count();
        edits.push((ta, tb, format!("{wide} ").chars().collect()));
        out.push(apply(source, edits));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    // `view`'s end can run past the closing brace (trailing blank lines): use the brace itself
    let Some(end) = close_at(&part.clean, part.opening, part.clean.len()) else { return vec![] };
    let mut out = vec![];
    let families: [(&str, Vec<Text>); 5] = [
        ("return_tail_else_chain", return_tail_else_chain(source, &part.clean, part.opening, end)),
        ("guard_conjunct_return", guard_conjunct_return(source, &part.clean, part.opening, end)),
        ("disjunct_tail_else_if", disjunct_tail_else_if(source, &part.clean, part.opening, end)),
        ("return_choice_branches", return_choice_branches(source, &part.clean, part.opening, end)),
        ("assigned_char_param_widen", assigned_char_param_widen(source, &part.clean, name, part.opening, end)),
    ];
    for (family, kids) in families {
        for t in kids {
            if t != source && !out.iter().any(|(_, x): &(Text, Text)| *x == t) {
                out.push((cs(family), t));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "return_chain_repairs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str, family: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().filter(|(f, _)| s(f) == family).map(|(_, t)| s(&t)).collect()
    }

    #[test]
    fn chains_return_blocks_and_drops_their_shared_return() {
        let src = "u8 f(u8 a, u8 b) {\n    if (a == 1) {\n        if (b) return 4;\n        return 0;\n    }\n    if (a == 2) {\n        if (b < 3) return 5;\n        return 0;\n    }\n    return 0;\n}\n";
        let k = kids(src, "return_tail_else_chain");
        assert_eq!(k.len(), 1, "{k:?}");
        assert_eq!(
            k[0],
            "u8 f(u8 a, u8 b) {\n    if (a == 1) {\n        if (b) return 4;\n    } else if (a == 2) {\n        if (b < 3) return 5;\n    }\n    return 0;\n}\n"
        );
    }

    #[test]
    fn keeps_a_different_return_and_needs_two_blocks() {
        let src = "u8 f(u8 a) {\n    if (a == 1) {\n        g();\n        return 7;\n    }\n    if (a == 2) {\n        g();\n        return 0;\n    }\n    return 0;\n}\n";
        let k = kids(src, "return_tail_else_chain");
        assert!(k[0].contains("        return 7;\n    } else if (a == 2) {\n        g();\n    }\n    return 0;"), "{}", k[0]);
        let one = "u8 f(u8 a) {\n    if (a == 1) {\n        g();\n        return 0;\n    }\n    return 0;\n}\n";
        assert!(kids(one, "return_tail_else_chain").is_empty());
    }

    #[test]
    fn folds_a_guard_into_the_conditional_return() {
        let src = "u8 f(u8 a, u8 b) {\n    if ((u8)(a - 0x1B) >= 5) return 0;\n    return (u8)(b - 0x16) < 5 ? 0x3C : 0;\n}\n";
        let k = kids(src, "guard_conjunct_return");
        assert_eq!(k, vec!["u8 f(u8 a, u8 b) {\n    if ((u8)(a - 0x1B) < 5 && (u8)(b - 0x16) < 5) return 0x3C;\n    return 0;\n}\n".to_string()]);
    }

    #[test]
    fn offers_guards_with_one_comparison_together() {
        let src = "u8 f(u8 a, u8 b, u8 c) {\n    if (c == 1) {\n        if ((u8)(a - 1) >= 5) return 0;\n        return (u8)(b - 2) < 5 ? 0x3C : 0;\n    }\n    if (c == 2) {\n        if ((u8)(a - 3) >= 5) return 0;\n        return (u8)(b - 4) < 5 ? 0x3C : 0;\n    }\n    if ((u8)(a - 5) < 5) return 0;\n    return (u8)(b - 6) >= 5 ? 0x3C : 0;\n}\n";
        let k = kids(src, "guard_conjunct_return");
        assert_eq!(k.len(), 5, "{k:?}");
        assert!(k[3].contains("if ((u8)(a - 1) < 5 && (u8)(b - 2) < 5) return 0x3C;") && k[3].contains("if ((u8)(a - 3) < 5 && (u8)(b - 4) < 5) return 0x3C;"));
        assert!(k[3].contains("if ((u8)(a - 5) < 5) return 0;"), "{}", k[3]);
    }

    #[test]
    fn splits_the_last_disjunct_into_its_own_arm() {
        let src = "u8 f(s8 x, s8 y) {\n    u8 p;\n    if (x < 0 || x >= 24 || T[y * 24 + x] == 0xFFFF) {\n        p = d->k;\n    } else {\n        p = P[y * 24 + x];\n    }\n    return p;\n}\n";
        let k = kids(src, "disjunct_tail_else_if");
        assert_eq!(k.len(), 1);
        assert!(k[0].contains("    if (x < 0 || x >= 24) {\n        p = d->k;\n    } else if (T[y * 24 + x] != 0xFFFF) {\n        p = P[y * 24 + x];\n    } else {\n        p = d->k;\n    }\n"), "{}", k[0]);
    }

    #[test]
    fn branches_a_choice_between_two_constants() {
        let src = "u8 f(u8 a, u8 b) {\n    if (b) return (u8)(a - 0x1B) < 5 ? 0x78 : 0x3C;\n    return a ? 0x3C : 0;\n}\n";
        let k = kids(src, "return_choice_branches");
        assert_eq!(k, vec!["u8 f(u8 a, u8 b) {\n    if (b) { if ((u8)(a - 0x1B) < 5) return 0x78; return 0x3C; }\n    return a ? 0x3C : 0;\n}\n".to_string()]);
    }

    #[test]
    fn widens_an_assigned_byte_parameter_and_casts_its_compares() {
        let src = "u8 f(s8 g) {\n    if (k != 3) {\n        g -= 0x2E;\n    }\n    if ((u8)g < 5 || (u8)(g - 0x16) < 0xA) return 1;\n    if (g == 0x2A) return 2;\n    return 0;\n}\n";
        let k = kids(src, "assigned_char_param_widen");
        assert_eq!(k.len(), 1);
        assert!(k[0].starts_with("u8 f(s32 g) {"), "{}", k[0]);
        assert!(k[0].contains("if ((s8)g == 0x2A) return 2;") && k[0].contains("(u8)(g - 0x16)"), "{}", k[0]);
        // a bare use the cast would change declines
        let bare = "u8 f(s8 g) {\n    g -= 1;\n    h(g);\n    return g == 3;\n}\n";
        assert!(kids(bare, "assigned_char_param_widen").is_empty());
        // an unassigned parameter is left alone
        let fixed = "u8 f(s8 g) {\n    return g == 3;\n}\n";
        assert!(kids(fixed, "assigned_char_param_widen").is_empty());
    }
}
