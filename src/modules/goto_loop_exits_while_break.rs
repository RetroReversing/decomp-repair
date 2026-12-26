//! Rust-only repair: m2c's `goto` loop whose exits fall out of nested arms, written as `while (1)` with `break`s.
//!
//! ```text
//! loop:                                     while (1) {
//!     if (i < n) {                              if (i >= n) {
//!         e = get(i);                               break;
//!         if (e->a == 0) {                      }
//!             if (e->b != 0) {                  e = get(i);
//!                 take(e);                      if (e->a != 0) {
//!                 row += 4;                         break;
//!             } else {                 ->       }
//!                 i += 1;                       if (e->b != 0) {
//!                 goto loop;                        take(e);
//!             }                                     break;
//!         } else {                              }
//!             goto done;                        i += 1;
//!         }                                 }
//!     } else {                              row += 4;
//! done:
//!         row += 4;
//!     }
//! ```
//!
//! m2c writes a loop with several exits as a label, a test and arms: the arms that go round again end in `goto loop;`,
//! the others fall out of the `if`, and the `else` of the first test holds what the exits share, behind a label the
//! inner exits jump to. The module walks that statement tree: an arm that never goes round again becomes
//! `if (..) { ..; break; }` with the other arm's statements following it, a jump to the shared exit is a `break`, an
//! arm that falls out must end with the shared exit's own statements, itself or both arms of its last `if`/`else`
//! (they are taken from it), and those statements follow the loop once. Loops are taken from the innermost outwards,
//! so two nested `goto` loops become two `while (1)` loops in one child. Statements between the label and the test
//! stay in front of the test.
//!
//! Same meaning. Declined when a jump to either label stands anywhere but at the end of an arm, when the body has
//! another label or jump, when an arm that falls out lacks the shared exit's statements, or when a `break` or
//! `continue` of an enclosing loop would be caught.
//!
//! SN GCC 2.8.1 -O2, a 104-instruction N64 save-table copy (two nested loops, the inner left from two depths):
//! 1769 -> 1946 alone, and typed_record_loops then takes it to 732 where it leaves the `goto` form at 1962.
//! A 128-instruction turn-advance routine of the same game, one loop: 3188 -> 2943 alone.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, negate};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_loop_exits_while_break",
    families: &["goto_loop_exits_while_break"],
    needs: &["source", "name"],
    order: 84,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "goto_loop_exits_while_break";
const ROUNDS: usize = 8;
const HEAD: usize = 3;

type Text = Vec<char>;
type Span = (usize, usize);

#[derive(Clone, Debug)]
enum Stmt {
    Label(String, Span),
    Goto(String, Span),
    /// condition, then (inside the braces), else (inside its braces, or the `if` an `else if` holds), whole
    If(Span, Span, Option<Span>, Span),
    /// whole, and whether it is one statement ending in `;` (not a loop, `switch` or block)
    Plain(Span, bool),
}

impl Stmt {
    fn span(&self) -> Span {
        match self {
            Stmt::Label(_, s) | Stmt::Goto(_, s) | Stmt::If(_, _, _, s) | Stmt::Plain(s, _) => *s,
        }
    }
}

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip(t: &[char], mut i: usize, end: usize) -> usize {
    while i < end && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn word(t: &[char], i: usize, end: usize) -> Option<(String, usize)> {
    if i >= end || !(t[i].is_ascii_alphabetic() || t[i] == '_') {
        return None;
    }
    let mut j = i;
    while j < end && word_char(t[j]) {
        j += 1;
    }
    Some((t[i..j].iter().collect(), j))
}

/// The end of the plain statement starting at `i`: just past its `;` outside every bracket.
fn semicolon(t: &[char], i: usize, end: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, c) in t.iter().enumerate().take(end).skip(i) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ';' if depth == 0 => return Some(k + 1),
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    None
}

fn block(t: &[char], i: usize, end: usize) -> Option<(Span, usize)> {
    if i >= end || t[i] != '{' {
        return None;
    }
    let e = close(t, i, '{', '}')?;
    (e <= end).then_some(((i + 1, e - 1), e))
}

fn group(t: &[char], i: usize, end: usize) -> Option<(Span, usize)> {
    if i >= end || t[i] != '(' {
        return None;
    }
    let e = close(t, i, '(', ')')?;
    (e <= end).then_some(((i + 1, e - 1), e))
}

