//! Rust-only repair: a parameter read only in and after a loop, copied into a local as the last statement before the
//! loop and read through the copy from there on.
//!
//! Under SN GCC 2.7.2 the parameter's own pseudo stays live to the preheader, so the value the guard computes avoids its
//! argument register, and the copy (a shorter life with the loop's references) outranks a hoisted address. On a
//! 73-instruction N64 sound starter it took the last nine register rows (45 -> 0). A rule cannot say it: every later
//! read is renamed, and the local takes the parameter's own declarator (a function pointer there).
//!
//! The copy may also stand one or two statements earlier: before the `if` block that runs ahead of the loop, and before
//! the assignment ahead of that. On a 690-instruction display-list drawer (KMC GCC 2.7.2 -O2 -g) the copy right before
//! the loop scored 520 and the one before the guarding `if` 0 (from 100): the copy's life then covers the block, and the
//! parameter's register is free in it.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice, Edit};
use super::rules::signature_span;
use super::wave3_m_util::strip;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "loop_preheader_parameter_copy";
const LIMIT: usize = 6;
/// How many statements ahead of the loop the copy may also stand before, and how many such children are offered.
const EARLIER: usize = 2;
const EARLIER_LIMIT: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 163,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(t: &[char]) -> String {
    t.iter().collect()
}

/// The parameters of the function, each as `(name, declarator)`.
fn parameters(part: &View) -> Vec<(String, String)> {
    let Some((from, to)) = signature_span(part) else { return vec![] };
    let (mut spans, mut depth, mut start) = (vec![], 0i64, from);
    for at in from..to {
        match part.clean[at] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                spans.push((start, at));
                start = at + 1;
            }
            _ => {}
        }
    }
    spans.push((start, to));
    let pointer = re(&format!(r"\(\s*\*\s*({IDENT})\s*\)"));
    let last = re(&format!(r"({IDENT})\s*(?:\[\s*\])?\s*$"));
    spans
        .into_iter()
        .filter_map(|(a, b)| {
            let one = strip(slice(&part.source, a, b));
            let hit = pointer.search(one, 0).or_else(|| last.search(one, 0))?;
            let name = text(&one[hit[2]?..hit[3]?]);
            (name != "void" && !one.contains(&'[')).then(|| (name, text(one)))
        })
        .collect()
}

