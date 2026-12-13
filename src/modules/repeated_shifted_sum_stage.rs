//! Rust-only repair: a shifted sum that reads a record member, `((x + box->w + 0xA0) << 18)`, written out in several
//! statements of one block, staged once in a word local and read from it after.
//!
//! ```text
//! gCmd(p++, 0xB2180000, ((x + 0xA0) << 18) + sy0);          s32 sum_shl;
//! gCmd(p++, 0xB2180002, ((x + b[i].w + 0xA0) << 18) + sy0);  ..
//! gCmd(p++, 0xB2180004, ((x + b[i].w + 0xA0) << 18) + sy1);  ->  sum_shl = (x + b[i].w + 0xA0) << 18;
//!                                                                gCmd(p++, 0xB2180000, ((x + 0xA0) << 18) + sy0);
//!                                                                gCmd(p++, 0xB2180002, sum_shl + sy0);
//!                                                                gCmd(p++, 0xB2180004, sum_shl + sy1);
//! ```
//!
//! Why: on a 1071-instruction text-box renderer (SN GCC 2.7.2 `-G0 -mips3 -O2`, N64) the target loads the box's pitch,
//! adds and shifts once per arm and adds the same register into two `gSPModifyVertex` words. Written inline, the
//! display-list stores between the two commands are stores through pointers that may alias the record, so CSE drops the
//! sum and cc1 loads the member and shifts again (two extra `lh`, `addu`, `addiu`, `sll` per arm). Staging the sum:
//! 30953 -> 26012 when the local is set one statement before the first use (27617 at the first use itself), and the
//! rest of the arm's allocation came with it. No family proposed it: `repeated_narrow_shift_stage` stages only
//! `(v << k)` of one narrow local, and `dead_local_stage` stages one statement at a time.
//!
//! The rewrite is the same program as long as nothing the sum reads changes from the staging to the last use: no
//! identifier of the sum is assigned there and no member it reads is written there (checked by name; a store through
//! an unrelated pointer could still alias, as it could in any staged read the game wrote itself).

