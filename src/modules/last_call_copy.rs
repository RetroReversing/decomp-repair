//! A second copy of a local, made for the call that uses it last: `T *q; ... do { q = p; } while (0); p->a = 1; ... g(q);`.
//!
//! Where the target keeps one value in two registers, one for its uses in between and a saved one for a call at the end, the
//! source had it in two locals. GCC's cse and gcse put the copy back together unless something stands in their way, which the
//! one-shot loop does: cse stops at its label. Both ways round are offered, the late call reading the copy or everything but the call.
//!
//! A copy the source has already is offered earlier, before the statements and guards in front of it: where it is made decides
//! what it conflicts with.
//!
//! The copy is made where nothing sets the local again and in a block the call is in, with no label or `goto` between, so the
//! two hold the same number at the call.
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{close, finditer, re, slice, Edit};
use super::scoped_locals::{read, Locals};
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "last_call_copy";
const LIMIT: usize = 24;
/// Places one local's copy is made at, from the last assignment on.
const PLACES: usize = 3;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "last_call_copy",
    families: &["last_call_copy"],
    needs: &["source", "name"],
    order: 183,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

/// Where a statement can go in: just after a `;`, `{` or `}` between `from` and `to`, not inside brackets, a declaration list or
/// before an `else`.
fn gaps(l: &Locals, from: usize, to: usize) -> Vec<usize> {
    let clean = &l.part.clean;
    let mut out = vec![];
    let mut depth = 0i32;
    for k in l.part.opening..to {
        depth += matches!(clean[k], '(' | '[') as i32 - matches!(clean[k], ')' | ']') as i32;
        if k + 1 < from || depth != 0 || !matches!(clean[k], ';' | '{' | '}') {
            continue;
        }
        let next = (k + 1..to).find(|&n| !py_isspace(clean[n])).unwrap_or(to);
        if re(r"(?:else|while)\b|[;})]").match_at(clean, next).is_some() || l.vars.iter().any(|v| !v.param && v.statement.0 == next) {
            continue;
        }
        out.push(k + 1);
    }
    out
}

/// The innermost block `at` stands in.
fn block(clean: &[char], opening: usize, at: usize) -> (usize, usize) {
    let mut open = vec![opening];
    for (k, c) in clean.iter().enumerate().take(at).skip(opening + 1) {
        match c {
            '{' => open.push(k),
            '}' if open.len() > 1 => {
                open.pop();
            }
            _ => {}
        }
    }
    let start = *open.last().unwrap();
    (start, close(clean, start, '{', '}').unwrap_or(clean.len()))
}

