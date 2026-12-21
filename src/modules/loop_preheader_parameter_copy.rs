//! Rust-only repair: a parameter read only in and after a loop, copied into a local as the last statement before the
//! loop and read through the copy from there on.
//!
//! Under SN GCC 2.7.2 the parameter's own pseudo stays live to the preheader, so the value the guard computes avoids its
//! argument register, and the copy (a shorter life with the loop's references) outranks a hoisted address. On a
//! 73-instruction N64 sound starter it took the last nine register rows (45 -> 0). A rule cannot say it: every later
//! read is renamed, and the local takes the parameter's own declarator (a function pointer there).
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice, Edit};
use super::rules::signature_span;
use super::wave3_m_util::strip;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "loop_preheader_parameter_copy";
const LIMIT: usize = 6;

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
    for (parameter, declarator) in parameters(&part) {
        let written = format!(
            r"(?<![\w.>]){parameter}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{parameter}\b|(?<!&)&\s*{parameter}\b(?!\s*(?:->|\[))"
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
            out.push((cs(FAMILY), edit(source, &edits)));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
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
    fn leaves_a_parameter_read_before_the_loop_or_written() {
        assert!(run("void f(s32 a) {\n    s32 i;\n    g(a);\n    for (i = 0; i < 4; i++) {\n        h(a);\n    }\n}\n").is_empty());
        assert!(run("void f(s32 a) {\n    s32 i;\n    for (i = 0; i < 4; i++) {\n        a++;\n    }\n}\n").is_empty());
        assert!(run("void f(s32 a) {\n    a = 1;\n}\n").is_empty());
    }
}
