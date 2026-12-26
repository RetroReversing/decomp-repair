//! Loads in the arm of a test that is never true, in the two forms GCC's Thumb allocators answer to. Like every arm of
//! `never_true_arm` it leaves no instruction: a `u16` has no bit 16, and jump2 takes the arm out after the registers are chosen.
//!
//! * In front of `if (p->a <= q->a)`: an arm that reads both members and stores them through a pointer,
//!   `if ((u16)(u32) x & 0x10000) { *(u16 *) x = p->a; *(u16 *) x = q->a; }`. No value read before is known behind the store, so the
//!   test loads its members itself, and `p` and `q` count two more mentions.
//! * At the function's end, where the target keeps something in r12: eight words loaded in a row and alive together,
//!   `{ u32 w0_, .., w6_; v = L; w0_ = L; ..; L = w0_; ..; L = v; }`. The seven new ones fill the low registers, so `v`, which had
//!   one of those, moves to a high one. The first of them needs many mentions to come before `v` in the allocator's order.
//!
//! No JSON rule: the reads come from the test behind the place, the names from what is set there, and the second form is only for a
//! target that uses r12 and a word local still in scope at the end.
use super::fence_depths::every_site;
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{finditer, re};
use super::scoped_locals::{read, Locals};
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;
use std::collections::HashSet;

type Text = Vec<char>;

const FAMILY: &str = "dead_arm_loads";
const LIMIT: usize = 48;
/// The low registers but the one `v` has.
const WORDS: usize = 7;
/// How often the first word is stored: enough to come before a value of a short life (8 were too few for one of a few statements).
const MENTIONS: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dead_arm_loads",
    families: &["dead_arm_loads"],
    needs: &["source", "name", "asm"],
    order: 183,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

fn plain(name: &[char]) -> String {
    name.iter().collect()
}

/// `at`, or for the function's closing brace the place just before it, where its locals are still known.
fn inside(l: &Locals, at: usize) -> usize {
    match (at..l.part.end).any(|k| l.step_at(k).is_some()) {
        true => at,
        false => at - 1,
    }
}

/// The locals set on every way to `at`, those mentioned last before it first.
fn set_before(l: &Locals, at: usize) -> Vec<usize> {
    // a condition's step begins inside its brackets; behind the last statement there is none, so that one stands for the place
    let step = (at..l.part.end).find(|&k| l.step_at(k).is_some());
    let Some(step) = step.or_else(|| l.steps.iter().map(|s| s.span.0).filter(|&s| s < at).max()) else { return vec![] };
    let mut out: Vec<(usize, usize)> = (0..l.vars.len())
        .filter(|&k| !l.vars[k].pinned && l.vars[k].bytes().is_some() && l.known(&l.vars[k].name, inside(l, at)) == Some(k) && (l.vars[k].param || l.settled(k, step)))
        .map(|k| (l.of(k).filter(|m| m.1 <= at).map(|m| m.1).max().unwrap_or(0), k))
        .collect();
    out.sort_by_key(|o| std::cmp::Reverse(o.0));
    out.into_iter().map(|o| o.1).collect()
}

