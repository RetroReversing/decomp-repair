//! Rust-only repair: the end of a one-shot `do { ... } while (0);` fence moved down past the plain statements after it
//! and the first compound statement (an `if`/`else` chain, a loop, a `switch` or a block) that follows them.
//!
//! A `do { } while (0)` puts loop notes around its body, and GCC 2.7.2's first scheduler (`sched.c`) treats a loop
//! note as a barrier: nothing crosses it. A signed division by a power of two (`(u0 & 0xC0) / 64`) expands to an
//! `and`, a branch over the rounding add, and the shift at the join, so the shift and what uses it sit in the block
//! after the branch. When the fence closes there, the shift and its add stay above the closing note; the target
//! schedules them below the table load that follows (`tpage += D_801BE0F8[clut]`), in the same block as the `if`'s
//! test loads, and the register allocator then sees the shift's input live across that load and keeps it out of `$a0`.
//! In an SN GCC 2.7.2 `-O2` textured-mesh emitter (4,518 instructions, two copies of a UV/texture-page block, each
//! fenced and followed by `tpage += table[clut];` and a fog `if`), closing each fence after the fog `if` instead of
//! before the table add matched it (650 -> 0; each copy alone 650 -> 230 and 650 -> 420). Moving only the plain
//! statement in (`fence_edge_in`) made it worse (1915), so the move has to take the plain run and the branch together.
//! This is one function's evidence; the barrier rule is read from `sched.c`.
//!
//! Each child moves one fence's `} while (0);` past the next up to three plain statements and the compound statement
//! after them; one more child does it for every such fence at once (copies of one block usually need the same edge).
//! Statements that a `break`, `continue`, `case` or label inside would rebind to the fence, declarations, and
//! anything the statement scanner cannot delimit (a bare macro line) stop the run.
use super::csource::strip;
use super::integer_repair_support::view;
use super::pattern_repairs::{close, finditer, re, slice};
use super::statement_scope_weight::{breaks_out, statement_end};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fence_end_through_branch",
    families: &["fence_end_through_branch"],
    needs: &["source", "name"],
    order: 1002,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "fence_end_through_branch";
const LIMIT: usize = 24;
const PLAIN_RUN: usize = 3;

type Text = Vec<char>;

/// Statements that may not move into a fence: keywords that open or jump, labels and declarations.
const NOT_PLAIN: &str = r"(?:else|do|case|default|return|goto|break|continue|typedef|static|extern|struct|union|enum|const|volatile|register|unsigned|signed)\b|[A-Za-z_]\w*\s*:(?!:)|[A-Za-z_]\w*(?:\s+\**\s*|\s*\*+\s+)[A-Za-z_]\w*\s*(?:\[|=|;|,)";

/// The first non-whitespace position in `clean[at..stop]`.
fn solid(clean: &[char], at: usize, stop: usize) -> Option<usize> {
    (at..stop.min(clean.len())).find(|&i| !clean[i].is_whitespace())
}

/// A compound statement: an `if`, a loop, a `switch` or a nested block.
fn compound(text: &[char]) -> bool {
    if text.first() == Some(&'{') {
        return text.last() == Some(&'}');
    }
    re(r"(?:if|for|while|switch)\s*\(").match_at(text, 0).is_some() && text.last() == Some(&'}')
}

/// One expression statement: ends with `;`, no braces or directives, not a keyword, label or declaration.
fn plain(text: &[char]) -> bool {
    !text.is_empty()
        && text.last() == Some(&';')
        && !text.iter().any(|c| "{}#".contains(*c))
        && re(NOT_PLAIN).match_at(text, 0).is_none()
        && re(r"(?:if|for|while|switch)\s*\(").match_at(text, 0).is_none()
}

