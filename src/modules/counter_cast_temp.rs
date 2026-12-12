//! Rust-only repair: a pointer's integer value (`(s32)p`, cast again at each use) held in the function's loop counter
//! while the counter is dead, with an added constant written back into it (`i += 7;`).
//!
//! An SN64 GCC 2.7.2 file loader tests its destination's alignment (`(s32)p == ((s32)p & ~7)`), passes it to the read
//! call in one arm and rounds it up (`((s32)p + 7) & ~7`) in the other; the target holds that value in `$a0`, a register
//! of its own beside the pointer's saved one, and adds the 7 in place (`bnel $a0, $v0; addiu $a0, $a0, 7`). The casts
//! are folded into the pointer's register, and a fresh int local is copy-propagated away the same way; the developer's
//! own counter `i` (set to 0 by every later `for`) is a pseudo with long lives elsewhere, so cse keeps it, and its
//! extra references and lifetime also reorder the four copy loops' counters against their cursors (445 -> 210). The
//! in-place add then gives the `addiu $a0, $a0, 7` in the branch-likely slot (210 -> 0). Neither step was a child of any
//! family: a chain from 445 stopped at 300.
//!
//! For each `if` whose condition casts one identifier to an integer type at least twice, and each integer local that is
//! only ever assigned by `for (C = ...` headers and is dead at the `if` (not inside one of its loops): `C = (T)X;` before
//! the `if`, `C` for the casts up to each arm's first `for (C`. A second child also writes `(C + K)` in an arm as
//! `C += K;` before that statement and `C` in it, where that is the arm's last read of `C`.
use super::csource::{blank, find};
use super::param_copy_hoist::{body_and_params, word_at};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "counter_cast_temp",
    families: &["counter_cast_temp"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "counter_cast_temp";
const INT_TYPES: [&str; 5] = ["s32", "int", "u32", "signed int", "unsigned int"];

fn is_ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The integer locals declared in `body` (`s32 i;`, `int i, j;`).
fn int_locals(body: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in body.lines() {
        let line = line.trim();
        for ty in INT_TYPES {
            if let Some(rest) = line.strip_prefix(ty).and_then(|r| r.strip_suffix(';')) {
                if !rest.starts_with([' ', '\t']) {
                    continue;
                }
                for name in rest.split(',') {
                    let name = name.trim();
                    if !name.is_empty() && name.bytes().all(is_ident_char) && !name.as_bytes()[0].is_ascii_digit() {
                        out.push((ty.to_string(), name.to_string()));
                    }
                }
            }
        }
    }
    out
}

/// The index of the `)` or `}` matching the opener at `at`.
fn matching(text: &str, at: usize) -> Option<usize> {
    let b = text.as_bytes();
    let (open, close) = (b[at], if b[at] == b'(' { b')' } else { b'}' });
    let mut depth = 0;
    for (i, &c) in b.iter().enumerate().skip(at) {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Each `for (C = ...)` header of counter `c`: (start of `for`, end of its statement).
fn counter_loops(clean: &str, open: usize, close: usize, c: &str) -> Option<Vec<(usize, usize)>> {
    let mut loops = vec![];
    for at in word_at(&clean[open..close], c).into_iter().map(|i| i + open) {
        let rest = clean[at + c.len()..].trim_start();
        let assigns = (rest.starts_with('=') && !rest.starts_with("==")) || rest.starts_with("+=") || rest.starts_with("-=")
            || rest.starts_with("++") || rest.starts_with("--") || clean[..at].trim_end().ends_with("++")
            || clean[..at].trim_end().ends_with("--");
        let b = clean.as_bytes();
        if at >= 2 && b[at - 1] == b'&' && !(is_ident_char(b[at - 2]) || b"&)]".contains(&b[at - 2])) {
            return None; // address taken: not a plain counter
        }
        if !assigns {
            continue;
        }
        // an assignment is allowed only as a `for (C = ...` header or inside such a loop
        if loops.iter().any(|&(s, e)| at > s && at < e) {
            continue;
        }
        let head = clean[..at].trim_end();
        let Some(paren) = head.strip_suffix('(') else { return None };
        if !paren.trim_end().ends_with("for") {
            return None;
        }
        let f = paren.trim_end().len() - 3;
        let lp = paren.len();
        let rp = matching(clean, lp)?;
        let after = clean[rp + 1..].trim_start();
        let stmt = rp + 1 + (clean[rp + 1..].len() - after.len());
        let end = if after.starts_with('{') { matching(clean, stmt)? } else { stmt + after.find(';')? };
        loops.push((f, end));
    }
    Some(loops)
}

/// The integer casts of one identifier in `cond`: (identifier, cast text) when one is cast at least twice.
fn cast_target(cond: &str) -> Option<(String, String)> {
    let mut counts: Vec<(String, String, usize)> = vec![];
    for ty in INT_TYPES {
        let pat = format!("({ty})");
        let mut from = 0;
        while let Some(i) = cond[from..].find(&pat) {
            let at = from + i + pat.len();
            let rest = &cond[at..];
            let name: String = rest.trim_start().bytes().take_while(|c| is_ident_char(*c)).map(|c| c as char).collect();
            let follows = rest.trim_start()[name.len()..].trim_start();
            if !name.is_empty() && !name.as_bytes()[0].is_ascii_digit() && !follows.starts_with(['(', '[', '.', '-']) {
                let cast = format!("{pat}{name}");
                match counts.iter_mut().find(|(n, c, _)| *n == name && *c == cast) {
                    Some(hit) => hit.2 += 1,
                    None => counts.push((name, cast, 1)),
                }
            }
            from = at;
        }
    }
    counts.into_iter().find(|(_, _, n)| *n >= 2).map(|(n, c, _)| (n, c))
}

/// The arms of the `if` at `at` (its `(`..`)` condition, then block, optional else block), as byte ranges.
fn if_parts(clean: &str, at: usize) -> Option<(usize, usize, Vec<(usize, usize)>)> {
    let lp = at + clean[at..].find('(')?;
    let rp = matching(clean, lp)?;
    let after = clean[rp + 1..].trim_start();
    if !after.starts_with('{') {
        return None;
    }
    let then_open = rp + 1 + (clean[rp + 1..].len() - after.len());
    let then_close = matching(clean, then_open)?;
    let mut arms = vec![(then_open, then_close)];
    let rest = clean[then_close + 1..].trim_start();
    if let Some(e) = rest.strip_prefix("else") {
        let e2 = e.trim_start();
        if e2.starts_with('{') {
            let o = then_close + 1 + (clean[then_close + 1..].len() - e2.len());
            arms.push((o, matching(clean, o)?));
        }
    }
    Some((lp, rp, arms))
}

/// The end of the region of an arm where the counter still holds the copy: up to its first `for (C`.
fn live_end(clean: &str, from: usize, to: usize, c: &str) -> usize {
    for at in word_at(&clean[from..to], c).into_iter().map(|i| i + from) {
        let head = clean[..at].trim_end();
        if let Some(p) = head.strip_suffix('(') {
            if p.trim_end().ends_with("for") {
                return p.trim_end().len() - 3;
            }
        }
    }
    to
}

fn replace_in(text: &mut String, from: usize, to: usize, cast: &str, c: &str) -> isize {
    let region = text[from..to].to_string();
    let mut replaced = String::with_capacity(region.len());
    let mut i = 0;
    while let Some(k) = region[i..].find(cast) {
        let at = i + k;
        let end = at + cast.len();
        replaced.push_str(&region[i..at]);
        if region.as_bytes().get(end).map_or(true, |b| !is_ident_char(*b)) {
            replaced.push_str(c);
        } else {
            replaced.push_str(cast);
        }
        i = end;
    }
    replaced.push_str(&region[i..]);
    let delta = replaced.len() as isize - region.len() as isize;
    text.replace_range(from..to, &replaced);
    delta
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if !source.iter().all(|c| c.is_ascii()) {
        return vec![];
    }
    let Some((a, b)) = find(source, name) else { return vec![] };
    let text: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    let Some((open, close, _)) = body_and_params(&clean, a, b) else { return vec![] };
    let counters: Vec<(String, Vec<(usize, usize)>)> = int_locals(&clean[open..close])
        .into_iter()
        .filter_map(|(_, c)| {
            let loops = counter_loops(&clean, open, close, &c)?;
            (!loops.is_empty()).then_some((c, loops))
        })
        .collect();
    if counters.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    for at in word_at(&clean[open..close], "if").into_iter().map(|i| i + open) {
        let Some((lp, rp, arms)) = if_parts(&clean, at) else { continue };
        let Some((x, cast)) = cast_target(&clean[lp..=rp]) else { continue };
        for (c, loops) in &counters {
            if *c == x || loops.iter().any(|&(s, e)| at > s && at < e) {
                continue;
            }
            // the counter is not read between its last loop before the `if` and the `if` (it is dead there)
            let last = loops.iter().filter(|&&(_, e)| e < at).map(|&(_, e)| e).max().unwrap_or(open);
            let declaration = |pos: usize| {
                let ls = clean[..pos].rfind('\n').map_or(0, |i| i + 1);
                let le = clean[pos..].find('\n').map_or(clean.len(), |i| pos + i);
                let line = clean[ls..le].trim();
                INT_TYPES.iter().any(|t| line.starts_with(t)) && line.ends_with(';') && !line.contains('=')
            };
            let read_before = word_at(&clean[last..at], c).into_iter().any(|i| !declaration(last + i));
            if read_before || !word_at(&clean[lp..=rp], c).is_empty() {
                continue;
            }
            let line_start = clean[..at].rfind('\n').map_or(0, |i| i + 1);
            let indent = &text[line_start..at];
            if !indent.trim().is_empty() {
                continue;
            }
            // the regions where the counter holds the copy: the condition, and each arm up to its first `for (C`
            let mut regions = vec![(lp, rp + 1)];
            for &(o, e) in &arms {
                regions.push((o, live_end(&clean, o, e, c)));
            }
            let mut child = text.clone();
            let mut shift: isize = 0;
            let mut spans = vec![];
            for &(s, e) in &regions {
                let (s2, e2) = ((s as isize + shift) as usize, (e as isize + shift) as usize);
                let d = replace_in(&mut child, s2, e2, &cast, c);
                spans.push((s2, (e2 as isize + d) as usize));
                shift += d;
            }
            if child == text {
                continue;
            }
            let ty = &cast[1..cast.find(')').unwrap()];
            let decl = format!("{indent}{c} = ({ty}){x};\n");
            child.insert_str(line_start, &decl);
            let spans: Vec<(usize, usize)> = spans.iter().map(|&(s, e)| (s + decl.len(), e + decl.len())).collect();
            out.push((cs(FAMILY), child.chars().collect::<Vec<char>>()));
            // the in-place step: `(C + K)` at an arm's last read of C
            let mut stepped = child.clone();
            let mut changed = false;
            for &(s, e) in spans[1..].iter().rev() {
                let reads = word_at(&stepped[s..e], c);
                let Some(&last) = reads.last() else { continue };
                let pos = s + last;
                if !stepped[..pos].ends_with('(') {
                    continue;
                }
                let rest = &stepped[pos + c.len()..];
                let Some(plus) = rest.strip_prefix(" + ") else { continue };
                let k: String = plus.bytes().take_while(|ch| ch.is_ascii_alphanumeric()).map(|ch| ch as char).collect();
                if k.is_empty() || !k.as_bytes()[0].is_ascii_digit() || !plus[k.len()..].starts_with(')') {
                    continue;
                }
                let stmt_start = stepped[..pos].rfind('\n').map_or(0, |i| i + 1);
                let stmt_indent: String = stepped[stmt_start..].chars().take_while(|ch| *ch == ' ' || *ch == '\t').collect();
                let expr_end = pos + c.len() + 3 + k.len() + 1;
                stepped.replace_range(pos - 1..expr_end, c);
                stepped.insert_str(stmt_start, &format!("{stmt_indent}{c} += {k};\n"));
                changed = true;
            }
            if changed {
                out.push((cs(FAMILY), stepped.chars().collect()));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counter_cast_temp.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const LOADER: &str = "s32 f(u8 *arg1, s32 len) {\n    u8 *p;\n    u8 *q;\n    s32 i;\n\n    p = arg1;\n    if ((s32)p == ((s32)p & ~7)) {\n        load((s32)p, len);\n        for (i = 0; i < len; i++) {\n            p[i] = (s32)p;\n        }\n    } else {\n        q = (u8 *)(((s32)p + 7) & ~7);\n        load((s32)q, len);\n        for (i = 0; i < len; i++) {\n            p[i] = q[i];\n        }\n    }\n    return len;\n}\n";

    #[test]
    fn the_counter_holds_the_cast_and_then_steps_in_place() {
        let r = run(LOADER);
        assert_eq!(r.len(), 2);
        assert!(r[0].contains("    i = (s32)p;\n    if (i == (i & ~7)) {\n        load(i, len);"));
        assert!(r[0].contains("q = (u8 *)((i + 7) & ~7);"));
        assert!(r[0].contains("p[i] = (s32)p;"), "after the loop starts the counter is the loop's again");
        assert!(r[1].contains("        i += 7;\n        q = (u8 *)(i & ~7);"));
    }

    #[test]
    fn nothing_when_the_counter_is_live_or_assigned_elsewhere() {
        let live = LOADER.replace("    p = arg1;\n", "    i = 3;\n    p = arg1;\n");
        assert!(run(&live).is_empty());
        let read = LOADER.replace("    return len;", "    return len + i;");
        assert!(run(&read).len() == 2, "a read after the `if` is the last loop's value, still fine");
        let once = LOADER.replace("((s32)p & ~7)", "(arg1 != 0)");
        assert!(run(&once).is_empty());
    }
}
