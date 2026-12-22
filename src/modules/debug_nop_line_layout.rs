//! Rust-only repair: line layouts that make a `-g` build keep a VR4300 multiply nop.
//!
//! cc1 writes no hazard nops; the assembler adds them, and after a `.section .line` switch (a `-g` line entry) it forgets
//! the previous instruction and pads the next `mul.s`. So which statement starts a new source line decides where the nop
//! is. A 29-instruction N64 float leaf (KMC GCC 2.7.2 -G0 -mips3 -O2 -g) lacked one `nop` in `add.s; nop; mul.s`: 200 as
//! written, 100 with the body on one line, 0 with one break before its last output store but one.
//!
//! Gated on what only this can give: debug flags, and a target with a `nop` right before a `mul.s`/`mul.d` that follows
//! a non-multiply (the nop after a multiply is the multiply erratum's, which needs no line entry). One child per
//! statement (the body on one line with a break before it, the last statements first) and one with no break.
//!
//! A module, not a rule: a rule's sites are regexes with at most 24 rewrites of a shape, and this re-lays the whole body,
//! finding statement boundaries at parenthesis depth 0, and reads the target's instruction order to decide at all.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "debug_nop_line_layout",
    families: &["debug_nop_line_layout"],
    needs: &["source", "name", "asm", "flags", "arch"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "debug_nop_line_layout";
const LIMIT: usize = 24;

type Text = Vec<char>;

fn debug(flags: &[Text]) -> bool {
    let last = flags.iter().map(|f| f.iter().collect::<String>()).filter(|f| matches!(f.as_str(), "-g" | "-g0" | "-g1" | "-g2" | "-g3")).last();
    last.map_or(false, |f| f != "-g0")
}

/// The instructions' mnemonics, from a splat listing or a plain one: comments, labels and directives left out.
fn mnemonics(asm: &str) -> Vec<String> {
    asm.lines()
        .filter_map(|line| {
            let mut rest = line.trim();
            while let Some(start) = rest.find("/*") {
                let end = rest[start..].find("*/")?;
                rest = rest[start + end + 2..].trim_start();
            }
            let word = rest.split_whitespace().next()?;
            let plain = word.starts_with(|c: char| c.is_ascii_lowercase()) && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '.');
            (plain && !matches!(word, "glabel" | "dlabel" | "jlabel" | "alabel" | "endlabel" | "nonmatching")).then(|| word.to_string())
        })
        .collect()
}

fn wants_nop(asm: &str) -> bool {
    mnemonics(asm).windows(3).any(|w| !w[0].starts_with("mul") && w[1] == "nop" && w[2].starts_with("mul."))
}

/// `body` (from its `{`) on one line without comments, and the places a line break may go before a statement.
fn one_line(body: &[char]) -> (Text, Vec<usize>) {
    let mut out: Text = vec![];
    let mut breaks = vec![];
    let (mut at, mut depth, mut space, mut ended) = (0, 0usize, false, false);
    while at < body.len() {
        let c = body[at];
        let next = body.get(at + 1).copied();
        if c.is_whitespace() {
            space = true;
            at += 1;
        } else if c == '/' && next == Some('/') {
            while at < body.len() && body[at] != '\n' {
                at += 1;
            }
            space = true;
        } else if c == '/' && next == Some('*') {
            at += 2;
            while at < body.len() && !(body[at] == '*' && body.get(at + 1) == Some(&'/')) {
                at += 1;
            }
            at += 2;
            space = true;
        } else {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            if ended && c != '}' {
                breaks.push(out.len());
            }
            ended = depth == 0 && matches!(c, ';' | '{' | '}');
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                _ => {}
            }
            out.push(c);
            at += 1;
            if c == '"' || c == '\'' {
                while at < body.len() {
                    out.push(body[at]);
                    at += 1;
                    if body[at - 1] == c {
                        break;
                    }
                    if body[at - 1] == '\\' && at < body.len() {
                        out.push(body[at]);
                        at += 1;
                    }
                }
            }
        }
    }
    (out, breaks)
}