/// Reads of the test behind each place, once more in front of it.
fn read_again(source: &[char], name: &[char], l: &Locals, bit: u32) -> Vec<Text> {
    let clean = &l.part.clean;
    let member = re(&format!(r"(?<![\w.>*])({IDENT}(?:(?:->|\.){IDENT})+)(?!\s*(?:->|\.|\(|\[|\w|\+\+|--|=(?!=)))"));
    let (mut out, mut seen) = (vec![], HashSet::new());
    // the test itself, or a value taken for it in the statement before
    let test = re(r"(?:[\w\s]+=[^;{}=]*;\s*)?if\s*\(");
    for site in every_site(source, name) {
        let at = site.start;
        if at < l.part.opening || site.end > l.part.end || !seen.insert(at) {
            continue;
        }
        let Some(m) = test.match_at(clean, at) else { continue };
        let open = m[1].unwrap() - 1;
        let before = (0..at).rev().find(|&k| !py_isspace(clean[k])).map_or('{', |k| clean[k]);
        if !matches!(before, ';' | '{' | '}') {
            continue;
        }
        let mut depth = 0;
        let close = (open..l.part.end).find(|&k| {
            depth += (clean[k] == '(') as i32 - (clean[k] == ')') as i32;
            clean[k] == ')' && depth == 0
        });
        let mut paths: Vec<Text> = vec![];
        for m in finditer(&member, clean, at, close.unwrap_or(at)) {
            let path = clean[m[2].unwrap()..m[3].unwrap()].to_vec();
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        if paths.len() < 2 {
            continue;
        }
        for x in set_before(l, at).into_iter().take(3) {
            let x = plain(&l.vars[x].name);
            // the member read last is the one the next statement knows of, so both orders
            for back in [false, true] {
                let store = |p: &Text| format!("*(u16 *) {x} = {}; ", plain(p));
                let some = &paths[..paths.len().min(3)];
                let stores: String = if back { some.iter().rev().map(store).collect() } else { some.iter().map(store).collect() };
                out.push(edit(source, &[(at, at, cs(&format!("if ((u16)(u32) {x} & 0x{:X}) {{ {stores}}} ", 1u32 << bit)))]));
            }
        }
    }
    out
}

/// Eight words alive together at the end of the function.
fn crowded_end(source: &[char], l: &Locals, asm: &[char], bit: u32) -> Vec<Text> {
    let clean = &l.part.clean;
    if re(r"\b(?:ip|r12)\b").search(asm, 0).is_none() || re(r"\bw0_\b").search(clean, 0).is_some() {
        return vec![];
    }
    let Some(end) = (l.part.opening..l.part.end).rev().find(|&k| clean[k] == '}') else { return vec![] };
    let last = l.steps.iter().filter(|s| s.span.0 < s.span.1).max_by_key(|s| s.span.1);
    // a `return` that isn't at the function's own level leaves no place all ways reach
    let level = |at: usize| clean[l.part.opening + 1..at].iter().fold(0i32, |d, c| d + (*c == '{') as i32 - (*c == '}') as i32);
    let before = |at: usize| (0..at).rev().find(|&k| !py_isspace(clean[k])).map_or('{', |k| clean[k]);
    let at = match last {
        Some(s) if re(r"return\b").match_at(clean, s.span.0).is_some() => {
            if level(s.span.0) != 0 || !matches!(before(s.span.0), ';' | '{' | '}') {
                return vec![];
            }
            s.span.0
        }
        _ => end,
    };
    let tested = set_before(l, at);
    let mut out = vec![];
    for v in (0..l.vars.len()).filter(|&v| !l.vars[v].pinned && !l.vars[v].param && l.vars[v].stars == 0 && l.vars[v].bytes() == Some(4) && l.known(&l.vars[v].name, inside(l, at)) == Some(v)) {
        let me = plain(&l.vars[v].name);
        for x in tested.iter().filter(|&&x| x != v).take(8) {
            let x = plain(&l.vars[*x].name);
            let place = format!("*(volatile u32 *) {x}");
            let names: Vec<String> = (0..WORDS).map(|n| format!("w{n}_")).collect();
            let loads: String = names.iter().map(|w| format!("{w} = {place}; ")).collect();
            let stores: String = std::iter::repeat(&names[0]).take(MENTIONS).chain(&names[1..]).map(|w| format!("{place} = {w}; ")).collect();
            out.push(edit(source, &[(at, at, cs(&format!("if ((u16)(u32) {x} & 0x{:X}) {{ u32 {}; {me} = {place}; {loads}{stores}{place} = {me}; }}\n", 1u32 << bit, names.join(", "))))]));
        }
    }
    out
}

pub fn moves(source: &[char], name: &[char], asm: &[char]) -> Vec<Text> {
    let Some(l) = read(source, name) else { return vec![] };
    let bit = 16 + (finditer(&re(r"(?:&\s*0[xX][0-9a-fA-F]+0000\b|&\s*\(0x10000)"), &l.part.clean, l.part.opening, l.part.end).len() % 12) as u32;
    let mut out = crowded_end(source, &l, asm, bit);
    out.extend(read_again(source, name, &l, bit));
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    moves(source, name, asm).into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_arm_loads.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        "dead_arm_loads.moves" => Some(list(&moves(&text(a[0]), &text(a[1]), &text(a[2])), |t| s(t))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str, asm: &str) -> Vec<String> {
        moves(&cs(source), &cs("f"), &cs(asm)).into_iter().map(|t| t.into_iter().collect()).collect()
    }

    #[test]
    fn the_members_of_a_test_are_read_in_front_of_it() {
        let out = all("void f(P *p, P *q) {\n    u16 x;\n    x = p->b;\n    if (p->a <= q->a) g(x);\n}\n", "bx lr");
        assert!(out.iter().any(|t| t.contains("x = p->b;\n    if ((u16)(u32) x & 0x10000) { *(u16 *) x = p->a; *(u16 *) x = q->a; } if (p->a <= q->a) g(x);")), "{out:#?}");
        let out = all("void f(P *p, P *q) {\n    u16 x;\n    u32 t;\n    x = p->b;\n    t = *(volatile u16 *) &q->a; if (p->a <= t) g(x);\n}\n", "bx lr");
        assert!(out.iter().any(|t| t.contains("{ *(u16 *) x = q->a; *(u16 *) x = p->a; } t = *(volatile")), "{out:#?}");
        assert!(all("void f(P *p, s32 n) {\n    if (p->a <= n) g();\n}\n", "bx lr").is_empty());
    }

    #[test]
    fn eight_words_live_together_when_the_target_uses_r12() {
        let source = "u32 f(u16 *k) {\n    u32 v;\n    u32 n;\n    v = *k;\n    n = g(v);\n    return n;\n}\n";
        assert!(all(source, "mov r2, r3").is_empty());
        let out = all(source, "mov r12, r3");
        let arm = "if ((u16)(u32) n & 0x10000) { u32 w0_, w1_, w2_, w3_, w4_, w5_, w6_; v = *(volatile u32 *) n; w0_ = *(volatile u32 *) n;";
        assert!(out.iter().any(|t| t.contains(&format!("n = g(v);\n    {arm}")) && t.ends_with("*(volatile u32 *) n = v; }\nreturn n;\n}\n")), "{out:#?}");
    }

    #[test]
    fn a_function_without_return_has_its_arm_at_the_closing_brace() {
        let out = all("void f(u16 *k) {\n    u32 v;\n    v = *k;\n    g(v);\n}\n", "mov r12, r3");
        assert!(out.iter().any(|t| t.contains("g(v);\nif ((u16)(u32) k & 0x10000) { u32 w0_,")), "{out:#?}");
    }

    #[test]
    fn a_return_inside_a_block_ends_no_function() {
        assert!(all("u32 f(u16 *k) {\n    u32 v;\n    v = *k;\n    if (v) { g(); } else { return v; }\n}\n", "mov r12, r3").is_empty());
    }
}