/// A copy that is there, `q = p;` with both plain locals, made at an earlier place: before the statements in front of it and the
/// guards it stands under. Nothing in between sets `p` or names `q`, and what is not entered never reads it.
fn earlier(source: &[char], l: &Locals, out: &mut Vec<(usize, Text)>) {
    let clean = &l.part.clean;
    let plain = re(&format!(r"({IDENT})\s*=\s*((?:\([\w\s]+\**\s*\)\s*)?({IDENT}))\s*;"));
    // between the two places: no loop starts, and no label that a jump from elsewhere comes to
    let turns = re(r"\b(?:for|switch|case|default|while(?!\s*\(\s*0\s*\)))\b");
    let labels = re(r"[;{}]\s*(\w+)\s*:(?!:)");
    let entered = |g: usize, start: usize| {
        turns.search(slice(clean, 0, start), g).is_some()
            || labels.find_all(slice(clean, g - 1, start)).iter().any(|m| {
                let word: String = clean[g - 1 + m[2].unwrap()..g - 1 + m[3].unwrap()].iter().collect();
                finditer(&re(&format!(r"\bgoto\s+{word}\s*;")), clean, l.part.opening, l.part.end).iter().any(|j| j[0].unwrap() < g || j[0].unwrap() > start)
            })
    };
    for step in &l.steps {
        let Some(m) = plain.match_at(clean, step.span.0) else { continue };
        let at = |k: usize| (m[k].unwrap(), m[k + 1].unwrap());
        let (to, from) = (at(2), at(6));
        let (Some(q), Some(p)) = (l.known(&clean[to.0..to.1], step.span.0), l.known(&clean[from.0..from.1], step.span.0)) else { continue };
        let v = &l.vars[q];
        if q == p || v.pinned || l.vars[p].pinned || v.param || v.init.is_some() || v.siblings > 1 {
            continue;
        }
        // a one-shot loop around the copy goes along
        let (mut start, mut end) = (step.span.0, m[1].unwrap());
        while let (Some(a), Some(z)) = (re(r"\bdo\s*\{\s*\Z").search(slice(clean, 0, start), start.saturating_sub(12)), re(r"\s*\}\s*while\s*\(\s*0\s*\)\s*;").match_at(clean, end)) {
            (start, end) = (a[0].unwrap(), z[1].unwrap());
        }
        let first_use = l.of(q).filter(|u| !(v.statement.0 <= u.0 && u.0 < v.statement.1)).map(|u| u.0).min();
        if first_use != Some(to.0) {
            continue; // set before: another value would be lost
        }
        let floor = l.steps.iter().filter(|s| s.writes.contains(&p) && s.span.1 <= start).map(|s| s.span.1).max().unwrap_or(l.part.opening + 1);
        let places: Vec<usize> = gaps(l, floor, start)
            .into_iter()
            .filter(|&g| {
                let room = block(clean, l.part.opening, g);
                end <= room.1 && room.0 >= l.vars[p].scope.0 && !entered(g, start)
            })
            .collect();
        for (k, &g) in places.iter().rev().filter(|&&g| clean[g..start].iter().any(|c| !py_isspace(*c))).take(6).enumerate() {
            let copy: String = l.part.source[start..end].iter().collect();
            let mut edits: Vec<Edit> = vec![(g, g, cs(&format!(" {copy}"))), (start, end, cs(";"))];
            if v.scope.0 != l.part.opening {
                edits.push((v.statement.0, v.statement.1, vec![]));
                edits.push((l.part.opening + 1, l.part.opening + 1, cs(&format!("\n    {} {};", v.spelled(), v.name.iter().collect::<String>()))));
                // the name must mean this local alone
                if l.vars.iter().filter(|o| o.name == v.name).count() > 1 {
                    continue;
                }
            }
            out.push((1 + k, edit(source, &edits)));
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(l) = read(source, name) else { return vec![] };
    let clean = &l.part.clean;
    let label = re(r"\bgoto\b|[;{}]\s*\w+\s*:(?!:)");
    let mut out: Vec<(usize, Text)> = vec![];
    for (k, v) in l.vars.iter().enumerate() {
        if v.pinned || v.bytes() != Some(4) {
            continue;
        }
        let uses: Vec<(usize, usize)> = l.of(k).filter(|&(s, _)| s > l.part.opening && !(v.statement.0 <= s && s < v.statement.1)).collect();
        // the uses from the last assignment on
        let set = l.steps.iter().filter(|s| s.writes.contains(&k)).map(|s| s.span.1).max().unwrap_or(l.part.opening + 1);
        let after: Vec<(usize, usize)> = uses.iter().copied().filter(|&(s, _)| s >= set).collect();
        let Some(&last) = after.last() else { continue };
        if after.len() < 2 {
            continue;
        }
        // the last use is an argument of a call, by itself
        let before = (0..last.0).rev().find(|&n| !py_isspace(clean[n])).unwrap_or(0);
        let next = (last.1..clean.len()).find(|&n| !py_isspace(clean[n])).unwrap_or(last.1);
        let Some(step) = l.step_at(last.0) else { continue };
        if !matches!(clean[before], '(' | ',') || !matches!(clean[next], ')' | ',') || l.steps[step].live_out.contains(&k) || l.steps[step].writes.contains(&k) {
            continue;
        }
        if re(r"\w\s*\([^;{}]*\Z").search(slice(clean, 0, last.0), l.steps[step].span.0).is_none() {
            continue;
        }
        let free = (1..).map(|n| format!("{}_copy{}", v.name.iter().collect::<String>(), if n == 1 { String::new() } else { n.to_string() })).find(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_none()).unwrap();
        let places = gaps(&l, set, last.0).into_iter().filter(|&at| {
            let room = block(clean, l.part.opening, at);
            room.0 >= v.scope.0 && last.1 <= room.1 && label.search(slice(clean, 0, last.0), at - 1).is_none()
        });
        for at in places.take(PLACES) {
            let me: String = v.name.iter().collect();
            let others: Vec<(usize, usize)> = after.iter().copied().filter(|&u| u.0 >= at && u != last).collect();
            if others.is_empty() {
                continue;
            }
            let declare = (l.part.opening + 1, l.part.opening + 1, cs(&format!("\n    {} {free};", v.spelled())));
            for (rank, copy) in [(0, format!(" do {{ {free} = {me}; }} while (0);")), (2, format!(" {free} = {me};"))] {
                for (turn, changed) in [vec![last], others.clone()].into_iter().enumerate() {
                    let mut edits: Vec<Edit> = vec![declare.clone(), (at, at, cs(&copy))];
                    edits.extend(changed.iter().map(|&(s, e)| (s, e, cs(&free))));
                    out.push((rank + turn, edit(source, &edits)));
                }
            }
        }
    }
    earlier(source, &l, &mut out);
    out.sort_by_key(|o| o.0);
    out.into_iter().take(LIMIT).map(|o| (cs(FAMILY), o.1)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "last_call_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|t| t.1.into_iter().collect()).collect()
    }

    #[test]
    fn the_last_call_reads_a_fenced_copy() {
        let out = all("void f(T *p) {\n    s32 k;\n    p = p->next;\n    p->a = 1;\n    if (p->b) g(p->c);\n    done(p);\n}\n");
        assert!(out[0].contains("p = p->next; do { p_copy = p; } while (0);\n    p->a = 1;") && out[0].contains("done(p_copy);") && out[0].contains("T * p_copy;"), "{}", out[0]);
        assert!(out.iter().any(|t| t.contains("p_copy->a = 1;") && t.contains("done(p);")), "the other way round");
    }

    #[test]
    fn a_copy_under_a_guard_is_made_before_it() {
        let out = all("void f(T *p) {\n    p->a = 1;\n    if (p->b) {\n        T *q;\n        do { q = p; } while (0);\n        g(p->c);\n        done(q);\n    }\n}\n");
        assert!(out.iter().any(|t| t.contains("T * q;") && t.contains("p->a = 1; do { q = p; } while (0);\n    if (p->b) {\n        \n        ;")), "{out:#?}");
        assert!(out.iter().any(|t| t.contains("T * q; do { q = p; } while (0);\n    p->a = 1;")), "{out:#?}");
    }

    #[test]
    fn a_copy_that_may_be_unset_or_stale_is_not_made() {
        let out = all("void f(T *p) {\n    if (p->a) {\n        g(p->b);\n    }\n    done(p);\n}\n");
        assert!(!out.is_empty() && !out.iter().any(|t| t.contains("p->a) { do") || t.contains("g(p->b); do")), "{out:#?}");
        assert!(all("void f(T *p) {\n    g(p->b);\nagain:\n    done(p);\n    p = p->next;\n    if (p) goto again;\n}\n").is_empty());
        assert!(all("void f(T *p, s32 n) {\n    while (n) {\n        g(p->b);\n        n--;\n        done(p);\n    }\n}\n").is_empty(), "wanted again on the next turn");
    }
}