/// One statement of the blanked text starting at `i` (which is no blank), and where the next one starts.
fn statement(t: &[char], i: usize, end: usize) -> Option<(Stmt, usize)> {
    if t[i] == '{' {
        let (_, e) = block(t, i, end)?;
        return Some((Stmt::Plain((i, e), false), e));
    }
    if let Some((w, j)) = word(t, i, end) {
        let k = skip(t, j, end);
        match w.as_str() {
            "if" => {
                let (cond, after) = group(t, k, end)?;
                let (then, mut e) = block(t, skip(t, after, end), end)?;
                let mut other = None;
                let at = skip(t, e, end);
                if let Some((w2, j2)) = word(t, at, end) {
                    if w2 == "else" {
                        let f = skip(t, j2, end);
                        if let Some((inner, e2)) = block(t, f, end) {
                            other = Some(inner);
                            e = e2;
                        } else if matches!(word(t, f, end), Some((ref w3, _)) if w3 == "if") {
                            let (nested, e2) = statement(t, f, end)?;
                            other = Some(nested.span());
                            e = e2;
                        } else {
                            return None;
                        }
                    }
                }
                return Some((Stmt::If(cond, then, other, (i, e)), e));
            }
            "goto" => {
                let (name, j2) = word(t, k, end)?;
                let s = skip(t, j2, end);
                if s >= end || t[s] != ';' {
                    return None;
                }
                return Some((Stmt::Goto(name, (i, s + 1)), s + 1));
            }
            "for" | "while" | "switch" => {
                let (_, after) = group(t, k, end)?;
                let (_, e) = block(t, skip(t, after, end), end)?;
                return Some((Stmt::Plain((i, e), false), e));
            }
            "do" => {
                let (_, e) = block(t, k, end)?;
                let (w2, j2) = word(t, skip(t, e, end), end)?;
                if w2 != "while" {
                    return None;
                }
                let (_, after) = group(t, skip(t, j2, end), end)?;
                let s = skip(t, after, end);
                if s >= end || t[s] != ';' {
                    return None;
                }
                return Some((Stmt::Plain((i, s + 1), false), s + 1));
            }
            "case" | "default" | "else" => return None,
            _ => {
                if k < end && t[k] == ':' && t.get(k + 1) != Some(&':') {
                    return Some((Stmt::Label(w, (i, k + 1)), k + 1));
                }
            }
        }
    }
    let e = semicolon(t, i, end)?;
    Some((Stmt::Plain((i, e), true), e))
}

fn parse(t: &[char], span: Span) -> Option<Vec<Stmt>> {
    let (mut i, end) = span;
    let mut out = vec![];
    loop {
        i = skip(t, i, end);
        if i >= end {
            return Some(out);
        }
        let (s, next) = statement(t, i, end)?;
        out.push(s);
        i = next;
    }
}

