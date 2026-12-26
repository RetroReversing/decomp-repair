//! A sum into a local nobody reads again, as the function's last statement before its `return`: `i += base;`.
//!
//! flow deletes it, so it leaves no instruction, but the allocators have counted by then: `base` is live to the end, which lowers its
//! place in global.c's order and makes it clash with everything set after its real last use, and `i` is one reference
//! heavier. A target whose value sits in a register that later values avoid, though nothing reads it there, had such a read.
//!
//! Only word locals that hold a value on every way to the place, and only a sum into one that the `return` does not
//! name. No JSON rule: which locals are set there and which are dead comes from their liveness.
use super::integer_repair_support::edit;
use super::pattern_repairs::re;
use super::scoped_locals::{read, Locals};
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "dead_sum_at_end";
const LIMIT: usize = 40;
/// For a search that asks for all of them.
const MOST: usize = 400;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dead_sum_at_end",
    families: &["dead_sum_at_end"],
    needs: &["source", "name"],
    order: 193,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

/// Where the function's last `return` starts, or its closing brace; `None` when that `return` is inside a block.
fn place(l: &Locals) -> Option<usize> {
    let clean = &l.part.clean;
    let last = l.steps.iter().filter(|s| s.span.0 < s.span.1).max_by_key(|s| s.span.1)?;
    if re(r"return\b").match_at(clean, last.span.0).is_none() {
        return (l.part.opening..l.part.end).rev().find(|&k| clean[k] == '}');
    }
    let level = clean[l.part.opening + 1..last.span.0].iter().fold(0i32, |d, c| d + (*c == '{') as i32 - (*c == '}') as i32);
    let before = (0..last.span.0).rev().find(|&k| !py_isspace(clean[k])).map_or('{', |k| clean[k]);
    (level == 0 && matches!(before, ';' | '{' | '}')).then_some(last.span.0)
}

pub fn moves(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(l) = read(source, name) else { return vec![] };
    let Some(at) = place(&l) else { return vec![] };
    let step = l.step_at(at).or_else(|| (0..l.steps.len()).filter(|&s| l.steps[s].span.0 < at).max_by_key(|&s| l.steps[s].span.1));
    let Some(step) = step else { return vec![] };
    let (here, returns) = (l.steps[step].span.0, l.steps[step].span.0 == at);
    // one read in an earlier dead sum is one too many already
    let last = |k: usize| l.of(k).map(|m| m.1).max().unwrap_or(0);
    let mut known: Vec<usize> = (0..l.vars.len())
        .filter(|&k| {
            let v = &l.vars[k];
            !v.pinned && v.stars == 0 && v.bytes() == Some(4) && v.scope.0 <= l.part.opening + 1 && l.settled(k, here)
        })
        .collect();
    known.sort_by_key(|&k| std::cmp::Reverse(last(k)));
    let mut out = vec![];
    // the value whose life grows most last: near ones first
    for sum in 1..2 * known.len().max(1) {
        for (n, &x) in known.iter().enumerate() {
            let Some(&y) = sum.checked_sub(n).and_then(|m| known.get(m)) else { continue };
            if x == y || (returns && l.steps[step].reads.contains(&x)) {
                continue;
            }
            let word = |k: usize| l.vars[k].name.iter().collect::<String>();
            out.push(edit(source, &[(at, at, cs(&format!("{} += {};\n    ", word(x), word(y))))]));
            if out.len() >= MOST {
                return out;
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    moves(source, name).into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_sum_at_end.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "dead_sum_at_end.moves" => Some(list(&moves(&text(a[0]), &text(a[1])), |t| s(t))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        moves(&cs(source), &cs("f")).into_iter().map(|t| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_dead_local_takes_each_word_that_is_set() {
        let out = all("s32 f(void) {\n    u32 i;\n    u32 base;\n    s32 ret;\n    base = G;\n    for (i = 0; i < 3; i++) g(base);\n    ret = h();\n    return ret;\n}\n");
        assert!(out.iter().any(|t| t.contains("ret = h();\n    i += base;\n    return ret;")), "{out:#?}");
        // the value returned stays what it is
        assert!(!out.iter().any(|t| t.contains("ret +=")), "{out:#?}");
    }

    #[test]
    fn a_local_some_ways_leave_unset_is_not_read() {
        assert!(all("void f(s32 k) {\n    u32 a;\n    u32 b;\n    a = 1;\n    if (k) b = 2;\n    g(a);\n}\n").iter().all(|t| !t.contains("+= b") && !t.contains("b +=")));
    }

    #[test]
    fn a_return_in_a_block_leaves_no_place() {
        assert!(all("u32 f(u32 k) {\n    u32 a;\n    a = k;\n    if (k) { g(); } else { return a; }\n}\n").is_empty());
    }
}
