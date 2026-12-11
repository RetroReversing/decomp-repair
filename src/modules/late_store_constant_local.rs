//! Rust-only repair: a wide constant that one late statement stores, held in a local set at an earlier statement.
//!
//! KMC and SN gcc 2.7.2 schedule the `lui` half of a two-instruction constant (`lui; ori`) by where the constant's
//! set sits in the RTL stream. A literal written in the last statement of a long run of stores has its `lui` placed
//! right before the `ori`; the target's compiler had the `lui` ten instructions earlier, between the run's first loads,
//! which is what a local assigned near the head of the run gives (`c = 0xBB000001;` after the second command, `CMD(c, 0)`
//! at the end). A display-list function (SN GCC 2.7.2, `-G0 -mips3 -O2`; 152 instructions, a run of 40 stores) had one
//! such `lui` out of place and scored 60; the local set after the run's second statement made it exact.
//!
//! One child per (literal, earlier statement of the literal's own block): the literal is a hex constant of at least five
//! digits (a `lui` is needed) that appears once in the function, in a plain statement; the local is declared at the top
//! and set right after one of the first statements of the block, or the one just before the use. The assignment is never
//! moved across a statement it could change, since the local is new.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "late_store_constant_local",
    families: &["late_store_constant_local"],
    needs: &["source", "name"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "late_store_constant_local";
const LITERALS: usize = 4;
const HEAD: usize = 6;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

struct Statement {
    block: usize,
    start: usize,
    end: usize,
}

/// The `;`-ended statements of the body, each with the block it sits in.
fn statements(t: &[char], top: usize, end: usize) -> Vec<Statement> {
    let (mut found, mut stack, mut next_block) = (vec![], vec![0usize], 1usize);
    let (mut parens, mut start) = (0i64, top);
    for i in top..end {
        match t[i] {
            '(' | '[' => parens += 1,
            ')' | ']' => parens -= 1,
            '{' if parens == 0 => {
                stack.push(next_block);
                next_block += 1;
                start = i + 1;
            }
            '}' if parens == 0 => {
                if stack.len() > 1 {
                    stack.pop();
                }
                start = i + 1;
            }
            ';' if parens == 0 => {
                found.push(Statement { block: *stack.last().unwrap(), start, end: i + 1 });
                start = i + 1;
            }
            _ => {}
        }
    }
    found
}

/// Hex literals of five to eight digits, with no suffix and no sign in front, as `(start, end)`.
fn literals(t: &[char], top: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut i = top;
    while i + 2 < end {
        if t[i] == '0' && (t[i + 1] == 'x' || t[i + 1] == 'X') && (i == top || !ident_char(t[i - 1])) {
            let mut j = i + 2;
            while j < end && t[j].is_ascii_hexdigit() {
                j += 1;
            }
            let digits = j - i - 2;
            let signed = t[..i].iter().rev().find(|c| !c.is_whitespace()) == Some(&'-');
            if (5..=8).contains(&digits) && !(j < end && ident_char(t[j])) && !signed {
                out.push((i, j));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn plain(statement: &str) -> bool {
    let head = statement.trim_start();
    let word: String = head.chars().take_while(|c| ident_char(*c)).collect();
    !matches!(
        word.as_str(),
        "case" | "return" | "goto" | "else" | "do" | "while" | "for" | "switch" | "if" | "default" | "static" | "const"
            | "register" | "unsigned" | "signed" | "int" | "char" | "short" | "long" | "u8" | "u16" | "u32" | "s8" | "s16"
            | "s32" | "f32" | "f64"
    )
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let text = s(t);
    let words: std::collections::HashSet<&str> = text.split(|c| !ident_char(c)).collect();
    let Some(local) = (0..64).map(|n| format!("lc{n}_")).find(|w| !words.contains(w.as_str())) else { return vec![] };
    let list = statements(t, top, end);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut used = 0;
    for (at, stop) in literals(t, top, end) {
        let token = s(&t[at..stop]).to_lowercase();
        if literals(t, top, end).iter().filter(|(a, b)| s(&t[*a..*b]).to_lowercase() == token).count() != 1 {
            continue;
        }
        let Some(m) = list.iter().position(|st| st.start <= at && stop <= st.end) else { continue };
        if !plain(&s(&t[list[m].start..list[m].end])) {
            continue;
        }
        let block = list[m].block;
        let before: Vec<usize> = (0..m).filter(|&j| list[j].block == block).collect();
        if before.is_empty() {
            continue;
        }
        let mut picks: Vec<usize> = before.iter().copied().take(HEAD).collect();
        if let Some(&last) = before.last() {
            if !picks.contains(&last) {
                picks.push(last);
            }
        }
        for j in picks {
            let after: String = t[list[j].end..end].iter().take_while(|c| c.is_whitespace()).collect::<String>();
            let next: String = t[list[j].end + after.len()..end].iter().take(4).collect();
            if next == "else" {
                continue;
            }
            let edits = vec![
                (top, top, cs(&format!("\n    u32 {local};"))),
                (list[j].end, list[j].end, cs(&format!(" {local} = {};", s(&source[at..stop])))),
                (at, stop, cs(&local)),
            ];
            out.push((cs(FAMILY), edit(source, &edits)));
        }
        used += 1;
        if used == LITERALS {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "late_store_constant_local.variants" => {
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
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect()
    }

    const RUN: &str = "void f(void) {\n    if (D_A != 0) {\n        CMD(0x0400103F, 1);\n        CMD(0xB1040200, 2);\n        CMD(3, 4);\n        CMD(0xBB000001, 0);\n    }\n}\n";

    #[test]
    fn holds_the_last_constant_in_a_local_set_after_an_early_statement() {
        let out = run(RUN);
        assert!(out.iter().any(|t| t.contains("CMD(0xB1040200, 2); lc0_ = 0xBB000001;") && t.contains("CMD(lc0_, 0);") && t.contains("    u32 lc0_;")), "{out:?}");
    }

    #[test]
    fn also_offers_the_statement_just_before_the_use() {
        let out = run(RUN);
        assert!(out.iter().any(|t| t.contains("CMD(3, 4); lc0_ = 0xBB000001;")));
    }

    #[test]
    fn leaves_a_first_statement_a_repeated_literal_and_a_small_constant() {
        assert!(run("void f(void) {\n    CMD(0xBB000001, 0);\n}\n").is_empty());
        assert!(run("void f(void) {\n    CMD(1, 2);\n    CMD(0xBB000001, 0);\n    CMD(0xBB000001, 4);\n}\n").is_empty());
        assert!(run("void f(void) {\n    CMD(1, 2);\n    CMD(0xFF, 0);\n}\n").is_empty());
    }

    #[test]
    fn never_splits_an_if_from_its_else() {
        let out = run("void f(int a) {\n    if (a)\n        g(1);\n    else\n        g(2);\n    g(0xBB000001);\n}\n");
        assert!(!out.is_empty());
        assert!(out.iter().all(|t| !t.contains("g(1); lc0_")), "{out:?}");
    }
}
