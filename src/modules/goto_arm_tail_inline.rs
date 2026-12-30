//! goto_arm_tail_inline.py: a `goto` to the tail of another switch arm, written as the statements it would run.
//! Public Python-named function: `variants(source, name)`. The Python's `_end_of_block` kernel and loop answer the same;
//! the loop is used. `Err(())` is where Python raises (`Pattern.match(string, None)` after an unclosed `else if (`).
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from, span, Edit};
use super::escape;
use crate::pyre::Regex;

type Text = Vec<char>;
const FAMILY: &str = "goto_arm_tail_inline";
const MAX_CHAIN: usize = 4;

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn label_re() -> Regex {
    re_m(&format!(r"(?:^|(?<=[;{{}}]))\s*({IDENT})\s*:(?!:)"))
}

fn goto_re() -> Regex {
    re(&format!(r"\bgoto\s+({IDENT})\s*;"))
}

fn goto_named(name: &str) -> Regex {
    re(&format!(r"\bgoto\s+{name}\s*;"))
}

/// `_end_of_block(clean, at, limit)`: the first unmatched `}` in `clean[at:limit]`.
pub fn end_of_block(clean: &[char], at: usize, limit: usize) -> Option<usize> {
    let mut depth = 0i64;
    for pos in at..limit.min(clean.len()) {
        if clean[pos] == '{' {
            depth += 1;
        } else if clean[pos] == '}' {
            if depth == 0 {
                return Some(pos);
            }
            depth -= 1;
        }
    }
    None
}

/// `_only_exit_follows(clean, at, limit)`.
fn only_exit_follows(clean: &[char], mut at: usize, limit: usize) -> Result<bool, ()> {
    let (ws, else_re, if_re, brace_re, break_re) = (re(r"\s*"), re(r"else\b"), re(r"\s*if\s*\("), re(r"\s*\{"), re(r"break\s*;"));
    while at < limit {
        let rest = ws.match_at(clean, at).unwrap()[1].unwrap();
        if clean.get(rest) == Some(&'}') {
            at = rest + 1;
        } else if else_re.match_at(clean, rest).is_some() {
            let mut after = Some(rest + 4);
            if let Some(pre) = if_re.match_at(clean, rest + 4) {
                after = close(clean, pre[1].unwrap() - 1, '(', ')');
            }
            let Some(a) = after else { return Err(()) };
            let Some(block) = brace_re.match_at(clean, a) else { return Ok(false) };
            if a == 0 {
                return Ok(false);
            }
            match close(clean, block[1].unwrap() - 1, '{', '}') {
                Some(e) if e != 0 => at = e,
                _ => return Ok(false),
            }
        } else {
            return Ok(break_re.match_at(clean, rest).is_some());
        }
    }
    Ok(false)
}

fn switch_opener(clean: &[char], part: &View, at: usize) -> Option<usize> {
    let mut depth = 0i64;
    let tail = re(r"\bswitch\s*\([^{}]*\)\s*$");
    let mut pos = at as isize - 1;
    while pos > part.opening as isize {
        let p = pos as usize;
        if clean[p] == '}' {
            depth += 1;
        } else if clean[p] == '{' {
            if depth == 0 {
                return if tail.search(slice(clean, part.opening, p), 0).is_some() { Some(p) } else { None };
            }
            depth -= 1;
        }
        pos -= 1;
    }
    None
}

fn break_target(clean: &[char], part: &View, at: usize) -> Option<usize> {
    let mut stack: Vec<usize> = vec![];
    let region = slice(clean, part.opening + 1, at);
    for brace in finditer(&re(r"[{}]"), region, 0, region.len()) {
        let b = brace[0].unwrap();
        if region[b] == '{' {
            stack.push(part.opening + 1 + b);
        } else if !stack.is_empty() {
            stack.pop();
        }
    }
    let tail = re(r"(?:\b(?:switch|for|while)\s*\([^{}]*\)|\bdo)\s*$");
    for &pos in stack.iter().rev() {
        if tail.search(slice(clean, part.opening.max(pos.saturating_sub(300)), pos), 0).is_some() {
            return Some(pos);
        }
    }
    None
}

fn labels(clean: &[char], part: &View) -> Vec<Vec<Option<usize>>> {
    finditer(&label_re(), clean, part.opening + 1, part.end)
}

