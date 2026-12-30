//! A run of `if`s that only adjust locals a following `if` or loop tests, fenced as one.
//!
//! KMC GCC 2.7.2 (`-O2`), an N64 gearbox: `high = 6; low = 2; ... if (A) { low++; if (B) { low++; } } if (C) { high--;
//! } if (gear >= low && gear <= high) { ... }`. The target keeps the two bounds apart from the loop that follows; the
//! loop notes of `do { ... } while (0)` around the whole run give that (340 -> 0). The fence rules wrap one statement or
//! a run of stores, not a run of `if`s: matching the braces of nested `if`s takes a scan.
//!
//! The fence changes no meaning: the run holds only `if`, `else` and assignments or steps of plain locals, so there is
//! no `break`, `continue`, label or `case` for the new loop to capture.
use super::integer_repair_support::{view, View, IDENT};
use super::pattern_repairs::{close, close_paren, re};
use super::cs;

const FAMILY: &str = "bound_adjusting_if_run_fence";

pub const REPAIR_META: super::RustRepairMeta = super::RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 189,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const MOST_CHILDREN: usize = 3;

fn space(clean: &[char], mut at: usize, end: usize) -> usize {
    while at < end && clean[at].is_whitespace() {
        at += 1;
    }
    at
}

fn word_at(clean: &[char], at: usize, word: &str) -> bool {
    let n = word.len();
    clean.len() >= at + n
        && clean[at..at + n].iter().copied().eq(word.chars())
        && !clean.get(at + n).is_some_and(|c| c.is_alphanumeric() || *c == '_')
}

/// The end of the `if (...) {...} [else if (...) {...}] [else {...}]` at `at`, every body made of such `if`s and plain
/// local updates, whose names go to `written`.
fn pure_if(clean: &[char], at: usize, end: usize, written: &mut Vec<String>) -> Option<usize> {
    if !word_at(clean, at, "if") {
        return None;
    }
    let open = space(clean, at + 2, end);
    if clean.get(open) != Some(&'(') {
        return None;
    }
    let shut = close_paren(clean, open)?;
    // a condition that sets a local would be one of the run's writes too: leave those runs alone
    if re(r"(?<![=!<>])=(?!=)|(?:<<|>>)=|\+\+|--").search(&clean[open..shut], 0).is_some() {
        return None;
    }
    let brace = space(clean, shut, end);
    if clean.get(brace) != Some(&'{') {
        return None;
    }
    let mut after = close(clean, brace, '{', '}')?;
    pure_block(clean, brace + 1, after - 1, written)?;
    let next = space(clean, after, end);
    if word_at(clean, next, "else") {
        let rest = space(clean, next + 4, end);
        if clean.get(rest) == Some(&'{') {
            after = close(clean, rest, '{', '}')?;
            pure_block(clean, rest + 1, after - 1, written)?;
        } else {
            after = pure_if(clean, rest, end, written)?;
        }
    }
    Some(after)
}

fn pure_block(clean: &[char], from: usize, to: usize, written: &mut Vec<String>) -> Option<()> {
    let mut at = space(clean, from, to);
    while at < to {
        if word_at(clean, at, "if") {
            at = space(clean, pure_if(clean, at, to, written)?, to);
            continue;
        }
        let stop = at + clean[at..to].iter().position(|&c| c == ';')?;
        let statement: String = clean[at..stop].iter().collect();
        let statement = statement.trim();
        let update = re(&format!(r"\A(?:(?:\+\+|--)\s*({IDENT})|({IDENT})\s*(?:\+\+|--)|({IDENT})\s*(?:[-+*&|^]|<<|>>)?=(?!=)[^=(){{}}]*)\Z"));
        let text = cs(statement);
        let hit = update.match_at(&text, 0)?;
        let name = (1..=3).find_map(|k| Some(text[hit[2 * k]?..hit[2 * k + 1]?].iter().collect::<String>()))?;
        if !written.contains(&name) {
            written.push(name);
        }
        at = space(clean, stop + 1, to);
    }
    Some(())
}

/// A plain local of the function: declared in the body, not `static`, `extern` or `volatile`.
fn local(part: &View, name: &str) -> bool {
    let body = &part.clean[part.opening..part.end];
    let declared = re(&format!(
        r"(?<=[;{{}}])\s*(?!(?:return|goto|else|case|static|extern|volatile)\b)(?:[A-Za-z_]\w*[ \t]+)*?[A-Za-z_]\w*[ \t]+(?:[A-Za-z_]\w*(?:\s*=\s*[^,;(){{}}]+)?\s*,\s*)*{name}\s*(?=[;,=])"
    ));
    declared.search(body, 0).is_some()
}

