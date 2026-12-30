//! slot_web_fold: every web of one frame slot under one name and every one-definition m2c temporary written where it
//! is read, the locals left unused dropped, in one child.
//!
//! ```text
//! void *sp5C; void *sp5C_c; void *temp_t5;        void *sp5C;
//! temp_t5 = base + (i * 0x2C);                ->  sp5C = base + (i * 0x2C);
//! sp5C = temp_t5;                                 stop(sp5C);
//! stop(temp_t5);                                  free(sp5C);
//! free(sp5C_c);
//! ```
//!
//! Why (N64 IDO 5.3 `-O1`, a 1331-instruction sequence player): `-O1` gives every declared local a home and stores it at
//! each assignment, so 40 `temp_*` locals and one pointer held under four names (`sp5C`, its copy `temp_t5`, and the
//! `sp5C_c` and `__repair_phase_sp5C` a search's web splits left) made a 0x100 frame where the target's is 0x60. Folding
//! one temporary or merging one web at a time moves the frame and every stack row with it, so each step alone scores worse
//! and a greedy search stops half way; only the whole step pays.
//!
//! Two children: the plain one, and one that also writes a folded `base + (i * size)` pointer's field as the record element
//! the target's code indexes, `((struct { char pad[off]; struct { u8 b[size]; } a[1]; } *) base)->a[i]`. From the 8137
//! draft they score 5002 and 2554; from 2554 the shipped rules, mirrors and `shifted_term_sum_swap` reach 0.
//!
//! A JSON rule can't say it: it takes counting each captured local's definitions, following which operands are written
//! between a definition and its reads, and renaming one match's name at every other match.
use std::collections::HashSet;

use super::c_scan::{close, enclosing_block, header_before, header_opens_loop};
use super::csource::find;
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "slot_web_fold";
/// Fewer temporaries than this (and no web to merge) is `reload_temp_inline` and `single_use_inline`'s work.
const MIN_FOLDS: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 161,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Byte offsets where `name` is a whole identifier that is not a struct member.
fn places(text: &str, name: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let word = |k: usize| b.get(k).map_or(false, |&c| is_word(c as char));
    text.match_indices(name)
        .map(|(at, _)| at)
        .filter(|&at| {
            !(at > 0 && word(at - 1)) && !word(at + name.len()) && !text[..at].ends_with('.') && !text[..at].ends_with("->")
        })
        .collect()
}

fn rename(text: &str, name: &str, with: &str) -> String {
    let (mut out, mut from) = (String::with_capacity(text.len()), 0);
    for at in places(text, name) {
        out.push_str(&text[from..at]);
        out.push_str(with);
        from = at + name.len();
    }
    out.push_str(&text[from..]);
    out
}

/// Whether the name at `at` is written there: `n = `, `n += `, `n++`, `++n`.
fn written(text: &str, at: usize, name: &str) -> bool {
    let after = text[at + name.len()..].trim_start();
    let before = text[..at].trim_end();
    let assigns = after.starts_with('=') && !after.starts_with("==")
        || ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=", "++", "--"].iter().any(|op| after.starts_with(op));
    assigns && !before.ends_with('*') || before.ends_with("++") || before.ends_with("--") || before.ends_with('&') && !before.ends_with("&&") && binary_free(before)
}

/// The `&` at the end of `before` takes an address rather than masking: nothing it could mask stands before it (a cast's
/// `)` is no operand).
fn binary_free(before: &str) -> bool {
    let left = before[..before.len() - 1].trim_end();
    if !left.ends_with(')') {
        return !left.ends_with(|c: char| is_word(c) || c == ']');
    }
    let Some(open) = left.rfind('(') else { return false };
    let inner = left[open + 1..left.len() - 1].trim();
    let first = inner.split(|c: char| !is_word(c)).next().unwrap_or("");
    inner.ends_with('*') || ["s8", "u8", "s16", "u16", "s32", "u32", "int", "uintptr_t"].contains(&first) && first == inner
}

/// A `*` written against its operand (binary `a * b` is spaced, a cast's `T *)` closes), an index or an arrow.
fn dereferences(text: &str) -> bool {
    let b = text.as_bytes();
    text.contains('[') || text.contains("->") || text.contains("M2C_FIELD") || (0..b.len()).any(|k| b[k] == b'*' && b.get(k + 1).map_or(false, |&c| c == b'(' || is_word(c as char)))
}

/// A `D_` symbol read (not one whose address is taken): a call may change it.
fn reads_global(text: &str) -> bool {
    let globals = identifiers(text).into_iter().filter(|w| w.starts_with("D_"));
    globals.into_iter().any(|w| places(text, &w).iter().any(|&at| !text[..at].trim_end().ends_with('&')))
}