/// `statements` as they stand at the `goto` at `start`, in braces where the `goto` is the whole body of an `if`, `else` or
/// loop: unbraced, only the first of them would be governed by it (`if (c) goto L;` must not become `if (c) g(); break;`).
fn placed(clean: &[char], part: &View, start: usize, statements: &[char]) -> Text {
    let mut copy = statements.to_vec();
    if !matches!(super::pattern_repairs::rstrip(slice(clean, part.opening, start)).last(), Some('{' | '}' | ';' | ':')) {
        copy.insert(0, ' ');
        copy.insert(0, '{');
        copy.extend([' ', '}']);
    }
    copy
}

/// Whether the `return` or `break` that ends the tail `clean[at..end]` is a statement of its own. `if (c) return;` ends the
/// tail for one path only, and the other runs what follows it, which the copy would leave behind.
fn leaves_always(clean: &[char], at: usize, end: usize) -> bool {
    let run = slice(clean, at, end);
    let Some(leave) = finditer(&re(r"\b(?:return|break)\b"), run, 0, run.len()).last().and_then(|m| m[0]) else { return false };
    matches!(super::pattern_repairs::rstrip(slice(run, 0, leave)).last(), None | Some(';' | ':' | '{' | '}'))
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Block {
    Loop,
    Switch,
    Other,
}

/// What the `{` at `opener` opens.
pub(crate) fn block_kind(clean: &[char], part: &View, opener: usize) -> Block {
    let head = super::pattern_repairs::rstrip(slice(clean, part.opening, opener));
    if re(r"\bdo$").search(head, 0).is_some() {
        return Block::Loop;
    }
    if head.last() != Some(&')') {
        return Block::Other;
    }
    let mut depth = 0i64;
    for pos in (0..head.len()).rev() {
        if head[pos] == ')' {
            depth += 1;
        } else if head[pos] == '(' {
            depth -= 1;
            if depth == 0 {
                let word = super::pattern_repairs::rstrip(slice(head, 0, pos));
                return if re(r"\b(?:for|while)$").search(word, 0).is_some() {
                    Block::Loop
                } else if re(r"\bswitch$").search(word, 0).is_some() {
                    Block::Switch
                } else {
                    Block::Other
                };
            }
        }
    }
    Block::Other
}

/// The `{`s open at `at`, the function's own first.
pub(crate) fn open_blocks(clean: &[char], part: &View, at: usize) -> Vec<usize> {
    let mut stack = vec![];
    for pos in part.opening..at.min(part.end) {
        match clean[pos] {
            '{' => stack.push(pos),
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack
}

/// The loop (or, for a `break`, switch) that a `break` or `continue` written at `at` leaves or repeats.
pub(crate) fn jump_target(clean: &[char], part: &View, at: usize, switches: bool) -> Option<usize> {
    open_blocks(clean, part, at).into_iter().rev().find(|&o| match block_kind(clean, part, o) {
        Block::Loop => true,
        Block::Switch => switches,
        Block::Other => false,
    })
}

/// Where control goes once the statement that ends at `at` has run: two places of the same answer run the same code next.
#[derive(PartialEq)]
pub(crate) enum Next {
    FunctionEnd,
    Again(usize),
    Break(usize),
    Continue(usize),
    Return(Text),
    Statement(usize),
}

pub(crate) fn next_after(clean: &[char], part: &View, mut at: usize) -> Option<Next> {
    let (ws, word) = (re(r"\s*"), re(r"(else|break|continue|return)\b"));
    let (if_re, brace_re) = (re(r"\s*if\s*\("), re(r"\s*\{"));
    let mut stack = open_blocks(clean, part, at);
    while at < clean.len() {
        let p = ws.match_at(clean, at)?[1]?;
        if clean.get(p) == Some(&'}') {
            let opener = stack.pop()?;
            if opener == part.opening {
                return Some(Next::FunctionEnd);
            }
            if block_kind(clean, part, opener) == Block::Loop {
                return Some(Next::Again(opener));
            }
            at = p + 1;
            continue;
        }
        let Some(m) = word.match_at(clean, p) else { return Some(Next::Statement(p)) };
        match string(group(clean, &m, 1)).as_str() {
            "else" => {
                let mut after = p + 4;
                if let Some(pre) = if_re.match_at(clean, after) {
                    after = close(clean, pre[1]? - 1, '(', ')')?;
                }
                let block = brace_re.match_at(clean, after)?;
                at = close(clean, block[1]? - 1, '{', '}').filter(|&e| e != 0)?;
            }
            "break" => return jump_target(clean, part, p, true).map(Next::Break),
            "continue" => return jump_target(clean, part, p, false).map(Next::Continue),
            _ => {
                let semi = (p..clean.len()).find(|&i| clean[i] == ';')?;
                return Some(Next::Return(clean[p..semi].iter().filter(|c| !c.is_whitespace()).copied().collect()));
            }
        }
    }
    None
}

/// Whether a loop's body is written without braces: what follows a statement in it is then not what is written after it.
fn has_unbraced_loop(clean: &[char], part: &View) -> bool {
    let region = slice(clean, part.opening, part.end);
    let bare_do = re(r"\bdo\b(?!\s*\{)");
    bare_do.search(region, 0).is_some()
        || finditer(&re(r"\b(?:for|while)\s*\("), region, 0, region.len()).iter().any(|m| {
            let Some(after) = m[1].and_then(|e| close(region, e - 1, '(', ')')) else { return true };
            !matches!(region[after..].iter().find(|c| !c.is_whitespace()), Some('{' | ';'))
        })
}

/// Whether the tail `clean[le..end]`, written over the `goto` at `hs..he`, is followed by what follows it at the label.
fn same_way_out(clean: &[char], part: &View, le: usize, end: usize, hs: usize, he: usize) -> bool {
    let run = slice(clean, le, end);
    for m in finditer(&re(r"\b(?:break|continue)\b"), run, 0, run.len()) {
        let Some(at) = m[0] else { return false };
        let switches = run[at] == 'b';
        let there = jump_target(clean, part, le + at, switches);
        if there.is_none() || there != jump_target(clean, part, hs, switches) {
            return false;
        }
    }
    if leaves_always(clean, le, end) && re(r"\b(?:return\b[^;{}]*|break\s*);\s*$").search(run, 0).is_some() {
        return true;
    }
    let there = next_after(clean, part, end);
    there.is_some() && there == next_after(clean, part, he)
}

fn is_keyword(t: &[char]) -> bool {
    string(t) == "default" || string(t) == "case"
}

fn falls_into_exit(source: &[char], clean: &[char], part: &View) -> Option<Text> {
    let mut edits: Vec<Edit> = vec![];
    let region = slice(clean, part.opening, part.end);
    let arm_re = re(r"\b(?:case\b|default\s*:)");
    let bad = re_m(&format!(r"[{{}}]|\b(?:goto|break|return|continue)\b|^\s*{IDENT}\s*:(?!:)"));
    let leave_re = re(r"(?:\s*(?:case\b[^:;{}]+|default\s*):)+\s*((?:return\b[^;{}]*|break\s*);)");
    let next_re = re(r"\s*(?:case\b|default\b|\})");
    let upto = slice(clean, 0, part.end);
    for label in labels(clean, part) {
        let (ls, le) = span(&label, 0);
        let name = group(clean, &label, 1);
        if is_keyword(name) {
            continue;
        }
        let Some(opener) = switch_opener(clean, part, ls) else { continue };
        let Some(arm) = arm_re.search(upto, le) else { continue };
        let arm_start = arm[0].unwrap();
        let run = slice(clean, le, arm_start);
        if super::csource::strip(run).is_empty()
            || super::pattern_repairs::rstrip(run).last() != Some(&';')
            || bad.search(run, 0).is_some()
        {
            continue;
        }
        let Some(leave) = leave_re.match_at(clean, arm_start) else { continue };
        let x = span(&leave, 1);
        let mut statements = super::csource::strip(slice(source, le, arm_start)).to_vec();
        statements.push(' ');
        statements.extend_from_slice(slice(source, x.0, x.1));
        let gotos = finditer(&goto_named(&string(&escape(name))), region, 0, region.len());
        let mut replaced = 0;
        for g in &gotos {
            let (start, end) = (part.opening + g[0].unwrap(), part.opening + g[1].unwrap());
            if switch_opener(clean, part, start) == Some(opener) && next_re.match_at(clean, end).is_some() {
                edits.push((start, end, placed(clean, part, start, &statements)));
                replaced += 1;
            }
        }
        if replaced > 0 && replaced == gotos.len() {
            edits.push((ls, le, vec![' ']));
        }
    }
    if edits.is_empty() { None } else { Some(edit(source, &edits)) }
}

fn arm_level(source: &[char], clean: &[char], part: &View) -> Option<Text> {
    let mut edits: Vec<Edit> = vec![];
    let region = slice(clean, part.opening, part.end);
    let run_re = re(r"[^{}]*?\bbreak\s*;");
    let bad = re_m(&format!(r"\bgoto\b|\b(?:case|default|return|continue)\b|^\s*{IDENT}\s*:(?!:)"));
    let next_re = re(r"\s*(?:case\b|default\b|\})");
    let switch_tail = re(r"\bswitch\s*\([^{}]*\)\s*$");
    for label in labels(clean, part) {
        let (ls, le) = span(&label, 0);
        let name = group(clean, &label, 1);
        if is_keyword(name) {
            continue;
        }
        let Some(run) = run_re.match_at(clean, le) else { continue };
        let run_end = run[1].unwrap();
        if bad.search(slice(clean, le, run_end), 0).is_some() || !leaves_always(clean, le, run_end) {
            continue;
        }
        let before = slice(clean, part.opening, ls);
        if (before.iter().filter(|&&c| c == '{').count() as i64) - (before.iter().filter(|&&c| c == '}').count() as i64) < 1 {
            continue;
        }
        let mut depth = 0i64;
        let mut opener = None;
        let mut pos = ls as isize - 1;
        while pos > part.opening as isize {
            let p = pos as usize;
            if clean[p] == '}' {
                depth += 1;
            } else if clean[p] == '{' {
                if depth == 0 {
                    opener = Some(p);
                    break;
                }
                depth -= 1;
            }
            pos -= 1;
        }
        let Some(opener) = opener else { continue };
        if switch_tail.search(slice(clean, part.opening, opener), 0).is_none() {
            continue;
        }
        let statements = super::csource::strip(slice(source, le, run_end)).to_vec();
        let gotos = finditer(&goto_named(&string(&escape(name))), region, 0, region.len());
        let mut replaced = 0;
        for g in &gotos {
            let at = part.opening + g[1].unwrap();
            if next_re.match_at(clean, at).is_some() && break_target(clean, part, part.opening + g[0].unwrap()) == Some(opener) {
                let start = part.opening + g[0].unwrap();
                edits.push((start, at, placed(clean, part, start, &statements)));
                replaced += 1;
            }
        }
        if replaced > 0 && replaced == gotos.len() {
            edits.push((ls, le, vec![' ']));
        }
    }
    if edits.is_empty() { None } else { Some(edit(source, &edits)) }
}

/// A switch arm's label whose statements end in a `return`, written out at every `goto` to it (1798627448-cb32: three
/// labels, each a `goto` to the next, the last one returning). A `return` leaves from anywhere, so each path runs what it
/// ran; a `goto` that is the whole body of an `if` gets braces.
fn return_level(source: &[char], clean: &[char], part: &View) -> Option<Text> {
    let mut edits: Vec<Edit> = vec![];
    let region = slice(clean, part.opening, part.end);
    let run_re = re(r"[^{}]*?\breturn\b[^;{}]*;");
    let bad = re_m(&format!(r"\bgoto\b|\b(?:case|default|break|continue)\b|(?:^|;)\s*{IDENT}\s*:(?!:)"));
    let shadow = re(&format!(r"\{{\s*(?:s8|u8|s16|u16|s32|u32|s64|u64|f32|f64|int|char|short|long|float|double)\b[\s*]*({IDENT})"));
    for label in labels(clean, part) {
        let (ls, le) = span(&label, 0);
        let name = group(clean, &label, 1);
        if is_keyword(name) || switch_opener(clean, part, ls).is_none() {
            continue;
        }
        let Some(run) = run_re.match_at(clean, le) else { continue };
        let run_end = run[1].unwrap();
        let text = slice(clean, le, run_end);
        if bad.search(text, 0).is_some() || !leaves_always(clean, le, run_end) {
            continue;
        }
        // a block's own local of the same name would be read in place of the one the tail reads
        let body = slice(clean, part.opening + 1, part.end);
        if finditer(&shadow, body, 0, body.len()).iter().any(|m| re(&format!(r"\b{}\b", string(group(body, m, 1)))).search(text, 0).is_some()) {
            continue;
        }
        let statements = super::csource::strip(slice(source, le, run_end)).to_vec();
        for g in finditer(&goto_named(&string(&escape(name))), region, 0, region.len()) {
            let (start, end) = (part.opening + g[0].unwrap(), part.opening + g[1].unwrap());
            edits.push((start, end, placed(clean, part, start, &statements)));
        }
        edits.push((ls, le, vec![' ']));
    }
    if edits.is_empty() { None } else { Some(edit(source, &edits)) }
}

/// [`return_level`] until no label is left for it, at most `MAX_CHAIN` times. Only where that takes two passes, a label
/// that reached its `return` through another: a lone returning tail is on too many drafts to try on the text alone.
fn return_tails(source: &[char], name: &[char]) -> Option<Text> {
    let mut current = source.to_vec();
    let mut passes = 0;
    for _ in 0..MAX_CHAIN {
        let Some(part) = view(&current, name) else { break };
        let Some(next) = return_level(&current, &part.clean, &part) else { break };
        if next.len() > source.len() * 3 {
            break;
        }
        current = next;
        passes += 1;
    }
    (passes > 1).then_some(current)
}

fn single_variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut edits: Vec<Edit> = vec![];
    let mut gone: Vec<(Text, usize)> = vec![];
    let mut inlined: Vec<(Text, (usize, usize, usize, Text))> = vec![];
    let region = slice(clean, part.opening, part.end);
    let inner_bad = re_m(&format!(r"\bgoto\b|\b(?:case|default)\b|^\s*{IDENT}\s*:(?!:)"));
    let unbraced = has_unbraced_loop(clean, &part);
    for label in labels(clean, &part) {
        let (ls, le) = span(&label, 0);
        let text = group(clean, &label, 1).to_vec();
        if is_keyword(&text) || goto_named(&string(&text)).search(region, 0).is_none() {
            continue;
        }
        let Some(end) = end_of_block(clean, le, part.end) else { continue };
        let statements = super::csource::strip(slice(source, le, end)).to_vec();
        if statements.is_empty() || inner_bad.search(slice(clean, le, end), 0).is_some() || statements.contains(&'{') {
            continue;
        }
        if !only_exit_follows(clean, end + 1, part.end)? {
            continue;
        }
        match inlined.iter_mut().find(|(k, _)| *k == text) {
            Some(slot) => slot.1 = (ls, le, end, statements),
            None => inlined.push((text, (ls, le, end, statements))),
        }
    }
    for hit in finditer(&goto_re(), clean, part.opening + 1, part.end) {
        let (hs, he) = span(&hit, 0);
        let l = group(clean, &hit, 1).to_vec();
        let Some((_, (ls, le, tail_end, statements))) = inlined.iter().find(|(k, _)| *k == l) else { continue };
        if hs > *ls && hs < end_of_block(clean, *le, part.end).ok_or(())? {
            continue;
        }
        let Some(end) = end_of_block(clean, he, part.end) else { continue };
        if !only_exit_follows(clean, end, part.end)? || unbraced || !same_way_out(clean, &part, *le, *tail_end, hs, he) {
            continue;
        }
        edits.push((hs, he, placed(clean, &part, hs, statements)));
        match gone.iter_mut().find(|(k, _)| *k == l) {
            Some(slot) => slot.1 += 1,
            None => gone.push((l, 1)),
        }
    }
    let mut results: Vec<(String, Text)> = vec![];
    if !edits.is_empty() {
        for (text, count) in &gone {
            if finditer(&goto_named(&string(text)), region, 0, region.len()).len() == *count {
                let (ls, le, _, _) = &inlined.iter().find(|(k, _)| k == text).unwrap().1;
                edits.push((*ls, *le, vec![' ']));
            }
        }
        results.push((FAMILY.to_string(), edit(source, &edits)));
    }
    for extra in [arm_level(source, clean, &part), falls_into_exit(source, clean, &part)] {
        if let Some(e) = extra {
            if results.iter().all(|(_, t)| *t != e) {
                results.push((FAMILY.to_string(), e));
            }
        }
    }
    Ok(results)
}

/// `variants(source, name)`: single safe copies, plus their bounded chain.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let mut results = single_variants(source, name)?;
    if results.is_empty() {
        return Ok(return_tails(source, name).map(|t| (FAMILY.to_string(), t)).into_iter().collect());
    }
    let mut current = results[0].1.clone();
    let mut seen: Vec<Text> = vec![source.to_vec()];
    seen.extend(results.iter().map(|(_, t)| t.clone()));
    for _ in 0..MAX_CHAIN - 1 {
        let next = single_variants(&current, name)?;
        if next.is_empty() || seen.contains(&next[0].1) {
            break;
        }
        current = next[0].1.clone();
        seen.push(current.clone());
    }
    if current != results[0].1 {
        results.push((FAMILY.to_string(), current.clone()));
    }
    // the returning tails on top of the chain, which leaves them
    if let Some(returned) = return_tails(&current, name) {
        results.push((FAMILY.to_string(), returned));
    }
    let _ = slice_from;
    Ok(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_arm_tail_inline.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&super::super::cs(src), &super::super::cs("f")).unwrap().iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_tail_is_copied_only_where_the_same_code_follows_it() {
        let shape = |label: &str, goto: &str| format!("void f(s32 k, s32 c) {{\n    s32 i;\n    switch (k) {{\n    case 0:\n        {label}\n        break;\n    case 1:\n        {goto}\n        break;\n    }}\n    d();\n}}\n");
        let tail = "if (c) {\nL:\n            g();\n        }";
        // a loop runs again after the copy, where the tail left the switch
        assert!(texts(&shape(tail, "for (i = 0; i < c; i++) {\n            if (h(i)) {\n                goto L;\n            }\n        }")).is_empty());
        // what follows the `goto` in its block would run after the copy
        assert!(texts(&shape(tail, "if (c) {\n            if (c > 2) goto L;\n            h();\n        }")).is_empty());
        // the tail's `break` ends a loop, the same words at the `goto` end the switch
        assert!(texts("void f(s32 k, s32 c) {\n    do {\n        if (k) {\nL:\n            g();\n        }\n        break;\n    } while (1);\n    switch (c) {\n    case 1:\n        if (k) {\n            goto L;\n        }\n        break;\n    }\n    d();\n}\n").is_empty());
        assert_eq!(texts(&shape(tail, "if (h(c)) {\n            goto L;\n        }")).len(), 1);
    }

    #[test]
    fn a_tail_copied_to_an_unbraced_goto_is_braced_and_one_left_under_a_test_is_left() {
        let shape = |tail: &str, goto: &str| format!("void f(s32 k, s32 c) {{\n    switch (k) {{\n    case 0:\nL:\n        {tail}\n    case 1:\n        {goto}\n    case 2:\n        h();\n        break;\n    }}\n    d();\n}}\n");
        for (tail, braced) in [("g();\n        break;", "if (c) { g();\n        break; }"), ("g();\n    case 9:\n        return;", "if (c) { g(); return; }")] {
            let c = texts(&shape(tail, "if (c) goto L;"));
            assert!(!c.is_empty() && c.iter().all(|c| c.contains(braced)), "{c:?}");
        }
        // the path that doesn't take the `break` or `return` runs `g()`, which a copy of the first part would drop
        for leave in ["break", "return"] {
            let c = texts(&shape(&format!("if (c) {leave};\n        g();\n        {leave};"), "goto L;"));
            assert!(c.iter().all(|t| t.matches("if (c)").count() == 1), "{c:?}");
        }
    }

    #[test]
    fn chained_tails_that_return_are_written_out() {
        let src = "void f(s32 k) {\n    s32 a;\n    switch (k) {\n    case 0:\n        a = 1;\nlast:\n        g(a);\n        return;\n    case 1:\nmid:\n        a = 2;\n        goto last;\n    case 2:\n        if (h()) goto mid;\n        h();\n        break;\n    case 3:\n        goto mid;\n    }\n    d();\n}\n";
        let c = texts(src).pop().expect("a child");
        assert!(!c.contains("goto") && !c.contains("last:") && !c.contains("mid:"), "{c}");
        assert_eq!((c.matches("g(a);").count(), c.matches("a = 2;").count(), c.matches("d();").count()), (4, 3, 1), "{c}");
        assert!(c.contains("if (h()) { a = 2;\n        g(a);\n        return; }"), "{c}");
        let left = |s: String| return_tails(&super::super::cs(&s), &super::super::cs("f")).is_none_or(|t| t.iter().collect::<String>().contains("goto last"));
        // a `break` in the tail would mean something else elsewhere
        assert!(left(src.replace("g(a);\n        return;", "break;\n        return;")));
        // a nested block's own `a` would be read instead
        assert!(left(src.replace("        h();\n        break;", "        { s32 a; h(); }\n        break;")));
    }
}