use super::cs;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, Edit};
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "repeated_shifted_sum_stage",
    families: &["repeated_shifted_sum_stage"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "repeated_shifted_sum_stage";
const LIMIT: usize = 8;
/// How many statements above the first use the staging may also be offered at.
const EARLIER: usize = 2;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn has_word(text: &[char], word: &str) -> bool {
    let w: Text = cs(word);
    if w.is_empty() || text.len() < w.len() {
        return false;
    }
    (0..=text.len() - w.len()).any(|i| {
        text[i..].starts_with(&w) && (i == 0 || !ident_char(text[i - 1])) && (i + w.len() >= text.len() || !ident_char(text[i + w.len()]))
    })
}

fn squash(t: &[char]) -> Text {
    t.iter().filter(|c| !c.is_whitespace()).copied().collect()
}

/// One repeated `((sum) << k)`: its text, the spans it covers, the block they share and where the staging may go.
struct Group {
    sum: Text,
    k: Text,
    at: Vec<(usize, usize)>,
    block: (usize, usize),
    /// Line starts the staging is offered at, the first use's own line first.
    lines: Vec<usize>,
    indent: Text,
}

/// The innermost `{ .. }` of `clean[lo..hi]` holding every span in `at`.
fn enclosing(clean: &[char], lo: usize, hi: usize, at: &[(usize, usize)]) -> (usize, usize) {
    let mut stack = vec![];
    let mut best = (lo - 1, hi);
    for i in lo..hi {
        match clean[i] {
            '{' => stack.push(i),
            '}' => {
                if let Some(o) = stack.pop() {
                    if at.iter().all(|&(a, b)| o < a && b <= i) && o > best.0 {
                        best = (o, i);
                    }
                }
            }
            _ => {}
        }
    }
    best
}

fn line_start(clean: &[char], at: usize) -> usize {
    clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

/// The identifiers a sum reads as values (not the member names after `.` or `->`), and the member names it reads.
fn operands(sum: &[char]) -> (Vec<String>, Vec<String>) {
    let (mut vars, mut members) = (vec![], vec![]);
    let mut i = 0;
    while i < sum.len() {
        if ident_char(sum[i]) && (i == 0 || !ident_char(sum[i - 1])) {
            let j = i + sum[i..].iter().take_while(|c| ident_char(**c)).count();
            let word = s(&sum[i..j]);
            let before: String = sum[..i].iter().rev().filter(|c| !c.is_whitespace()).take(2).collect::<String>().chars().rev().collect();
            if !sum[i].is_ascii_digit() {
                if before.ends_with('.') || before == "->" {
                    members.push(word);
                } else {
                    vars.push(word);
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    (vars, members)
}

/// Is a statement that may stand in front of the staging: a plain statement line of the block, not a declaration or a
/// control statement, following a complete statement.
fn plain_statement(clean: &[char], block: (usize, usize), line: usize) -> bool {
    if line <= block.0 {
        return false;
    }
    let mut depth = 0i32;
    for &c in &clean[block.0 + 1..line] {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
    }
    if depth != 0 {
        return false;
    }
    let indent = clean[line..].iter().take_while(|c| **c == ' ' || **c == '\t').count();
    let first = clean.get(line + indent).copied().unwrap_or(' ');
    if !(ident_char(first) || first == '*' || first == '(') {
        return false;
    }
    let end = line + clean[line..].iter().position(|&c| c == '\n').unwrap_or(clean.len() - line);
    let text: Text = clean[line + indent..end].to_vec();
    if ["if", "for", "while", "switch", "return", "case", "else", "do", "default", "goto", "break", "continue"]
        .iter()
        .any(|w| has_word(&text, w))
    {
        return false;
    }
    // a declaration: a type word, then a name, then `;`, `=`, `,` or `[`
    let decl = re(r"^(?:(?:const|volatile|unsigned|signed|struct|union|enum|static|register)\s+)*[A-Za-z_]\w*\s*\**\s+\**[A-Za-z_]\w*\s*(?:[;=,\[])");
    if decl.search(&text, 0).is_some() {
        return false;
    }
    // the statement before it is complete
    let before: Text = clean[block.0..line].iter().rev().skip_while(|c| c.is_whitespace()).take(1).copied().collect();
    matches!(before.first(), Some(';') | Some('{') | Some('}'))
}

fn groups(clean: &[char], lo: usize, hi: usize) -> Vec<Group> {
    let shift = re(r"\(\s*\(([^()]+)\)\s*<<\s*(\d+)\s*\)");
    let body = &clean[lo..hi];
    let mut found: Vec<(Text, Text, Text, Vec<(usize, usize)>)> = vec![];
    for m in shift.find_all(body) {
        let sum = body[m[2].unwrap()..m[3].unwrap()].to_vec();
        let k = body[m[4].unwrap()..m[5].unwrap()].to_vec();
        let key = squash(&sum);
        let reads_member = key.contains(&'.') || key.windows(2).any(|w| w == ['-', '>']) || key.contains(&'[');
        let summed = key.iter().enumerate().any(|(i, &c)| c == '+' || (c == '-' && key.get(i + 1) != Some(&'>')));
        if !reads_member || !summed || key.contains(&'=') || key.contains(&'(') {
            continue;
        }
        let span = (lo + m[0].unwrap(), lo + m[1].unwrap());
        match found.iter_mut().find(|(kk, _, k2, _)| *kk == key && *k2 == k) {
            Some(e) => e.3.push(span),
            None => found.push((key, sum, k, vec![span])),
        }
    }
    let mut out = vec![];
    for (_, sum, k, at) in found {
        if at.len() < 2 {
            continue;
        }
        let (vars, members) = operands(&sum);
        let block = enclosing(clean, lo, hi, &at);
        let first_line = line_start(clean, at[0].0);
        if !plain_statement(clean, block, first_line) {
            continue;
        }
        let last = at.last().unwrap().1;
        let changed = |from: usize| -> bool {
            let span = &clean[from..last];
            vars.iter().any(|v| {
                let set = re(&format!(
                    r"(?<![\w.>]){v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.>]){v}\s*(?:\+\+|--)|(?:\+\+|--|(?&))\s*{v}\b"
                ));
                set.search(span, 0).is_some()
            }) || members.iter().any(|m| {
                let set = re(&format!(r"(?:\.|->)\s*{m}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\.|->)\s*{m}\s*(?:\+\+|--)"));
                set.search(span, 0).is_some()
            })
        };
        if changed(first_line) {
            continue;
        }
        let mut lines = vec![first_line];
        let mut line = first_line;
        for _ in 0..EARLIER {
            if line == 0 {
                break;
            }
            let prev = line_start(clean, line - 1);
            if prev == line || !plain_statement(clean, block, prev) || changed(prev) {
                break;
            }
            lines.push(prev);
            line = prev;
        }
        let indent: Text = clean[first_line..].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
        out.push(Group { sum, k, at, block, lines, indent });
    }
    out
}

fn fresh(source: &[char], taken: &[Text]) -> Text {
    let base = "sum_shl".to_string();
    let mut name = base.clone();
    let mut n = 2;
    while has_word(source, &name) || taken.iter().any(|t| s(t) == name) {
        name = format!("{base}{n}");
        n += 1;
    }
    cs(&name)
}

fn rewrite(source: &[char], clean: &[char], g: &Group, line: usize) -> Text {
    let name = fresh(source, &[]);
    let mut edits: Vec<Edit> = vec![];
    let open_line_end = g.block.0 + clean[g.block.0..].iter().position(|&c| c == '\n').unwrap_or(0) + 1;
    let mut decl: Text = g.indent.clone();
    decl.extend(cs(&format!("s32 {};\n", s(&name))));
    edits.push((open_line_end, open_line_end, decl));
    let mut set: Text = g.indent.clone();
    set.extend(cs(&format!("{} = ({}) << {};\n", s(&name), s(&g.sum).trim(), s(&g.k))));
    edits.push((line, line, set));
    for &(a, b) in &g.at {
        edits.push((a, b, name.clone()));
    }
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = part.clean.clone();
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let (lo, hi) = (part.opening + 1, closing);
    let found = groups(&clean, lo, hi);
    let mut out: Vec<Text> = vec![];
    // every group staged at its first use, then one statement earlier, and so on
    for depth in 0..=EARLIER {
        for g in &found {
            if let Some(&line) = g.lines.get(depth) {
                out.push(rewrite(source, &clean, g, line));
            }
        }
    }
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|t| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_shifted_sum_stage.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    const SRC: &str = "void f(Box *b, Gfx *p, s32 i, s32 x, s32 sy0, s32 sy1) {\n    {\n        s32 yy;\n\n        yy = sy0;\n        p[0].w1 = ((x + 0xA0) << 18) + sy0;\n        p[1].w1 = ((x + b[i].w + 0xA0) << 18) + yy;\n        p[2].w1 = ((x + b[i].w + 0xA0) << 18) + sy1;\n    }\n}\n";

    #[test]
    fn stages_the_repeated_sum_at_its_first_use_then_earlier() {
        let k = kids(SRC);
        assert_eq!(k.len(), 3, "{k:#?}");
        let want = "void f(Box *b, Gfx *p, s32 i, s32 x, s32 sy0, s32 sy1) {\n    {\n        s32 sum_shl;\n        s32 yy;\n\n        yy = sy0;\n        p[0].w1 = ((x + 0xA0) << 18) + sy0;\n        sum_shl = (x + b[i].w + 0xA0) << 18;\n        p[1].w1 = sum_shl + yy;\n        p[2].w1 = sum_shl + sy1;\n    }\n}\n";
        assert_eq!(k[0], want, "{k:#?}");
        assert!(k[1].contains("        sum_shl = (x + b[i].w + 0xA0) << 18;\n        p[0].w1"), "{k:#?}");
        assert!(k[2].contains("        sum_shl = (x + b[i].w + 0xA0) << 18;\n        yy = sy0;"), "{k:#?}");
    }

    #[test]
    fn stops_above_an_assignment_to_an_operand() {
        // `i` is set just above the first use: the staging may not move above it
        let set = SRC.replace("        yy = sy0;\n", "        i = sy0;\n");
        let k = kids(&set);
        assert_eq!(k.len(), 2, "{k:#?}");
        assert!(k.iter().all(|t| !t.contains("sum_shl = (x + b[i].w + 0xA0) << 18;\n        i = sy0;")), "{k:#?}");
    }

    #[test]
    fn declines_a_written_member_a_plain_sum_and_a_single_use() {
        let written = SRC.replace("        p[2].w1", "        b[i].w = 3;\n        p[2].w1");
        assert!(kids(&written).is_empty(), "{:#?}", kids(&written));
        let plain = SRC.replace("b[i].w", "y");
        assert!(kids(&plain).is_empty(), "{:#?}", kids(&plain));
        let once = SRC.replace("        p[2].w1 = ((x + b[i].w + 0xA0) << 18) + sy1;\n", "");
        assert!(kids(&once).is_empty(), "{:#?}", kids(&once));
    }
}
