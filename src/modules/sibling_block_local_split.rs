//! Rust-only repair: one local that two separate blocks each set afresh, given a local per block.
//!
//! ```text
//! s32 var_t6;                                      s32 var_t6;
//!                                                  s32 var_t6_2;
//! if (p) {                                         if (p) {
//!     var_t6 = a->count;                               var_t6 = a->count;
//!     while (var_t6 != 0) { ... var_t6 -= k; }         while (var_t6 != 0) { ... var_t6 -= k; }
//! } else {                                         } else {
//!     var_t6 = b->count;                  ->           var_t6_2 = b->count;
//!     if (var_t6 != 0) { ... var_t6 -= k; }            if (var_t6_2 != 0) { ... var_t6_2 -= k; }
//! }                                                }
//! ```
//!
//! m2c gives two source variables that shared a saved register one name, and the allocator then sees one pseudo whose
//! references and live ranges are the two loops' together: its priority is the sum, and it conflicts with whatever is
//! live in either loop. Two pseudos are ranked on their own, and may take different registers. On a 2,000-instruction
//! N64 model drawer (SN GCC 2.8.1, `-O2`) the loop counter shared by two particle loops, written once per loop, was 85
//! points closer split.
//!
//! Offered for a function-scope `T name;` and a statement `name = value;` (value not mentioning `name`) in a block that
//! holds every later mention of `name` and none of the earlier ones, with at least one earlier mention outside it: the
//! block's mentions, from that statement on, become `name_2` (`_3`, ...), declared after `name`.
//! An incoming goto must still execute the assignment that initializes the new local.

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sibling_block_local_split",
    families: &["sibling_block_local_split"],
    needs: &["source", "name"],
    order: 68,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sibling_block_local_split";
const LIMIT: usize = 6;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