/// Every `word NAME` in the span (`goto loop_3`), as the names.
fn after_word(t: &[char], span: Span, key: &str) -> Vec<String> {
    let mut out = vec![];
    let mut i = span.0;
    while i < span.1 {
        if (t[i].is_ascii_alphabetic() || t[i] == '_') && (i == 0 || !word_char(t[i - 1])) {
            let (w, j) = word(t, i, span.1).unwrap();
            if w == key {
                let name = word(t, skip(t, j, span.1), span.1).map(|x| x.0).unwrap_or_default();
                out.push(name);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn says(t: &[char], span: Span, key: &str) -> bool {
    !after_word(t, span, key).is_empty()
}

fn squash(t: &[char]) -> String {
    t.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

struct Loop<'a> {
    source: &'a [char],
    clean: &'a [char],
    again: &'a str,
    exit: Option<&'a str>,
    shared: Vec<String>,
}

type Lines = Vec<(usize, String)>;

impl Loop<'_> {
    fn text(&self, span: Span) -> String {
        self.source[span.0..span.1].iter().collect::<String>().trim().to_string()
    }

    /// A statement that neither jumps nor leaves a loop around this one: it can stand in the `while` as it is.
    fn inert(&self, s: &Stmt) -> bool {
        match s {
            Stmt::Label(..) | Stmt::Goto(..) => false,
            Stmt::Plain(span, true) => {
                let first = word(self.clean, span.0, span.1).map(|x| x.0).unwrap_or_default();
                !says(self.clean, *span, "goto") && first != "break" && first != "continue"
            }
            Stmt::Plain(span, false) => {
                if says(self.clean, *span, "goto") {
                    return false;
                }
                let first = word(self.clean, span.0, span.1).map(|x| x.0).unwrap_or_default();
                match first.as_str() {
                    "for" | "while" | "do" => true,
                    "switch" => !says(self.clean, *span, "continue"),
                    _ => !says(self.clean, *span, "continue") && !says(self.clean, *span, "break"),
                }
            }
            Stmt::If(_, then, other, span) => {
                if says(self.clean, *span, "goto") {
                    return false;
                }
                let arm = |a: Span| parse(self.clean, a).is_some_and(|l| l.iter().all(|x| self.inert(x)));
                arm(*then) && other.is_none_or(arm)
            }
        }
    }

    /// Statements that fall out of the loop, without the shared exit's statements at their end: at the end of the
    /// list itself, or of both arms of the `if`/`else` it ends with.
    fn without_shared(&self, stmts: &[Stmt], depth: usize) -> Option<Lines> {
        let n = self.shared.len();
        let texts: Vec<String> = stmts.iter().map(|s| self.text(s.span())).collect();
        if texts.len() >= n && texts[texts.len() - n..].iter().zip(&self.shared).all(|(a, b)| squash(&cs(a)) == *b) {
            return Some(texts[..texts.len() - n].iter().map(|t| (depth, t.clone())).collect());
        }
        let (last, init) = stmts.split_last()?;
        let Stmt::If(cond, then, Some(other), _) = last else { return None };
        let mut out: Lines = init.iter().map(|s| (depth, self.text(s.span()))).collect();
        out.push((depth, format!("if ({}) {{", self.text(*cond))));
        out.extend(self.without_shared(&parse(self.clean, *then)?, depth + 1)?);
        out.push((depth, "} else {".to_string()));
        out.extend(self.without_shared(&parse(self.clean, *other)?, depth + 1)?);
        out.push((depth, "}".to_string()));
        Some(out)
    }

    /// The statements of an arm in the loop's last position: a path that goes round again ends without a jump, and a
    /// path that leaves ends in `break;`.
    fn tail(&self, stmts: &[Stmt], depth: usize) -> Option<Lines> {
        let Some((last, init)) = stmts.split_last() else {
            return self.shared.is_empty().then(|| vec![(depth, "break;".to_string())]);
        };
        let mut out: Lines = vec![];
        for s in init {
            if !self.inert(s) {
                return None;
            }
            out.push((depth, self.text(s.span())));
        }
        match last {
            Stmt::Goto(name, _) if name == self.again => {}
            Stmt::Goto(name, _) if Some(name.as_str()) == self.exit => out.push((depth, "break;".to_string())),
            Stmt::Goto(..) | Stmt::Label(..) => return None,
            Stmt::If(cond, then, other, span) if says(self.clean, *span, "goto") => {
                let first = parse(self.clean, *then)?;
                let second = match other {
                    Some(o) => parse(self.clean, *o)?,
                    None => vec![],
                };
                let round = |a: Span| after_word(self.clean, a, "goto").iter().any(|n| n == self.again);
                let (then_round, else_round) = (round(*then), other.is_some_and(round));
                let test = self.text(*cond);
                if !then_round && else_round {
                    out.push((depth, format!("if ({test}) {{")));
                    out.extend(self.tail(&first, depth + 1)?);
                    out.push((depth, "}".to_string()));
                    out.extend(self.tail(&second, depth)?);
                } else if then_round && !else_round {
                    out.push((depth, format!("if ({}) {{", opposite(&test))));
                    out.extend(self.tail(&second, depth + 1)?);
                    out.push((depth, "}".to_string()));
                    out.extend(self.tail(&first, depth)?);
                } else {
                    out.push((depth, format!("if ({test}) {{")));
                    out.extend(self.tail(&first, depth + 1)?);
                    out.push((depth, "} else {".to_string()));
                    out.extend(self.tail(&second, depth + 1)?);
                    out.push((depth, "}".to_string()));
                }
            }
            _ => {
                if !self.inert(last) {
                    return None;
                }
                out = self.without_shared(stmts, depth)?;
                out.push((depth, "break;".to_string()));
            }
        }
        Some(out)
    }
}

fn opposite(test: &str) -> String {
    match negate(&cs(test)) {
        Some(n) => n.iter().collect(),
        None => format!("!({test})"),
    }
}

fn indent_of(source: &[char], at: usize) -> String {
    let line = (0..at).rev().find(|&i| source[i] == '\n').map_or(0, |p| p + 1);
    source[line..at].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

/// The loop at the label `stmts[k]`, as the edit that writes it.
fn loop_at(source: &[char], clean: &[char], body: Span, stmts: &[Stmt], k: usize) -> Option<(usize, usize, Text)> {
    let Stmt::Label(again, label) = &stmts[k] else { return None };
    let mut j = k + 1;
    let mut head = vec![];
    while let Some(Stmt::Plain(span, true)) = stmts.get(j) {
        let first = word(clean, span.0, span.1).map(|x| x.0).unwrap_or_default();
        if head.len() == HEAD || ["goto", "break", "continue", "return"].contains(&first.as_str()) {
            return None;
        }
        head.push(*span);
        j += 1;
    }
    let Some(Stmt::If(cond, then, other, whole)) = stmts.get(j) else { return None };
    let (mut exit, mut shared) = (None, vec![]);
    if let Some(o) = other {
        let mut rest = parse(clean, *o)?;
        if let Some(Stmt::Label(name, _)) = rest.first() {
            exit = Some(name.clone());
            rest.remove(0);
        }
        for s in &rest {
            let Stmt::Plain(span, true) = s else { return None };
            let first = word(clean, span.0, span.1).map(|x| x.0).unwrap_or_default();
            if ["goto", "break", "continue", "return"].contains(&first.as_str()) {
                return None;
            }
            shared.push(*span);
        }
    }
    // Only this loop's two labels are jumped to in its body, and only from its body.
    let inside = after_word(clean, *then, "goto");
    let rounds = inside.iter().filter(|n| *n == again).count();
    let leaves = inside.iter().filter(|n| Some(*n) == exit.as_ref()).count();
    if rounds == 0 || rounds + leaves != inside.len() {
        return None;
    }
    let everywhere = after_word(clean, body, "goto");
    if everywhere.iter().filter(|n| *n == again).count() != rounds
        || everywhere.iter().filter(|n| Some(*n) == exit.as_ref()).count() != leaves
    {
        return None;
    }
    let text = |span: Span| source[span.0..span.1].iter().collect::<String>().trim().to_string();
    let walker = Loop {
        source,
        clean,
        again,
        exit: exit.as_deref(),
        shared: shared.iter().map(|s| squash(&cs(&text(*s)))).collect(),
    };
    let lines = walker.tail(&parse(clean, *then)?, 1)?;
    let pad = indent_of(source, whole.0);
    let mut out = String::from("while (1) {\n");
    for span in &head {
        out.push_str(&format!("{pad}    {}\n", text(*span)));
    }
    out.push_str(&format!("{pad}    if ({}) {{\n{pad}        break;\n{pad}    }}\n", opposite(&text(*cond))));
    for (depth, line) in &lines {
        out.push_str(&format!("{pad}{}{line}\n", "    ".repeat(*depth)));
    }
    out.push_str(&format!("{pad}}}"));
    for span in &shared {
        out.push_str(&format!("\n{pad}{}", text(*span)));
    }
    // The label's own line start is kept, so the `while` takes the test's indentation.
    let start = {
        let line = (0..label.0).rev().find(|&i| source[i] == '\n').map_or(0, |p| p + 1);
        if source[line..label.0].iter().all(|c| *c == ' ' || *c == '\t') { line } else { label.0 }
    };
    Some((start, whole.1, cs(&format!("{pad}{out}"))))
}

/// Every block of the function, the body first: a label's loop is looked for among its own block's statements.
fn blocks(clean: &[char], body: Span) -> Vec<Span> {
    let mut out = vec![body];
    let mut i = body.0;
    while i < body.1 {
        if clean[i] == '{' {
            if let Some((inner, _)) = block(clean, i, body.1) {
                out.push(inner);
            }
        }
        i += 1;
    }
    out
}

fn once(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let body = (part.opening + 1, close(&part.clean, part.opening, '{', '}')? - 1);
    if !says(&part.clean, body, "goto") {
        return None;
    }
    for span in blocks(&part.clean, body) {
        let Some(stmts) = parse(&part.clean, span) else { continue };
        for k in 0..stmts.len() {
            if let Some(change) = loop_at(source, &part.clean, body, &stmts, k) {
                return Some(edit(source, &[change]));
            }
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let mut text = source.to_vec();
    let mut changed = false;
    for _ in 0..ROUNDS {
        match once(&text, name) {
            Some(next) => {
                text = next;
                changed = true;
            }
            None => break,
        }
    }
    if changed { vec![(FAMILY, text)] } else { vec![] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_loop_exits_while_break.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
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

    const NESTED: &str = "void f(s32 n) {\n\
    s32 i;\n\
    s32 j;\n\
    s32 row;\n\
    void *e;\n\
\n\
    i = 0;\n\
    row = 0;\n\
loop_1:\n\
    j = 0;\n\
    if (i < n) {\n\
loop_3:\n\
        if (j < 15) {\n\
            e = get(j);\n\
            if (first(e) == 0) {\n\
                if (second(e) != 0) {\n\
                    take(e, row);\n\
                    row += 4;\n\
                } else {\n\
                    j += 1;\n\
                    goto loop_3;\n\
                }\n\
            } else {\n\
                goto block_9;\n\
            }\n\
        } else {\n\
block_9:\n\
            row += 4;\n\
        }\n\
        i += 1;\n\
        goto loop_1;\n\
    }\n\
}\n";

    #[test]
    fn nested_goto_loops_become_two_while_loops_with_breaks() {
        let out = run(NESTED);
        assert_eq!(out.len(), 1);
        let got: Vec<&str> = out[0].lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let want = [
            "void f(s32 n) {",
            "s32 i;",
            "s32 j;",
            "s32 row;",
            "void *e;",
            "i = 0;",
            "row = 0;",
            "while (1) {",
            "j = 0;",
            "if (i >= n) {",
            "break;",
            "}",
            "while (1) {",
            "if (j >= 15) {",
            "break;",
            "}",
            "e = get(j);",
            "if (first(e) != 0) {",
            "break;",
            "}",
            "if (second(e) != 0) {",
            "take(e, row);",
            "break;",
            "}",
            "j += 1;",
            "}",
            "row += 4;",
            "i += 1;",
            "}",
            "}",
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn an_arm_that_falls_out_without_the_shared_exit_is_declined() {
        let src = NESTED.replace("take(e, row);\nrow += 4;\n", "take(e, row);\n");
        assert_ne!(src, NESTED);
        // The inner loop stays; the outer one holds its labels, so nothing is written.
        assert!(run(&src).is_empty());
    }

    #[test]
    fn a_jump_in_the_middle_of_an_arm_is_declined() {
        let src = "void f(s32 n) {\n\
    s32 i;\n\
    i = 0;\n\
loop_1:\n\
    if (i < n) {\n\
        if (skip(i)) {\n\
            i += 2;\n\
            goto loop_1;\n\
        }\n\
        use(i);\n\
        i += 1;\n\
        goto loop_1;\n\
    }\n\
}\n";
        assert!(run(src).is_empty());
    }

    #[test]
    fn a_break_of_an_enclosing_loop_is_not_caught() {
        let src = "void f(s32 n) {\n\
    s32 i;\n\
    for (;;) {\n\
        i = 0;\n\
loop_1:\n\
        if (i < n) {\n\
            if (stop(i)) {\n\
                break;\n\
            }\n\
            i += 1;\n\
            goto loop_1;\n\
        }\n\
        wait();\n\
    }\n\
}\n";
        assert!(run(src).is_empty());
    }

    #[test]
    fn a_plain_counted_goto_loop_is_one_while() {
        let src = "void f(s32 n) {\n\
    s32 i;\n\
    i = 0;\n\
loop_1:\n\
    if (i < n) {\n\
        use(i);\n\
        i += 1;\n\
        goto loop_1;\n\
    }\n\
    done();\n\
}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        let got: Vec<&str> = out[0].lines().map(str::trim).collect();
        assert_eq!(got[2..], ["i = 0;", "while (1) {", "if (i >= n) {", "break;", "}", "use(i);", "i += 1;", "}", "done();", "}"]);
        assert!(!out[0].contains("goto"));
    }
    #[test]
    fn the_shared_exit_is_taken_from_both_arms_of_a_last_if() {
        let src = NESTED.replace(
            "take(e, row);\nrow += 4;\n",
            "if (odd(e)) {\ntake(e, row);\nrow += 4;\n} else {\nkeep(e);\nrow += 4;\n}\n",
        );
        let out = run(&src);
        assert_eq!(out.len(), 1);
        let flat = out[0].split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(flat.contains("if (second(e) != 0) { if (odd(e)) { take(e, row); } else { keep(e); } break; } j += 1; } row += 4; i += 1; }"));
        assert!(!flat.contains("goto"));
    }
}
