//! shadowed_lead_local: a function's local that only its first statements use, and that later blocks declare again, the
//! other way round: a block of its own for the first statements, and the function's local for (some of) those blocks.
//!
//! ```text
//! s32 a;                                       s32 a;
//! a = o->x != 0 ? 4 : 0;                       { s32 __lead_a;
//! if (o->y != 0) a |= 2;                         __lead_a = o->x != 0 ? 4 : 0;
//! mask = o->z != 0 ? a | 1 : a;                  if (o->y != 0) __lead_a |= 2;
//! switch (mask) {                       ->       mask = o->z != 0 ? __lead_a | 1 : __lead_a; }
//! case 1: { s32 a; a = f(o); g(a); break; }    switch (mask) {
//! case 2: { s32 a; a = h(o); g(a); break; }    case 1: { a = f(o); g(a); break; }
//! }                                            case 2: { s32 a; a = h(o); g(a); break; } }
//! ```
//!
//! Why (GCC; seen with old_agbcc `-O2 -mthumb-interwork`): one variable is one pseudo-register, so each block that uses
//! the function's local adds its references to one priority in global.c and gives it one register everywhere, while a
//! block's own local is allocated by itself. Which blocks shared the local can only be told by the registers. In a
//! 551-instruction Thumb movement routine the exact C has the lead in a local of its own and three of six cases on the
//! function's local; either half alone, or a fourth case, is thousands worse, so a search one step at a time never
//! gets there.
//!
//! The program is the same: the blocks' own locals start undefined, so nothing they read comes from before, and nothing
//! reads the function's local after them.
//!
//! No JSON rule can carry this: it needs the scopes of every declaration of one name, and a subset of them per child.
use super::csource::{blank, find};
use super::statement_spans::{declaration, statement_end, uses, word};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "shadowed_lead_local";
const SOME: &str = "shadowed_lead_local_some";
const REST: &str = "shadowed_lead_local_rest";
/// The subsets of `SOME`; the others are `REST`. The app judges every child of a family this small before it gives up.
const MOST_SOME: usize = 24;
/// Above this many blocks only all of them, all but one and one at a time are offered.
const MAX_SUBSET_BLOCKS: usize = 6;
const MAX_CHILDREN: usize = 64;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, SOME, REST],
    needs: &["source", "name"],
    order: 642,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// What stands before a name in its statement is a type, perhaps with other names of the same declaration.