/// For the fence whose latch spans `shut..stop`, where the latch should move to: the end of the first compound
/// statement after it, reached through at most `PLAIN_RUN` plain statements.
fn new_end(clean: &[char], stop: usize, limit: usize) -> Option<usize> {
    let mut at = stop;
    for _ in 0..=PLAIN_RUN {
        let hit = solid(clean, at, limit)?;
        if clean[hit] == '}' {
            return None;
        }
        let end = statement_end(clean, hit, limit).ok()??;
        if end <= hit || end > limit {
            return None;
        }
        let text = strip(slice(clean, hit, end));
        if breaks_out(slice(clean, hit, end)).unwrap_or(true) {
            return None;
        }
        if compound(&text) {
            return Some(end);
        }
        if !plain(&text) {
            return None;
        }
        at = end;
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let latch_re = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    // (brace, stop, new end): the body's closing brace, the latch's end, and where the latch goes.
    let mut moves: Vec<(usize, usize, usize)> = vec![];
    for hit in finditer(&re(r"\bdo\s*\{"), clean, part.opening, part.end) {
        let opening = hit[1].unwrap() - 1;
        let Some(shut) = close(clean, opening, '{', '}').filter(|&s| s != 0) else { continue };
        let Some(latch) = latch_re.match_at(clean, shut) else { continue };
        let stop = latch[1].unwrap();
        if let Some(end) = new_end(clean, stop, part.end) {
            moves.push((shut - 1, stop, end));
        }
    }
    // The latch's own text (`} while (0);`), taken from the source with its spacing.
    let apply = |chosen: &[(usize, usize, usize)]| -> Text {
        let mut text: Text = vec![];
        let mut at = 0;
        for &(shut, stop, end) in chosen {
            let latch: Text = slice(source, shut, stop).to_vec();
            text.extend(slice(source, at, shut));
            // Drop the indentation before the latch.
            while text.last().is_some_and(|c| *c == ' ' || *c == '\t') {
                text.pop();
            }
            let line_start = source[..shut].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let indent: Text = source[line_start..shut].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
            if text.last() == Some(&'\n') {
                // The latch had its own line: drop that line, keep the moved statements' lines, and end with it.
                let mut skip = stop;
                while skip < end && (source[skip] == ' ' || source[skip] == '\t') {
                    skip += 1;
                }
                if skip < end && source[skip] == '\n' {
                    skip += 1;
                }
                text.extend(slice(source, skip, end));
                text.push('\n');
                text.extend(indent.iter());
                text.extend(latch.iter());
            } else {
                text.extend(slice(source, stop, end));
                text.push(' ');
                text.extend(latch.iter());
            }
            at = end;
        }
        text.extend(slice(source, at, source.len()));
        text
    };
    let mut out: Vec<(Text, Text)> = vec![];
    for one in &moves {
        out.push((cs(FAMILY), apply(std::slice::from_ref(one))));
    }
    if moves.len() > 1 {
        out.push((cs(FAMILY), apply(&moves)));
    }
    let mut seen: Vec<(Text, Text)> = vec![];
    for item in out {
        if item.1 != source && !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen.truncate(LIMIT);
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fence_end_through_branch.variants" => {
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

    #[test]
    fn closes_the_fence_after_the_branch_that_follows_a_plain_statement() {
        let src = "void f(void) {\n    do {\n    t = (v & 0xC0) / 16 + (u & 0xC0) / 64;\n    u = (u & 0x3F) << 4;\n    } while (0);\n    t += tab[c];\n    if (lim - 0xA0 < z) {\n        t += k;\n    }\n    emit(t);\n}\n";
        let want = "void f(void) {\n    do {\n    t = (v & 0xC0) / 16 + (u & 0xC0) / 64;\n    u = (u & 0x3F) << 4;\n    t += tab[c];\n    if (lim - 0xA0 < z) {\n        t += k;\n    }\n    } while (0);\n    emit(t);\n}\n";
        let got = run(src);
        assert!(got.iter().any(|t| t == want), "{got:#?}");
    }

    #[test]
    fn moves_every_fence_at_once_too() {
        let block = "    do {\n    a = b;\n    } while (0);\n    c = d;\n    if (c) {\n        e();\n    }\n";
        let src = format!("void f(void) {{\n{block}{block}}}\n");
        let got = run(&src);
        assert_eq!(got.len(), 3, "{got:#?}");
        let moved = "    do {\n    a = b;\n    c = d;\n    if (c) {\n        e();\n    }\n    } while (0);\n";
        assert!(got.iter().any(|t| *t == format!("void f(void) {{\n{moved}{moved}}}\n")), "{got:#?}");
    }

    #[test]
    fn stops_at_declarations_jumps_and_the_block_end() {
        assert!(run("void f(void) {\n    do {\n    a = b;\n    } while (0);\n    c = d;\n}\n").is_empty());
        assert!(run("void f(void) {\n    do {\n    a = b;\n    } while (0);\n    int c = d;\n    if (c) {\n        e();\n    }\n}\n").is_empty());
        assert!(run("void f(void) {\n    for (;;) {\n    do {\n    a = b;\n    } while (0);\n    if (a) {\n        break;\n    }\n    }\n}\n").is_empty());
    }

    #[test]
    fn takes_a_branch_right_after_the_fence() {
        let src = "void f(void) {\n    do {\n    a = b;\n    } while (0);\n    if (a) {\n        e();\n    } else {\n        g();\n    }\n    h();\n}\n";
        let want = "void f(void) {\n    do {\n    a = b;\n    if (a) {\n        e();\n    } else {\n        g();\n    }\n    } while (0);\n    h();\n}\n";
        let got = run(src);
        assert!(got.iter().any(|t| t == want), "{got:#?}");
    }
}