/// A completed statement among `text` writes memory, so a load can't move past it.
fn stores_memory(text: &str) -> bool {
    text.split(|c| matches!(c, ';' | '{' | '}')).any(|statement| {
        let b = statement.as_bytes();
        let assignment = (0..b.len()).find(|&k| {
            b[k] == b'=' && b.get(k + 1) != Some(&b'=') && !(k > 0 && matches!(b[k - 1], b'=' | b'!'))
                && !(k > 0 && matches!(b[k - 1], b'<' | b'>') && !(k > 1 && b[k - 2] == b[k - 1]))
        });
        statement.contains(")++") || statement.contains(")--") || assignment.map_or(false, |k| {
            let left = &statement[..k];
            dereferences(left) || left.trim_start().starts_with("D_") || left.trim_start().starts_with("M2C_FIELD")
        })
    })
}

/// How far a value read last at `last` must stay good: a loop around that read which opened after the definition ran
/// reads it again on every turn, so through that loop's closing brace.
fn live_until(body: &str, defined: usize, last: usize) -> usize {
    let text: Vec<char> = body.chars().collect();
    let chars = |byte: usize| body[..byte].chars().count();
    let (from, mut at, mut end) = (chars(defined) as isize, chars(last), chars(last));
    while let Some(open) = enclosing_block(&text, at as isize, from).filter(|&o| o >= 0) {
        let looped = header_before(&text, open).map_or(false, |h| header_opens_loop(&h, &[]));
        if looped {
            end = close(&text, open, &['{'], &['}']).filter(|&c| c >= 0).map_or(text.len(), |c| c as usize);
        }
        at = open as usize;
    }
    text[..end].iter().map(|c| c.len_utf8()).sum()
}

struct Declared {
    name: String,
    /// The line's byte span, newline included.
    span: (usize, usize),
}

/// The one-name scalar and pointer declarations of the body, at any depth.
fn declarations(body: &str) -> Vec<Declared> {
    let (mut out, mut at) = (vec![], 0);
    for line in body.split_inclusive('\n') {
        let span = (at, at + line.len());
        at += line.len();
        let Some(text) = line.trim().strip_suffix(';') else { continue };
        let words: Vec<&str> = text.split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty()).collect();
        let plain = words.len() >= 2
            && words.iter().all(|w| w.chars().all(is_word))
            && !matches!(words[0], "return" | "goto" | "typedef" | "break" | "continue");
        if plain {
            out.push(Declared { name: words[words.len() - 1].to_string(), span });
        }
    }
    out
}

fn without_declaration(body: &str, name: &str) -> String {
    match declarations(body).into_iter().find(|d| d.name == name) {
        Some(d) => format!("{}{}", &body[..d.span.0], &body[d.span.1..]),
        None => body.to_string(),
    }
}

/// The statement lines `name = rhs;`: `(line start, line end, rhs)`.
fn definitions(body: &str, name: &str) -> Vec<(usize, usize, String)> {
    let (mut out, mut at) = (vec![], 0);
    for line in body.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let Some(rest) = line.trim().strip_prefix(name) else { continue };
        let Some(rhs) = rest.trim_start().strip_prefix('=').filter(|r| !r.starts_with('=')) else { continue };
        let Some(rhs) = rhs.trim().strip_suffix(';') else { continue };
        // One statement: a `;` inside a cast's record type (`struct { char pad[4]; .. }`) ends nothing.
        let mut depth = 0i32;
        let second = rhs.chars().any(|c| {
            depth += i32::from(c == '{') - i32::from(c == '}');
            c == ';' && depth == 0
        });
        if !second {
            out.push((start, at, rhs.to_string()));
        }
    }
    out
}

fn writes(body: &str, name: &str) -> usize {
    let declared: Vec<(usize, usize)> = declarations(body).into_iter().filter(|d| d.name == name).map(|d| d.span).collect();
    places(body, name)
        .into_iter()
        .filter(|&at| !declared.iter().any(|s| s.0 <= at && at < s.1) && written(body, at, name))
        .count()
}

fn drop_self_copies(body: &str) -> String {
    body.split_inclusive('\n')
        .filter(|line| {
            let Some(text) = line.trim().strip_suffix(';') else { return true };
            !text.split_once(" = ").map_or(false, |(a, b)| a == b && a.chars().all(is_word))
        })
        .collect()
}