/// `(start, end)` of each run of two or more such `if`s.
fn runs(part: &View) -> Vec<(usize, usize)> {
    let clean = &part.clean;
    let mut found = vec![];
    let mut at = part.opening + 1;
    let end = part.end;
    while at < end {
        // only where a statement starts, so never the `if` of an `else if` or the unbraced body of another statement
        let starts = matches!(clean[..at].iter().rev().find(|c| !c.is_whitespace()), Some('{' | '}' | ';'));
        if !(starts && word_at(clean, at, "if") && !clean[at - 1].is_alphanumeric() && clean[at - 1] != '_') {
            at += 1;
            continue;
        }
        let (mut stop, mut written, mut count) = (at, vec![], 0);
        let mut next = at;
        while let Some(after) = pure_if(clean, next, end, &mut written) {
            stop = after;
            count += 1;
            next = space(clean, after, end);
        }
        if count < 2 {
            at += 2;
            continue;
        }
        // the statement after the run tests what it set
        let after = space(clean, stop, end);
        let head_end = match clean[after..end].iter().position(|&c| c == '{' || c == ';') {
            Some(p) => after + p,
            None => end,
        };
        let head: String = clean[after..head_end].iter().collect();
        let reads = written.iter().filter(|n| re(&format!(r"(?<![\w.>]){n}(?!\w)")).search(&cs(&head), 0).is_some()).count();
        let test = ["if", "while", "for"].iter().any(|w| word_at(clean, after, w));
        if test && !written.is_empty() && written.len() <= 4 && reads >= 1 && written.iter().all(|n| local(part, n)) {
            found.push((at, stop));
        }
        at = stop;
    }
    found
}

fn fenced(source: &[char], start: usize, stop: usize) -> Text {
    let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent: Text = source[line..start].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
    let mut out = source[..start].to_vec();
    out.extend(cs("do {\n"));
    out.extend_from_slice(&indent);
    out.extend(cs("    "));
    for &c in &source[start..stop] {
        out.push(c);
        if c == '\n' {
            out.extend(cs("    "));
        }
    }
    out.push('\n');
    out.extend_from_slice(&indent);
    out.extend(cs("} while (0);"));
    out.extend_from_slice(&source[stop..]);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    runs(&part).into_iter().take(MOST_CHILDREN).map(|(a, b)| (FAMILY.into(), fenced(source, a, b))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "bound_adjusting_if_run_fence.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(body: &str) -> Vec<String> {
        let source = format!("void f(s32 a) {{\n    s32 low;\n    s32 high;\n{body}}}\n");
        variants(&cs(&source), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const RUN: &str = "    low = 1;\n    high = 5;\n    if (a & 1) {\n        low++;\n        if (a & 2) {\n            low++;\n        }\n    }\n    if (a & 4) {\n        high--;\n    }\n";

    #[test]
    fn fences_the_run_before_the_test_of_both() {
        let got = run(&format!("{RUN}    if (a >= low && a <= high) {{\n        g(a);\n    }}\n"));
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("    do {\n        if (a & 1) {\n            low++;"), "{}", got[0]);
        assert!(got[0].contains("            high--;\n        }\n    } while (0);\n    if (a >= low"), "{}", got[0]);
    }

    #[test]
    fn declines() {
        // one `if`, no test after the run, a call, a jump or a store in the run, a global, an unbraced holder
        let read = "    if (a >= low && a <= high) {\n        g(a);\n    }\n";
        assert!(run(&format!("    if (a) {{\n        low++;\n        high++;\n    }}\n{read}")).is_empty());
        assert!(run(&format!("{RUN}    g(low);\n")).is_empty());
        for bad in ["g(low);", "return;", "break;", "low = g(a);", "p->x = 1;", "other++;"] {
            let body = RUN.replace("high--;", &format!("high--;\n        {bad}"));
            assert!(run(&format!("{body}{read}")).is_empty(), "{bad}");
        }
        let held = "    if (a)\n        if (a & 1) {\n            low++;\n        }\n    if (a & 4) {\n        high--;\n    }\n";
        assert!(run(&format!("{held}{read}")).is_empty());
    }
}