/// Whether a loop or a `goto` back runs from the assignment at `from` to a read of `name` outside `from..to`: that read
/// sees this assignment the next time round, and would not see it in a local of its own.
fn read_round_again(clean: &[char], name: &str, from: usize, to: usize) -> bool {
    let word = re(&format!(r"(?<![\w.>]){name}\b"));
    let set = re(r"\s*=(?!=)");
    super::pure_value_chain_inline::repeated(clean, 0, clean.len()).into_iter().any(|(a, b)| {
        a < from
            && from < b
            && finditer(&word, clean, a, b)
                .iter()
                .map(|m| span(m, 0))
                .find(|&(at, _)| !(from..to).contains(&at))
                .is_some_and(|(_, end)| set.match_at(clean, end).is_none())
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let goto = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let label = re(&format!(r"(?<![\w?:])({IDENT})\s*:(?!:)"));
    let jumps = finditer(&goto, clean, lo, hi);
    let labels = if jumps.is_empty() { vec![] } else { finditer(&label, clean, lo, hi) };
    let decl_re = re_m(&format!(r"^([ \t]*)((?:(?:struct|union|const|volatile|unsigned|signed)\s+)*{IDENT})\s*(\**)\s*({IDENT})\s*;[ \t]*\n"));
    let mut found: Vec<(usize, Text)> = vec![];
    let mut every: Vec<Text> = vec![];
    for d in finditer(&decl_re, clean, lo, hi) {
        let (d_start, d_end) = span(&d, 0);
        let depth = clean[lo..d_start].iter().fold(0i64, |n, &c| n + (c == '{') as i64 - (c == '}') as i64);
        let ty = s(group(clean, &d, 2));
        if depth != 0 || matches!(ty.as_str(), "return" | "goto" | "else" | "case" | "break" | "continue" | "typedef" | "extern") {
            continue;
        }
        let (indent, stars, var) = (s(group(clean, &d, 1)), s(group(clean, &d, 3)), s(group(clean, &d, 4)));
        let v = esc(&var);
        let mention = re(&format!(r"(?<![\w.>]){v}\b"));
        let mentions: Vec<(usize, usize)> =
            finditer(&mention, clean, lo, hi).iter().map(|m| span(m, 0)).filter(|&(a, _)| a < d_start || a >= d_end).collect();
        if mentions.len() < 3 {
            continue;
        }
        let assign = re_m(&format!(r"^[ \t]*{v}\s*=(?!=)\s*([^;{{}}]*);[ \t]*\n"));
        // every block at once: each assignment starts a span to its block's end, the spans apart and holding every
        // mention (an N64 update loop whose four clamps shared one f32: 1750 with one block split, 1175 with all)
        let mut spans: Vec<(usize, usize)> = vec![];
        for a in finditer(&assign, clean, d_end, hi) {
            let (a_start, _) = span(&a, 0);
            if mention.search(group(clean, &a, 1), 0).is_some() || spans.last().is_some_and(|s| a_start < s.1) {
                continue;
            }
            let mut depth = 0i64;
            let open = (lo..a_start).rev().find(|&k| {
                match clean[k] {
                    '}' => depth += 1,
                    '{' if depth == 0 => return true,
                    '{' => depth -= 1,
                    _ => {}
                }
                false
            });
            if let Some(end) = open.and_then(|o| close(clean, o, '{', '}')) {
                spans.push((a_start, end));
            }
        }
        if spans.len() >= 3
            && jumps.is_empty()
            && mentions.iter().all(|m| spans.iter().any(|s| (s.0..s.1).contains(&m.0)))
            && !spans.iter().any(|s| read_round_again(clean, &v, s.0, s.1))
        {
            let mut edits: Vec<Edit> = vec![];
            let mut declarations = String::new();
            let mut number = 1;
            for s in &spans[1..] {
                let fresh = (number + 1..20).map(|n| (n, format!("{var}_{n}"))).find(|c| re(&format!(r"(?<![\w.>]){}\b", esc(&c.1))).search(clean, 0).is_none());
                let Some((n, fresh)) = fresh else { break };
                number = n;
                edits.extend(mentions.iter().filter(|m| (s.0..s.1).contains(&m.0)).map(|m| (m.0, m.1, cs(&fresh))));
                declarations += &format!("{indent}{ty} {stars}{fresh};\n");
            }
            edits.push((d_end, d_end, cs(&declarations)));
            every.push(edit(source, &edits));
        }
        for a in finditer(&assign, clean, d_end, hi) {
            let (a_start, _) = span(&a, 0);
            if mention.search(group(clean, &a, 1), 0).is_some() {
                continue;
            }
            // the innermost block around the statement
            let mut depth = 0i64;
            let mut open = None;
            for k in (lo..a_start).rev() {
                match clean[k] {
                    '}' => depth += 1,
                    '{' if depth == 0 => {
                        open = Some(k);
                        break;
                    }
                    '{' => depth -= 1,
                    _ => {}
                }
            }
            let Some(open) = open else { continue };
            let Some(end) = close(clean, open, '{', '}') else { continue };
            let before: Vec<&(usize, usize)> = mentions.iter().filter(|m| m.0 < a_start).collect();
            let after: Vec<&(usize, usize)> = mentions.iter().filter(|m| m.0 >= a_start).collect();
            if before.is_empty() || before.iter().any(|m| m.0 > open) || after.iter().any(|m| m.0 >= end) || after.len() < 2 {
                continue;
            }
            // Entering at a label after the write can read the original local's value.
            let skips_initializer = labels.iter().any(|target| {
                let (at, _) = span(target, 0);
                (a_start..end).contains(&at) && jumps.iter().any(|jump| {
                    let (from, _) = span(jump, 0);
                    !(a_start..end).contains(&from)
                        && group(clean, jump, 1) == group(clean, target, 1)
                })
            });
            if skips_initializer || read_round_again(clean, &v, a_start, end) {
                continue;
            }
            let fresh = (2..10).map(|n| format!("{var}_{n}")).find(|c| re(&format!(r"(?<![\w.>]){}\b", esc(c))).search(clean, 0).is_none());
            let Some(fresh) = fresh else { continue };
            let mut edits: Vec<Edit> = after.iter().map(|m| (m.0, m.1, cs(&fresh))).collect();
            let star = if stars.is_empty() { String::new() } else { stars.clone() };
            let declared = if star.is_empty() { format!("{ty} {fresh}") } else { format!("{ty} {star}{fresh}") };
            edits.push((d_end, d_end, cs(&format!("{indent}{declared};\n"))));
            found.push((after.len(), edit(source, &edits)));
        }
        // A counted loop that reuses the name: `for (name = 0; ...)` sets it, and every later mention is inside the loop.
        // Shared, a counter with no call in its loop inherits the saved register the earlier index needed (a 1,709-
        // instruction KMC GCC 2.7.2 N64 update: 2663 -> 0 with the nested loop's counter split out).
        let header = re(&format!(r"\bfor\s*\(\s*{v}\s*=(?!=)\s*([^;]*);"));
        for a in finditer(&header, clean, d_end, hi) {
            let (a_start, a_end) = span(&a, 0);
            if mention.search(group(clean, &a, 1), 0).is_some() {
                continue;
            }
            let Some(paren) = (a_start..a_end).find(|&k| clean[k] == '(') else { continue };
            let Some(after_paren) = close(clean, paren, '(', ')') else { continue };
            let Some(brace) = (after_paren..hi).find(|&k| !clean[k].is_whitespace()).filter(|&k| clean[k] == '{') else { continue };
            let Some(end) = close(clean, brace, '{', '}') else { continue };
            let inside = mentions.iter().filter(|m| m.0 >= a_start).count();
            if inside == mentions.len() || mentions.iter().any(|m| m.0 >= end) {
                continue;
            }
            // A label inside the loop lets a jump from outside arrive without the header's write.
            if labels.iter().any(|target| {
                let (at, _) = span(target, 0);
                (a_start..end).contains(&at)
                    && jumps.iter().any(|jump| !(a_start..end).contains(&span(jump, 0).0) && group(clean, jump, 1) == group(clean, target, 1))
            }) {
                continue;
            }
            let Some(fresh) = (2..10).map(|n| format!("{var}_{n}")).find(|c| re(&format!(r"(?<![\w.>]){}\b", esc(c))).search(clean, 0).is_none()) else { continue };
            let mut edits: Vec<Edit> = mentions.iter().filter(|m| m.0 >= a_start).map(|m| (m.0, m.1, cs(&fresh))).collect();
            let declared = if stars.is_empty() { format!("{ty} {fresh}") } else { format!("{ty} {stars}{fresh}") };
            edits.push((d_end, d_end, cs(&format!("{indent}{declared};\n"))));
            found.push((usize::MAX, edit(source, &edits)));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    every.into_iter().take(2).chain(found.into_iter().take(LIMIT).map(|f| f.1)).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sibling_block_local_split.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 p) {\n    s32 n;\n    s32 k;\n    if (p) {\n        n = a();\n        while (n != 0) {\n            n -= 3;\n        }\n    } else {\n        n = b();\n        if (n != 0) {\n            k = n * 3;\n            n -= k;\n        }\n    }\n}\n";

    #[test]
    fn gives_the_second_block_its_own_local() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 1);
        let t = s(&res[0].1);
        assert!(t.contains("    s32 n;\n    s32 n_2;\n    s32 k;\n"), "{t}");
        assert!(t.contains("n = a();\n        while (n != 0) {\n            n -= 3;"), "{t}");
        assert!(t.contains("n_2 = b();\n        if (n_2 != 0) {\n            k = n_2 * 3;\n            n_2 -= k;"), "{t}");
    }

    #[test]
    fn splits_every_block_at_once() {
        let block = "    {\n        m = p[0];\n        g(m);\n    }\n";
        let src = format!("void f(f32 *p) {{\n    f32 m;\n{block}{block}{block}}}\n");
        let got = s(&variants(&cs(&src), &cs("f"))[0].1);
        assert!(got.contains("f32 m;\n    f32 m_2;\n    f32 m_3;\n"), "{got}");
        assert!(got.contains("g(m_2);") && got.contains("g(m_3);"), "{got}");
    }

    #[test]
    fn leaves_a_name_read_after_both_blocks() {
        let src = SRC.replace("    }\n}\n", "    }\n    g(n);\n}\n");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_set_that_reads_itself() {
        let src = SRC.replace("n = b();", "n = n + b();");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn gives_a_reusing_counted_loop_its_own_counter() {
        let src = "void f(void) {\n    s32 slot;\n    slot = pick();\n    g(slot);\n    h(slot);\n    while (more()) {\n        for (slot = 0; slot < 3; slot++) {\n            out[slot] = 0;\n        }\n    }\n}\n";
        let got = variants(&cs(src), &cs("f"));
        assert!(got.iter().any(|(_, t)| s(t).contains("for (slot_2 = 0; slot_2 < 3; slot_2++) {\n            out[slot_2] = 0;")
            && s(t).contains("    g(slot);")), "{}", got.len());
        // read after the loop: the name carries the counter out
        let read = src.replace("    }\n}\n", "    }\n    k(slot);\n}\n");
        assert!(!variants(&cs(&read), &cs("f")).iter().any(|(_, t)| s(t).contains("slot_2 = 0;")));
    }

    #[test]
    fn leaves_a_value_a_jump_back_reads() {
        let src = "void f(s32 p) {\n    s32 n;\n    n = 3;\nl:\n    g(n);\n    if (p) {\n        n = p - 1;\n        p = n;\n        if (n > 0) {\n            goto l;\n        }\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_two_sets_in_one_block() {
        let src = "void f(void) {\n    s32 n;\n    {\n        n = a();\n        g(n);\n        n = b();\n        h(n);\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_an_external_entry_that_skips_the_second_assignment() {
        let src = "void f(s32 p) {
    s32 input;
    if (p) {
        input = from_primary();
        goto apply_input;
    } else {
        input = from_secondary();
apply_input:
        observe(input);
        consume(input);
    }
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn allows_an_incoming_jump_to_the_assignment_itself() {
        let src = SRC.replace("    n = b();", "before_set:\n        n = b();")
            .replace("n -= 3;", "n -= 3;\n            if (p < 0) goto before_set;");
        assert_eq!(variants(&cs(&src), &cs("f")).len(), 1);
    }
}