/// `variants(source, name, asm, flags, arch)`.
pub fn variants(source: &[char], name: &[char], asm: &[char], flags: &[Text], arch: &[char]) -> Vec<(String, Text)> {
    if (!arch.is_empty() && arch.iter().collect::<String>() != "mips") || !debug(flags) || !wants_nop(&asm.iter().collect::<String>()) {
        return vec![];
    }
    // `__LINE__` and `#line` make the layout part of the program.
    let text: String = source.iter().collect();
    if text.contains("__LINE__") || text.lines().any(|l| l.trim_start().starts_with("#line")) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    // (the found span runs past the closing brace, to the line's end)
    let Some(close) = part.clean[..part.end].iter().rposition(|&c| c == '}') else { return vec![] };
    let (body, breaks) = one_line(&source[part.opening..=close]);
    let mut head: Text = source[..part.opening].to_vec();
    // a `//` comment or a directive before the brace must keep its own line
    if head.iter().rev().find(|c| !c.is_whitespace()) == Some(&')') {
        while head.last().map_or(false, |c| c.is_whitespace()) {
            head.pop();
        }
        head.push(' ');
    }
    let tail = &source[close + 1..];
    let mut result: Vec<(String, Text)> = vec![];
    for place in breaks.iter().rev().map(|&p| Some(p)).take(LIMIT - 1).chain([None]) {
        let mut laid = body.clone();
        if let Some(p) = place {
            if p > 0 && laid[p - 1] == ' ' {
                laid[p - 1] = '\n';
            } else {
                laid.insert(p, '\n');
            }
        }
        let mut child = head.clone();
        child.extend(laid);
        child.extend_from_slice(tail);
        if child != source {
            result.push((FAMILY.to_string(), child));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "debug_nop_line_layout.variants" => {
            let flags: Vec<Text> = items(a[3]).iter().map(|x| text(x)).collect();
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags, &text(a[4]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel f\n/* 0 1 2 */  add.s $f0, $f2, $f4\n/* 4 1 2 */  nop\n/* 8 1 2 */  mul.s $f0, $f0, $f6\n";
    const SOURCE: &str = "float f(float a, float *o)\n{\n    float b; // one\n    b = a * 2.0f;\n    o[0] = (b + a) * a;\n    return b;\n}\n";

    fn run(source: &str, asm: &str, flags: &str) -> Vec<String> {
        let flags: Vec<Text> = flags.split_whitespace().map(cs).collect();
        variants(&cs(source), &cs("f"), &cs(asm), &flags, &cs("mips")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn one_line_with_a_break_before_each_statement_last_first() {
        let found = run(SOURCE, ASM, "-O2 -g");
        assert_eq!(found[0], "float f(float a, float *o) { float b; b = a * 2.0f; o[0] = (b + a) * a;\nreturn b; }\n");
        assert_eq!(found[1], "float f(float a, float *o) { float b; b = a * 2.0f;\no[0] = (b + a) * a; return b; }\n");
        assert_eq!(found.last().unwrap(), "float f(float a, float *o) { float b; b = a * 2.0f; o[0] = (b + a) * a; return b; }\n");
        assert_eq!(found.len(), 5);
    }

    #[test]
    fn only_with_debug_flags_and_a_target_that_pads_a_multiply() {
        assert!(run(SOURCE, ASM, "-O2").is_empty());
        assert!(run(SOURCE, ASM, "-O2 -g0").is_empty());
        assert!(run(SOURCE, "mul.s $f0, $f2, $f4\nnop\nmul.s $f0, $f0, $f6\n", "-g").is_empty());
        assert!(run(SOURCE, "add.s $f0, $f2, $f4\nmul.s $f0, $f0, $f6\n", "-g").is_empty());
    }
}
