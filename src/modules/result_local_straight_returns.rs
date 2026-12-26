//! Rust-only repair: m2c's single exit, one result local set on every path and returned at the end, written as a
//! `return` at each assignment.
//!
//! ```text
//!         if (c) {                                     if (c) {
//! block_5:                                     block_5:
//!             r = p->m2;                                   return p->m2;
//!         } else {                                     } else {
//!             ...                                          ...
//!             goto loop_2;             ->                  goto loop_2;
//!         }                                            }
//!     } else {                                     } else {
//!         f();                                         f();
//! block_8:                                     block_8:
//!         r = 0;                                       return 0;
//!     }                                            }
//!     return r;                                }
//! }
//! ```
//!
//! The local is a pseudo of its own whose value is copied to the return register once, at the join; a `return` puts
//! each value there directly. Every assignment must run straight to the last `return r;`: through closing braces,
//! skipped `else` arms, labels, a `break` out of a `switch` or loop, or a `goto`. One that doesn't, or any other
//! mention of the local, and there is no child: `result_constant_returns` and the `flag_result` rules read presets and
//! literals, and neither follows labels. A JSON rule can't say it: what follows each assignment has to be walked.
//!
//! A 60-instruction GBA key-table lookup (gcc-3.0-gba -Os): 50 -> 0, the only edit that got it there.
use super::integer_repair_support::{address_taken, edit, view};
use super::pattern_repairs::{close, finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "result_local_straight_returns",
    families: &["result_local_straight_returns"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "result_local_straight_returns";
/// The most steps followed from one assignment (a `goto` could go round for ever).
const STEPS: usize = 200;
type Text = Vec<char>;

fn space(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn word(t: &[char], i: usize) -> String {
    t[i.min(t.len())..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').collect()
}

/// The end of the statement at `i`: a block, an `if` with its `else`s, a loop, or up to the semicolon.
fn statement_end(t: &[char], i: usize) -> Option<usize> {
    let i = space(t, i);
    if t.get(i) == Some(&'{') {
        return close(t, i, '{', '}');
    }
    let w = word(t, i);
    match w.as_str() {
        "if" | "while" | "for" | "switch" => {
            let paren = space(t, i + w.len());
            let mut end = statement_end(t, close(t, paren, '(', ')')?)?;
            if w == "if" && word(t, space(t, end)) == "else" {
                end = statement_end(t, space(t, end) + 4)?;
            }
            Some(end)
        }
        "do" => {
            let end = statement_end(t, i + 2)?;
            Some((end..t.len()).find(|&k| t[k] == ';')? + 1)
        }
        _ => Some((i..t.len()).find(|&k| t[k] == ';')? + 1),
    }
}

/// The word that owns the block opened at `brace`: `for`, `while`, `do`, `switch`, `if`, `else`, or nothing.
fn owner(t: &[char], opening: usize, brace: usize) -> String {
    let mut i = brace;
    while i > opening && t[i - 1].is_whitespace() {
        i -= 1;
    }
    if t[i - 1] == ')' {
        let mut depth = 0i32;
        while i > opening {
            i -= 1;
            match t[i] {
                ')' => depth += 1,
                '(' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                break;
            }
        }
        while i > opening && t[i - 1].is_whitespace() {
            i -= 1;
        }
    }
    let mut start = i;
    while start > opening && (t[start - 1].is_alphanumeric() || t[start - 1] == '_') {
        start -= 1;
    }
    t[start..i].iter().collect()
}

/// The brace that opens the block `at` stands in, below the function's own.
fn enclosing(t: &[char], opening: usize, at: usize) -> Option<usize> {
    let mut depth = 0i32;
    for i in (opening..at).rev() {
        match t[i] {
            '}' => depth += 1,
            '{' if depth == 0 => return Some(i),
            '{' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Whether control goes from `at` to `last`, the final `return`, with nothing done on the way.
fn runs_to(t: &[char], opening: usize, mut at: usize, last: usize) -> Option<bool> {
    for _ in 0..STEPS {
        at = space(t, at);
        if at == last {
            return Some(true);
        }
        match t.get(at)? {
            ';' => {
                at += 1;
                continue;
            }
            '}' => {
                let brace = enclosing(t, opening, at)?;
                if brace == opening || matches!(owner(t, opening, brace).as_str(), "for" | "while" | "do") {
                    return Some(false);
                }
                at += 1;
                continue;
            }
            _ => {}
        }
        let w = word(t, at);
        let after = space(t, at + w.len());
        match w.as_str() {
            "" => return Some(false),
            "else" => at = statement_end(t, at + 4)?,
            "break" => {
                let mut brace = enclosing(t, opening, at)?;
                loop {
                    if brace == opening {
                        return Some(false);
                    }
                    let kind = owner(t, opening, brace);
                    if matches!(kind.as_str(), "for" | "while" | "switch" | "do") {
                        let end = close(t, brace, '{', '}')?;
                        at = if kind == "do" { (end..t.len()).find(|&k| t[k] == ';')? + 1 } else { end };
                        break;
                    }
                    brace = enclosing(t, opening, brace)?;
                }
            }
            "goto" => {
                let label = word(t, after);
                let places = finditer(&re(&format!(r"(?<![\w?])(?<!goto ){label}\s*:(?!:)")), t, opening, t.len());
                let [place] = places.as_slice() else { return Some(false) };
                at = place[1]?;
            }
            "case" => at = (at..t.len()).find(|&k| t[k] == ':')? + 1,
            _ if t.get(after) == Some(&':') && t.get(after + 1) != Some(&':') => at = after + 1,
            _ => return Some(false),
        }
    }
    Some(false)
}

fn child(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let (t, opening) = (&part.clean[..part.end], part.opening);
    let last = finditer(&re(r"\breturn\s+([A-Za-z_]\w*)\s*;\s*\}\s*$"), t, opening, part.end).pop()?;
    let local: String = group(t, &last, 1).iter().collect();
    let end = last[0]?;
    let declared = finditer(&re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*[ \t*]{local}[ \t]*;[ \t]*\n")), t, opening, end);
    let [declaration] = declared.as_slice() else { return None };
    if address_taken(part.body(), &cs(&local)) {
        return None;
    }
    let sets = finditer(&re(&format!(r"(?<![\w.>*])(?<!\* ){local}\s*=(?!=)\s*([^;{{}}]+);")), t, declaration[1]?, end);
    // the declaration, the last return and one mention in each assignment: nothing else reads or steps it
    if sets.len() < 2 || finditer(&re(&format!(r"\b{local}\b")), t, opening, part.end).len() != sets.len() + 2 {
        return None;
    }
    let mut edits: Vec<Edit> = vec![(declaration[0]?, declaration[1]?, vec![])];
    for set in &sets {
        let (a, b) = (set[0]?, set[1]?);
        // a whole statement, not part of a condition or a `for`
        let before = t[..a].iter().rposition(|c| !c.is_whitespace())?;
        if !(matches!(t[before], ';' | '{' | '}' | ':' | ')') || word_before(t, before) == "else") || !runs_to(t, opening, b, end)? {
            return None;
        }
        edits.push((a, set[2]?, cs("return ")));
    }
    let semicolon = (end..part.end).find(|&k| t[k] == ';')? + 1;
    let before = t[..end].iter().rposition(|c| !c.is_whitespace())?;
    if t[before] == ':' {
        edits.push((end, semicolon, cs(";"))); // a label needs a statement
    } else {
        edits.push((before + 1, semicolon, vec![]));
    }
    Some(edit(source, &edits))
}

fn word_before(t: &[char], last: usize) -> String {
    let start = t[..=last].iter().rposition(|c| !(c.is_alphanumeric() || *c == '_')).map_or(0, |i| i + 1);
    t[start..=last].iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    child(source, name).into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "result_local_straight_returns.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const LOOKUP: &str = "int f(int k) {\n    Row *p;\n    int r;\n\n    if (k != 3) {\n        p = rows;\n        if (p->a != 0) {\nloop_2:\n            if (p->a == k) {\nblock_5:\n                r = p->b;\n            } else {\n                p++;\n                if (p->a == 0) {\n                    goto block_8;\n                }\n                goto loop_2;\n            }\n        } else {\n            goto block_8;\n        }\n    } else {\n        none();\nblock_8:\n        r = 0;\n    }\n    return r;\n}\n";

    #[test]
    fn a_result_set_on_every_path_is_returned_where_it_is_set() {
        let want = LOOKUP.replace("    int r;\n", "").replace("r = p->b;", "return p->b;").replace("r = 0;", "return 0;").replace("\n    return r;", "");
        assert_eq!(run(LOOKUP), vec![want]);
    }

    #[test]
    fn follows_breaks_and_gotos_to_the_last_return() {
        let source = "int f(int k) {\n    int r;\n    switch (k) {\n    case 1:\n        r = 4;\n        break;\n    case 2:\n        r = g();\n        goto out;\n    default:\n        r = 0;\n    }\nout:\n    return r;\n}\n";
        let made = run(source);
        assert_eq!(made.len(), 1);
        assert!(made[0].contains("return 4;\n        break;") && made[0].contains("return g();\n        goto out;"), "{made:?}");
        assert!(made[0].ends_with("out:\n    ;\n}\n"), "{made:?}");
    }

    #[test]
    fn leaves_a_result_that_is_read_or_set_again() {
        // work after the assignment, a preset, a set in a loop, a read, an address
        for (from, to) in [
            ("r = 0;", "r = 0;\n        g();"),
            ("    if (k != 3) {", "    r = 1;\n    if (k != 3) {"),
            ("p++;", "p++; r = 2;"),
            ("none();", "none(r);"),
            ("none();", "none(&r);"),
        ] {
            assert!(run(&LOOKUP.replacen(from, to, 1)).is_empty(), "{to}");
        }
        assert!(run("int f(int k) {\n    int r;\n    do {\n        r = g();\n    } while (k);\n    if (k) {\n        r = 1;\n    }\n    return r;\n}\n").is_empty());
    }
}