fn is_slot(name: &str) -> bool {
    name.strip_prefix("sp").map_or(false, |h| !h.is_empty() && h.chars().all(|c| c.is_ascii_digit() || ('A'..='F').contains(&c)))
}

fn is_temporary(name: &str) -> bool {
    name.starts_with("temp_") || name.starts_with("__repair_load_")
}

/// One web never reads across the other's definitions: going down the text, each read of either name comes after a
/// definition of its own name (or the copy that joins them). A name nothing defines lost its assignment to a search.
fn webs_apart(body: &str, from: &str, into: &str) -> bool {
    let declared: Vec<(usize, usize)> = declarations(body).into_iter().map(|d| d.span).collect();
    let mut all: Vec<(usize, &str)> = places(body, from).into_iter().map(|at| (at, from)).collect();
    all.extend(places(body, into).into_iter().map(|at| (at, into)));
    all.retain(|&(at, _)| !declared.iter().any(|s| s.0 <= at && at < s.1));
    all.sort_unstable();
    let joins = format!("{into} = {from};");
    let defined = [writes(body, from) > 0, writes(body, into) > 0];
    let mut last: Option<&str> = None;
    for (at, name) in all {
        let line = body[..at].rfind('\n').map_or(0, |k| k + 1);
        let join = body[line..].trim_start().starts_with(&joins);
        if join {
            last = None; // Both names hold the value from here.
        } else if written(body, at, name) {
            last = Some(name);
        } else if last.map_or(false, |l| l != name) && defined[(name == into) as usize] {
            return false;
        }
    }
    true
}

/// Temporaries copied into a slot, then `sp5C_c`, `__repair_phase_sp5C` and `sp56_arm`, become the slot. Copies go first: a
/// web split that lost its assignment reads the value a copied temporary gave the slot, so joined early it would look live.
fn merge_webs(mut body: String) -> (String, usize) {
    let mut merged = 0;
    loop {
        let names: HashSet<String> = declarations(&body).into_iter().map(|d| d.name).collect();
        let copy = body.lines().find_map(|line| {
            let (into, from) = line.trim().strip_suffix(';')?.split_once(" = ")?;
            let found = is_slot(into) && is_temporary(from) && names.contains(into) && names.contains(from);
            (found && webs_apart(&body, from, into)).then(|| (from.to_string(), into.to_string()))
        });
        let Some((from, into)) = copy else { break };
        body = drop_self_copies(&rename(&without_declaration(&body, &from), &from, &into));
        merged += 1;
    }
    let names: Vec<String> = declarations(&body).into_iter().map(|d| d.name).collect();
    for slot in names.iter().filter(|n| is_slot(n)) {
        for alias in [format!("{slot}_c"), format!("__repair_phase_{slot}"), format!("{slot}_arm")] {
            if names.contains(&alias) && webs_apart(&body, &alias, slot) {
                body = rename(&without_declaration(&body, &alias), &alias, slot);
                merged += 1;
            }
        }
    }
    (body, merged)
}