fn declares(before: &str) -> bool {
    let first = before.split(',').next().unwrap_or("").trim_start();
    let kind = first.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("");
    let rest = first[kind.len()..].trim();
    !kind.is_empty()
        && !["return", "goto", "case", "else", "do", "sizeof"].contains(&kind)
        && before.bytes().all(|c| word(c) || c.is_ascii_whitespace() || b"*,".contains(&c))
        && (!before.contains(',') || !rest.is_empty())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    if !source.iter().all(char::is_ascii) {
        return vec![];
    }
    let text: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    let b = clean.as_bytes();
    let Some(open) = (start..end).find(|&i| b[i] == b'{') else { return vec![] };
    if clean[open..end].contains('#') {
        return vec![];
    }
    // the function's own declarations, and the first statement after them
    let mut own: Vec<(&str, &str)> = vec![];
    let mut at = open + 1;
    while let Some(stop) = b[at..end].iter().position(|&c| c == b';').map(|p| at + p + 1) {
        let Some(found) = declaration(&clean[at..stop]) else { break };
        own.push(found);
        at = stop;
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (kind, local) in own {
        let lead = format!("__lead_{local}");
        if clean.contains(&lead) {
            continue;
        }
        // the blocks that declare it again, as (declaration, its end, the block's end)
        let every = uses(b, local, at, end);
        let mut blocks: Vec<(usize, usize, usize)> = vec![];
        let mut foreign = false;
        for &u in &every {
            let line = b[..u].iter().rposition(|&c| b";{}".contains(&c)).unwrap_or(0) + 1;
            if blocks.iter().any(|x| x.0 <= u && u < x.2) {
                // declared again further in: which of the two a use means is no longer simple
                foreign |= !blocks.iter().any(|x| x.0 == line) && declares(&clean[line..u]);
                continue;
            }
            let from = line;
            let Some(stop) = b[u..].iter().position(|&c| c == b';').map(|p| u + p + 1) else { continue };
            if declaration(&clean[from..stop]) != Some((kind, local)) {
                // of another type, with a value, or among others
                foreign |= declares(&clean[from..u]);
                continue;
            }
            let mut depth = 0i32;
            let close = (stop..end).find(|&i| {
                depth += (b[i] == b'{') as i32 - (b[i] == b'}') as i32;
                depth < 0
            });
            if let Some(close) = close {
                blocks.push((from, stop, close));
            }
        }
        let mut outside: Vec<usize> = every.iter().copied().filter(|&u| !blocks.iter().any(|x| x.0 <= u && u < x.2)).collect();
        if blocks.is_empty() || foreign {
            continue;
        }
        // a later block may use the function's local without a declaration of its own (`case 7: { a = f(o); g(a); }`)
        let lead_ends = outside.partition_point(|&u| u < blocks[0].0);
        let later = outside.len() > lead_ends;
        outside.truncate(lead_ends);
        let (Some(&first), Some(&last)) = (outside.first(), outside.last()) else { continue };
        if outside.len() < 2 {
            continue;
        }
        // the whole statements of the body that hold those uses
        let (mut s, mut span) = (at, None);
        while let Some(e) = statement_end(b, s).filter(|&e| e <= end) {
            if span.is_none() && first < e {
                span = Some(s);
            }
            if last < e {
                break;
            }
            s = e;
        }
        let Some((from, to)) = span.and_then(|f| Some((f, statement_end(b, s)?))) else { continue };
        if to > blocks[0].0 || clean[from..to].contains("goto ") || !clean[from..to].contains('=') {
            continue;
        }
        // what the lead leaves must not be what the later use reads
        if later {
            // the blocks with their own local read that one, on paths the check would have to follow
            let mut body = blank(source);
            for &u in every.iter().filter(|&&u| blocks.iter().any(|x| x.0 <= u && u < x.2)) {
                body[u..u + local.len()].fill('_');
            }
            if !super::rules::never_read_after(&body, open, end, to, &cs(local)) {
                continue;
            }
        }
        let from = from + b[from..].iter().take_while(|c| c.is_ascii_whitespace()).count();
        let mut head = format!("{}{{ {kind}{}{lead};\n    ", &text[..from], if kind.ends_with('*') { "" } else { " " });
        let mut seen = from;
        for &u in &outside {
            head.push_str(&text[seen..u]);
            head.push_str(&lead);
            seen = u + local.len();
        }
        head.push_str(&text[seen..to]);
        head.push_str(" }");
        let n = blocks.len();
        let all = (1usize << n.min(20)) - 1;
        let mut masks: Vec<usize> = if n <= MAX_SUBSET_BLOCKS {
            (1..=all).collect()
        } else if n <= 20 {
            std::iter::once(all).chain((0..n).map(|k| all & !(1 << k))).chain((0..n).map(|k| 1 << k)).collect()
        } else {
            vec![]
        };
        // every block first, then the counts with the most subsets: with six blocks 20 of the 62 others have three
        masks.sort_by_key(|&m| (m != all, (2 * m.count_ones() as i32 - n as i32).abs()));
        for (at, mask) in masks.into_iter().enumerate() {
            let mut child = head.clone();
            let mut seen = to;
            for (_, x) in blocks.iter().enumerate().filter(|(k, _)| mask >> k & 1 == 1) {
                child.push_str(&text[seen..x.0]);
                seen = x.1;
            }
            child.push_str(&text[seen..]);
            out.push((cs(if mask == all { FAMILY } else if at <= MOST_SOME { SOME } else { REST }), cs(&child)));
            if out.len() == MAX_CHILDREN {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shadowed_lead_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(c: &str) -> Vec<(String, String)> {
        variants(&cs(c), &cs("f")).into_iter().map(|(a, b)| (a.iter().collect(), b.iter().collect())).collect()
    }

    const BEFORE: &str = "void f(Rec *o) {\n    s32 mask;\n    s32 a;\n\n    a = o->x ? 4 : 0;\n    if (o->y)\n        a |= 2;\n    mask = o->a ? a | 1 : a;\n    switch (mask) {\n    case 1: {\n        s32 a;\n        a = g(o);\n        h(a);\n        break;\n    }\n    case 2: {\n        s32 a;\n        a = k(o);\n        h(a);\n        break;\n    }\n    }\n}\n";

    #[test]
    fn lead_gets_a_block_and_the_blocks_share_the_local() {
        let got = children(BEFORE);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].0, FAMILY);
        assert_eq!(got[0].1, "void f(Rec *o) {\n    s32 mask;\n    s32 a;\n\n    { s32 __lead_a;\n    __lead_a = o->x ? 4 : 0;\n    if (o->y)\n        __lead_a |= 2;\n    mask = o->a ? __lead_a | 1 : __lead_a; }\n    switch (mask) {\n    case 1: {\n        a = g(o);\n        h(a);\n        break;\n    }\n    case 2: {\n        a = k(o);\n        h(a);\n        break;\n    }\n    }\n}\n");
        // one block of the two keeps its own
        assert!(got[1..].iter().all(|(f, c)| f == SOME && c.matches("s32 a;").count() == 2));
    }

    #[test]
    fn a_later_read_of_the_functions_local_refuses() {
        assert!(children(&BEFORE.replace("    }\n}\n", "    }\n    h(a);\n}\n")).is_empty());
    }

    #[test]
    fn a_later_block_that_sets_the_functions_local_first_keeps_it() {
        let c = BEFORE.replace("    }\n    }\n}\n", "    }\n    case 3: {\n        a = m(o);\n        h(a);\n        break;\n    }\n    }\n}\n");
        let got = children(&c);
        assert_eq!(got.len(), 3);
        assert!(got.iter().all(|(_, c)| c.contains("__lead_a |= 2;") && c.contains("case 3: {\n        a = m(o);\n        h(a);")));
        assert!(children(&c.replace("a = m(o);", "a += m(o);")).is_empty());
        // set on both arms in a block of its own: no read of the function's local
        assert_eq!(children(&c.replace("        a = k(o);\n", "        if (o->y) { a = k(o); } else { a = 1; }\n")).len(), 3);
    }

    #[test]
    fn about_half_the_blocks_come_first_and_a_family_stays_small() {
        let case = |n: usize| format!("    case {n}: {{\n        s32 a;\n        a = g(o);\n        h(a);\n        break;\n    }}\n");
        let c = format!("void f(Rec *o) {{\n    s32 a;\n    a = o->x;\n    p(a);\n    switch (o->y) {{\n{}    }}\n}}\n", (0..6).map(case).collect::<String>());
        let got = children(&c);
        assert_eq!(got.len(), 63);
        assert!(got[1..21].iter().all(|(f, c)| f == SOME && c.matches("s32 a;").count() == 4));
        assert_eq!(got.iter().filter(|x| x.0 == SOME).count(), MOST_SOME);
    }

    #[test]
    fn another_type_or_no_second_declaration_refuses() {
        assert!(children(&BEFORE.replace("        s32 a;", "        u16 a;")).is_empty());
        assert!(children(&BEFORE.replace("        s32 a;\n", "")).is_empty());
        assert!(children(&BEFORE.replace("        s32 a;\n        a = k(o);", "        s32 b, a;\n        a = k(o);")).is_empty());
        assert!(children(&BEFORE.replace("        s32 a;\n        a = k(o);", "        s32 a = k(o);")).is_empty());
    }

    #[test]
    fn many_blocks_are_not_every_subset() {
        let case = |n: usize| format!("    case {n}: {{\n        s32 a;\n        a = g(o);\n        h(a);\n        break;\n    }}\n");
        let c = format!("void f(Rec *o) {{\n    s32 a;\n    a = o->x;\n    p(a);\n    switch (o->y) {{\n{}    }}\n}}\n", (0..9).map(case).collect::<String>());
        assert_eq!(children(&c).len(), 1 + 9 + 9);
    }
}