/// The start of the line of the statement that ends right before `at` (a line's start), when that statement is a plain
/// expression statement or a whole `if` block without an `else`, on lines of its own, and starts at or after `floor`.
fn statement_before(clean: &[char], floor: usize, at: usize) -> Option<usize> {
    let mut end = at;
    while end > floor && clean[end - 1].is_whitespace() {
        end -= 1;
    }
    if end <= floor {
        return None;
    }
    let block = clean[end - 1] == '}';
    if !block && clean[end - 1] != ';' {
        return None;
    }
    // back over the statement: to the `;`, `{` or `}` that ends what stands before it
    let (mut depth, mut i, mut braces) = (0i64, end, 0usize);
    let start = loop {
        if i <= floor {
            break floor; // the first statement after the declarations
        }
        i -= 1;
        match clean[i] {
            ')' | ']' => depth += 1,
            '(' | '[' => depth -= 1,
            '}' if i + 1 == end => depth += 1,
            '{' if depth > 0 => {
                depth -= 1;
                braces += usize::from(depth == 0);
            }
            '}' if depth > 0 => depth += 1,
            ';' | '{' | '}' if depth == 0 && i + 1 != end => break i + 1,
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    };
    // only blanks and one line break between that end and the statement, so the copy gets a line of its own
    let mut head = start;
    while head < end && clean[head].is_whitespace() {
        head += 1;
    }
    let line = (start..head).rev().find(|&k| clean[k] == '\n')? + 1;
    let words = slice(clean, head, end);
    if block {
        if braces != 1 || re(r"if\s*\(").match_at(words, 0).is_none() {
            return None;
        }
    } else if re(&format!(r"(?:if|else|while|for|do|switch|case|default|return|goto|break|continue)\b|{IDENT}\s*:(?!:)")).match_at(words, 0).is_some()
        || words.contains(&'{')
    {
        return None;
    }
    Some(line)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    if re(r"\b(?:asm|__asm__|setjmp|longjmp)\b|\n[ \t]*#").search(body, 0).is_some() {
        return vec![];
    }
    let loops: Vec<usize> = finditer(&re_m(r"^[ \t]*(?:for\s*\(|while\s*\(|do\s*\{)"), clean, part.opening, part.end)
        .iter()
        .filter_map(|m| m[0])
        .collect();
    // the end of the leading declarations, where the copy is declared
    let declaration = re(&format!(r"\s*(?!return\b|goto\b){IDENT}(?:\s+{IDENT})*[\s*]+(?:\(\s*\*\s*)?{IDENT}[^;=(){{}}]*(?:\)\s*\([^;{{}}]*\))?\s*(?:=[^;{{}}]*)?;"));
    let mut declared = part.opening + 1;
    while let Some(m) = declaration.match_at(slice(clean, declared, part.end), 0) {
        declared += m[1].unwrap();
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut earlier: Vec<(Text, Text)> = vec![];
    for (parameter, declarator) in parameters(&part) {
        let written = format!(
            r"(?<![\w.>]){parameter}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{parameter}\b|(?&)\s*{parameter}\b(?!\s*(?:->|\[))"
        );
        if re(&written).search(body, 0).is_some() {
            continue;
        }
        let uses: Vec<usize> = finditer(&re(&format!(r"(?<![\w.>]){parameter}\b")), clean, part.opening, part.end)
            .iter()
            .filter_map(|m| m[0])
            .collect();
        let mut copy = format!("{parameter}Copy");
        while re(&format!(r"\b{copy}\b")).search(clean, 0).is_some() {
            copy.push('_');
        }
        let whole = re(&format!(r"\b{parameter}\b"));
        let Some(hit) = whole.search(&cs(&declarator), 0) else { continue };
        let renamed = format!(
            "{}{copy}{}",
            text(&cs(&declarator)[..hit[0].unwrap()]),
            text(&cs(&declarator)[hit[1].unwrap()..])
        );
        for &at in &loops {
            if uses.is_empty() || uses[0] < at || at < declared {
                continue;
            }
            // the copy must be made on every way to a use: all in the block the loop stands in, and no `goto` past it
            let mut open = vec![];
            for i in part.opening..at {
                match clean[i] {
                    '{' => open.push(i),
                    '}' => {
                        open.pop();
                    }
                    _ => {}
                }
            }
            let last = uses[uses.len() - 1];
            if open.last().and_then(|&o| close(clean, o, '{', '}')).is_some_and(|end| end <= last) {
                continue;
            }
            let skipped = finditer(&re_m(&format!(r"^[ \t]*({IDENT})[ \t]*:(?!:)")), clean, at, last).iter().any(|l| {
                let label = text(&clean[l[2].unwrap()..l[3].unwrap()]);
                re(&format!(r"\bgoto\s+{label}\b")).search(slice(clean, part.opening, at), 0).is_some()
            });
            if skipped {
                continue;
            }
            // inside an enclosing loop the copy would be taken again on every turn, which changes nothing: still one child
            let indent: String = clean[at..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
            let before = strip(slice(clean, part.opening, at));
            if before.ends_with(&cs("else")) || before.ends_with(&[')']) {
                continue;
            }
            if let Some(open) = (at..part.end).find(|&i| clean[i] == '{') {
                if close(clean, open, '{', '}').is_none() {
                    continue;
                }
            }
            let mut edits: Vec<Edit> = vec![
                (declared, declared, cs(&format!("\n{indent}{renamed};"))),
                (at, at, cs(&format!("{indent}{copy} = {parameter};\n"))),
            ];
            edits.extend(uses.iter().map(|&u| (u, u + parameter.chars().count(), cs(&copy))));
            if out.len() < LIMIT {
                out.push((cs(FAMILY), edit(source, &edits)));
            }
            // the same copy one and two statements earlier, ahead of what runs before the loop
            let mut place = at;
            for _ in 0..EARLIER {
                let Some(line) = statement_before(clean, declared, place) else { break };
                place = line;
                if earlier.len() >= EARLIER_LIMIT {
                    break;
                }
                let indent: String = clean[line..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
                edits[1] = (line, line, cs(&format!("{indent}{copy} = {parameter};\n")));
                earlier.push((cs(FAMILY), edit(source, &edits)));
            }
        }
    }
    out.extend(earlier);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_preheader_parameter_copy.variants" => Some(list(&variants(&text_of(a[0]), &text_of(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

fn text_of(a: &str) -> Text {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn copies_a_callback_before_the_loop() {
        let out = run("void f(u32 id, void (*cb)(u32, s32)) {\n    s32 i;\n\n    g();\n    for (i = 0; i < 16; i++) {\n        h(cb);\n    }\n    if (cb != 0) {\n        cb(id, i);\n    }\n}\n");
        assert!(out.iter().any(|t| t.contains("    s32 i;\n    void (*cbCopy)(u32, s32);\n")), "{out:?}");
        assert!(out.iter().any(|t| t.contains("    g();\n    cbCopy = cb;\n    for (") && t.contains("h(cbCopy);") && t.contains("cbCopy(id, i);")));
    }

    #[test]
    fn copies_before_the_statements_ahead_of_the_loop() {
        let out = run("void f(u8 *image, s32 height, s32 step) {\n    s32 left;\n    u8 *t;\n\n    g();\n    left = height;\n    if (left > step) {\n        h(step);\n    }\n    while (left > 0) {\n        t = image + left;\n        left -= step;\n    }\n}\n");
        assert!(out[0].contains("    }\n    imageCopy = image;\n    while ("), "{out:?}");
        assert!(out.iter().any(|t| t.contains("    left = height;\n    imageCopy = image;\n    if (left > step) {") && t.contains("t = imageCopy + left;")), "{out:?}");
        assert!(out.iter().any(|t| t.contains("    g();\n    imageCopy = image;\n    left = height;\n    if (")), "{out:?}");
        assert!(!out.iter().any(|t| t.contains("imageCopy = image;\n    g();")), "{out:?}");
    }

    #[test]
    fn stops_at_an_else_a_label_or_another_loop() {
        let head = "void f(u8 *image, s32 n) {\n    s32 i;\n\n";
        let tail = "    for (i = 0; i < n; i++) {\n        h(image);\n    }\n}\n";
        // an earlier loop gets the copy of its own, as before: nothing is placed ahead of the statement between
        for (ahead, children) in [
            ("    if (n) {\n        g();\n    } else {\n        k();\n    }\n", 1),
            ("top:\n    g();\n", 1),
            ("    if (n)\n        g();\n", 1),
            ("    while (n) {\n        n--;\n    }\n", 2),
            ("    do {\n        n--;\n    } while (n);\n", 2),
        ] {
            let out = run(&format!("{head}{ahead}{tail}"));
            assert_eq!(out.iter().filter(|t| t.contains("imageCopy")).count(), children, "{ahead}: {out:?}");
            assert!(!out.iter().any(|t| t.contains("imageCopy = image;\n    g();")), "{ahead}: {out:?}");
        }
    }

    #[test]
    fn leaves_a_parameter_read_before_the_loop_or_written() {
        assert!(run("void f(s32 a) {\n    s32 i;\n    g(a);\n    for (i = 0; i < 4; i++) {\n        h(a);\n    }\n}\n").is_empty());
        assert!(run("void f(s32 a) {\n    s32 i;\n    for (i = 0; i < 4; i++) {\n        a++;\n    }\n}\n").is_empty());
        assert!(run("void f(s32 a) {\n    a = 1;\n}\n").is_empty());
    }
    #[test]
    fn a_copy_inside_a_block_must_cover_every_use() {
        let inside = "void f(s32 a, s32 n) {\n    s32 i;\n\n    if (n) {\n        for (i = 0; i < n; i++) {\n            h(a);\n        }\n    }\n}\n";
        assert!(!run(inside).is_empty());
        assert!(run(&inside.replace("    }\n}\n", "    }\n    g(a);\n}\n")).is_empty());
    }

}