/// Names applied as functions: an identifier directly before `(` that is not a type cast or `sizeof`.
fn calls(text: &str) -> bool {
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if !is_word(c[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < c.len() && is_word(c[i]) {
            i += 1;
        }
        let word: String = c[start..i].iter().collect();
        if c.get(i) == Some(&'(') && !word.starts_with(|c: char| c.is_ascii_digit()) && !matches!(word.as_str(), "if" | "while" | "for" | "switch" | "return" | "sizeof") {
            return true;
        }
    }
    // A call through a function pointer: `(*(s32 (**)(void *))(p + 8))(p)`.
    text.contains("(**)") || text.contains("(*)(")
}

fn identifiers(text: &str) -> Vec<String> {
    text.split(|c: char| !is_word(c)).filter(|w| w.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')).map(String::from).collect()
}

/// The first `(` closes at the last character. A second pair around it would hide the expression from the later rules.
fn enclosed(text: &str) -> bool {
    let mut depth = 0i32;
    text.starts_with('(')
        && text.char_indices().all(|(at, c)| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth > 0 || at + 1 == text.len()
        })
}

/// A temporary with one definition, a plain expression whose names are not written and (when it loads) across no call
/// before its last read, is written where it is read.
fn fold_temporaries(mut body: String) -> (String, usize) {
    let mut folded = 0;
    loop {
        let mut changed = false;
        for name in declarations(&body).into_iter().map(|d| d.name).filter(|n| is_temporary(n)) {
            let defs = definitions(&body, &name);
            if defs.len() != 1 || writes(&body, &name) != 1 {
                continue;
            }
            let (start, end, rhs) = defs[0].clone();
            if calls(&rhs) || places(&rhs, &name).len() > 0 || places(&body[..start], &name).len() > 1 {
                continue;
            }
            let Some(&last) = places(&body[end..], &name).last() else { continue };
            let between = &body[end..live_until(&body, end, end + last)];
            // The call whose argument the last read is comes after that read's own evaluation.
            let finished = &between[..between.rfind(';').map_or(0, |k| k + 1)];
            // (a global's value changes under a call; a store through a pointer is taken not to reach it)
            if dereferences(&rhs) && (calls(finished) || stores_memory(finished)) || reads_global(&rhs) && calls(finished) || identifiers(&rhs).iter().any(|i| writes(between, i) > 0) {
                continue;
            }
            let value = if rhs.chars().all(is_word) || enclosed(&rhs) { rhs.clone() } else { format!("({rhs})") };
            let rest = format!("{}{}", &body[..start], rename(&body[end..], &name, &value));
            body = without_declaration(&rest, &name);
            folded += 1;
            changed = true;
            break;
        }
        if !changed {
            return (body, folded);
        }
    }
}

fn drop_unused(mut body: String) -> String {
    for d in declarations(&body).into_iter().map(|d| d.name).collect::<Vec<_>>() {
        if places(&body, &d).len() == 1 {
            body = without_declaration(&body, &d);
        }
    }
    body
}

/// `(*(T *)((s8 *)(base + (i * size)) + off))` as a field of the record element.
fn record_elements(body: &str) -> Option<String> {
    let pattern = re(r"\(\*\((\w+(?: \*+)?) ?\*\)\(\(s8 \*\)\((\w+) \+ \((\w+|\(\(s32\) \w+ >> \d+\)) \* (0x[0-9A-Fa-f]+)\)\) \+ (0x[0-9A-Fa-f]+)\)\)");
    let text: Vec<char> = body.chars().collect();
    let (mut out, mut from) = (String::new(), 0);
    for m in finditer(&pattern, &text, 0, text.len()) {
        let (a, b) = (m[0]?, m[1]?);
        let g = |n: usize| group(&text, &m, n).iter().collect::<String>();
        out.extend(&text[from..a]);
        let space = if g(1).ends_with('*') { "" } else { " " };
        out.push_str(&format!(
            "(*({}{space}*)&((struct {{ char pad[{}]; struct {{ u8 b[{}]; }} a[1]; }} *) {})->a[{}])",
            g(1), g(5), g(4), g(2), g(3)
        ));
        from = b;
    }
    if from == 0 {
        return None;
    }
    out.extend(&text[from..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let body: String = source[s..e].iter().collect();
    if !body.contains("temp_") {
        return vec![];
    }
    let (body, merged) = merge_webs(body);
    let (body, folded) = fold_temporaries(body);
    if merged == 0 && folded < MIN_FOLDS {
        return vec![];
    }
    let body = drop_unused(body);
    [record_elements(&body), Some(body.clone())]
        .into_iter()
        .flatten()
        .map(|text| {
            let mut child: Vec<char> = source[..s].to_vec();
            child.extend(text.chars());
            child.extend_from_slice(&source[e..]);
            (cs(FAMILY), child)
        })
        .filter(|(_, child)| child != source)
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "slot_web_fold.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const DRAFT: &str = "void f(u8 *arg0) {
    void *sp5C;
    void *sp5C_c;
    s32 temp_t0;
    void *temp_t5;
    void *temp_t6;
    s32 temp_t7;
    s32 unused;

    for (i = 0; i < 4; i++) {
        temp_t5 = base + (i * 0x2C);
        sp5C = temp_t5;
        stop(temp_t5);
    }
    start(sp5C_c);
    temp_t6 = (*(s32 *)((s8 *)(arg0 + (n * 0x24)) + 0x118));
    g = temp_t6;
    temp_t0 = temp_t7 + 1;
    temp_t7 = n * 2;
    h = temp_t0 + temp_t7;
}
";

    #[test]
    fn merges_webs_and_folds_temporaries_in_one_child() {
        let out = all(DRAFT);
        assert_eq!(out.len(), 2, "{out:?}");
        let plain = &out[1];
        assert!(plain.contains("{\n    void *sp5C;\n    s32 temp_t0;\n    s32 temp_t7;\n\n"), "{plain}");
        assert!(plain.contains("        sp5C = base + (i * 0x2C);\n        stop(sp5C);\n    }\n    start(sp5C);\n"), "{plain}");
        assert!(plain.contains("g = (*(s32 *)((s8 *)(arg0 + (n * 0x24)) + 0x118));"), "{plain}");
        assert!(out[0].contains("g = (*(s32 *)&((struct { char pad[0x118]; struct { u8 b[0x24]; } a[1]; } *) arg0)->a[n]);"), "{}", out[0]);
    }

    #[test]
    fn folds_a_load_through_a_record_cast_and_retypes_a_pointer_field() {
        let src = "void f(u8 *arg0) {
    void *sp5C;
    void *sp5C_c;
    u8 *temp_t0;
    void *temp_t5;

    temp_t5 = base + (n * 0x2C);
    sp5C = temp_t5;
    stop(sp5C_c);
    temp_t5 = base + (m * 0x2C);
    stop(temp_t5);
    temp_t0 = (*(u8 **)&((struct { char pad[0x110]; u8 *a[1]; } *) arg0)->a[n]);
    g = *temp_t0;
    h = (*(u8 **)((s8 *)(arg0 + (n * 0x24)) + 0x118));
}
";
        let out = all(src);
        assert!(out[1].contains("g = *(*(u8 **)&((struct { char pad[0x110]; u8 *a[1]; } *) arg0)->a[n]);"), "{}", out[1]);
        assert!(out[1].contains("    stop(sp5C);\n    sp5C = base + (m * 0x2C);\n    stop(sp5C);\n"), "{}", out[1]);
        assert!(out[0].contains("h = (*(u8 **)&((struct { char pad[0x118]; struct { u8 b[0x24]; } a[1]; } *) arg0)->a[n]);"), "{}", out[0]);
    }

    #[test]
    fn declines_a_value_that_changes_while_it_is_still_read() {
        let folds = "    temp_t1 = 1;\n    temp_t2 = 2;\n    temp_t3 = 3;\n    temp_t4 = 4;\n    q(temp_t1, temp_t2, temp_t3, temp_t4);\n}\n";
        let declared = "    s32 temp_t0;\n    s32 temp_t1;\n    s32 temp_t2;\n    s32 temp_t3;\n    s32 temp_t4;\n\n";
        for kept in [
            // A store through a pointer between a load and its read.
            "    temp_t0 = (*(s32 *)p);\n    (*(s32 *)q) = 0;\n    h = temp_t0;\n",
            // A loop reads it again after its operand steps.
            "    temp_t0 = a + 1;\n    do {\n        g = temp_t0;\n        a++;\n    } while (a < 4);\n",
            // A call through a function pointer.
            "    temp_t0 = (*(s32 *)p);\n    (*(void (**)(void))q)();\n    h = temp_t0;\n",
            // Its address is taken past a cast.
            "    temp_t0 = a + 1;\n    r((s32 *)&temp_t0);\n    h = temp_t0;\n",
        ] {
            let out = all(&format!("void f(s32 *p) {{\n{declared}{kept}{folds}"));
            assert!(!out.is_empty() && out.iter().all(|t| t.contains("    s32 temp_t0;\n")), "{kept}: {out:?}");
        }
    }

    #[test]
    fn declines_live_webs_and_a_load_across_a_call() {
        let live = "void f(void) {\n    s32 sp10;\n    s32 sp10_c;\n\n    sp10 = 1;\n    sp10_c = 2;\n    g(sp10);\n    g(sp10_c);\n}\n";
        assert!(all(&format!("{live}// temp_")).is_empty());
        let call = "void f(s32 *p) {\n    s32 sp10;\n    s32 sp10_c;\n    s32 temp_t0;\n\n    temp_t0 = (*(s32 *)p);\n    g();\n    h = temp_t0;\n}\n";
        let out = all(call);
        assert!(out.is_empty() || out.iter().all(|t| t.contains("temp_t0 = (*(s32 *)p);")), "{out:?}");
    }
    #[test]
    fn a_field_or_a_global_is_not_read_again_after_a_call() {
        let folds = "    temp_t1 = 1;\n    temp_t2 = 2;\n    temp_t3 = 3;\n    temp_t4 = 4;\n    q(temp_t1, temp_t2, temp_t3, temp_t4);\n}\n";
        for load in ["M2C_FIELD(p, s32 *, 4)", "D_80001000"] {
            let src = format!("void f(s32 *p) {{\n    s32 temp_t0;\n    s32 temp_t1;\n    s32 temp_t2;\n    s32 temp_t3;\n    s32 temp_t4;\n\n    temp_t0 = {load};\n    g();\n    h = temp_t0;\n{folds}");
            let out = all(&src);
            assert!(!out.is_empty() && out.iter().all(|t| t.contains(&format!("temp_t0 = {load};"))), "{load}: {out:?}");
        }
    }

}
