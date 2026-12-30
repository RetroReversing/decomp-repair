//! A run of the same statement over globals a constant stride apart, rolled back into the counted loop over a record
//! array it was unrolled from.
//!
//! IDO unrolls a short counted loop completely, and m2c writes the fields of each record as globals of their own:
//!
//! ```text
//! if ((D_800C4724 != 0) && (x == D_800C4728)) { return 1; }
//! if ((D_800C48B8 != 0) && (x == D_800C48BC)) { return 1; }    ->    for (i = 0; i < 4; i++) {
//! if ((D_800C4A4C != 0) && (x == D_800C4A50)) { return 1; }              if ((D_800C4720[i].m4 != 0) && ..
//! ```
//!
//! Recompiling the statements as written, as1 orders the hoisted `lui`s by each relocation's symbol, so only the
//! table's own symbol gives the target's order (20 -> 0 on an IDO 7.1 -O2 lookup). `strided_record_blocks_loop` rolls
//! blocks that go through one base pointer. Here the record starts at the lowest name or a word or two below it (a
//! first member nothing reads); each start is one child.
//!
//! The meaning is kept: a `D_` name is its symbol's address, so every member lies where its global did, and the loop
//! runs the same statements in the same order. A statement with `break`, `continue`, `goto`, `case` or a label is left
//! alone, as is a global that is not a plain `extern` scalar.
//!
//! A rule can't say this: any number of statements have to differ by one stride in every name, and the record's members
//! are differences of symbol addresses.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "named_global_blocks_loop",
    families: &["named_global_blocks_loop"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "named_global_blocks_loop";
/// The fewest repeats that are taken for a loop.
const FEWEST: usize = 3;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The end of the statement at `at`: past its `;`, or past the block it opens and any `else`.
fn statement_end(t: &[char], at: usize, end: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = at;
    while i < end {
        match t[i] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' => depth -= 1,
            ';' if depth == 0 => return Some(i + 1),
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
                if depth == 0 {
                    let mut k = i + 1;
                    while k < end && t[k].is_whitespace() {
                        k += 1;
                    }
                    if !(t[k..end].starts_with(&['e', 'l', 's', 'e'])) {
                        return Some(i + 1);
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

struct Statement {
    start: usize,
    end: usize,
    shape: String,
    /// (start, end, address) of each `D_` name in it
    names: Vec<(usize, usize, u64)>,
}

/// The top-level statements of the body, those after its declarations.
fn statements(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Statement> {
    let symbol = re(r"\bD_([0-9A-Fa-f]{8})\b");
    let mut out = vec![];
    let mut at = opening + 1;
    let last = end.saturating_sub(1);
    loop {
        while at < last && clean[at].is_whitespace() {
            at += 1;
        }
        if at >= last {
            return out;
        }
        let Some(stop) = statement_end(clean, at, last) else { return out };
        let text = &clean[at..stop];
        let mut names = vec![];
        let mut shape = String::new();
        let mut from = 0;
        for m in symbol.find_all(text) {
            let (a, b) = (m[0].unwrap(), m[1].unwrap());
            names.push((at + a, at + b, u64::from_str_radix(&s(&text[m[2].unwrap()..m[3].unwrap()]), 16).unwrap_or(0)));
            // from the source: `clean` blanks string and character literals, and two calls that print different text
            // are not one statement repeated
            shape.extend(source[at + from..at + a].iter().filter(|c| !c.is_whitespace()));
            shape.push('#');
            from = b;
        }
        shape.extend(source[at + from..stop].iter().filter(|c| !c.is_whitespace()));
        out.push(Statement { start: at, end: stop, shape, names });
        at = stop;
    }
}

/// The stride every name moves by from each statement of the run to the next.
fn stride(run: &[Statement]) -> Option<u64> {
    let step = run[1].names.first()?.2.checked_sub(run[0].names.first()?.2)?;
    let even = run.windows(2).all(|p| p[0].names.len() == p[1].names.len() && p[0].names.iter().zip(&p[1].names).all(|(a, b)| b.2 == a.2 + step));
    (even && step >= 4 && step % 4 == 0).then_some(step)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (opening, end) = (part.opening, part.end);
    let all = statements(source, clean, opening, end);
    // the longest run of one shape, a stride apart
    let mut best: Option<(usize, usize, u64)> = None;
    for first in 0..all.len() {
        let mut n = 1;
        while first + n < all.len() && all[first + n].shape == all[first].shape && !all[first].names.is_empty() {
            n += 1;
        }
        if n >= FEWEST && best.is_none_or(|b| n > b.1) {
            if let Some(step) = stride(&all[first..first + n]) {
                best = Some((first, n, step));
            }
        }
    }
    let Some((first, n, step)) = best else { return vec![] };
    let run = &all[first..first + n];
    let body = &clean[run[0].start..run[0].end];
    // a jump out of the statement would leave the new loop, and a label can't be written once for all of them
    if re(r"\b(?:break|continue|goto|case|default)\b|(?m)^\s*[A-Za-z_]\w*\s*:").search(body, 0).is_some() {
        return vec![];
    }
    let outside = &clean[..opening];
    let declared = |address: u64| {
        let found = re(&format!(r"\bextern\s+(s32|u32|s16|u16|s8|u8|f32)\s+(D_(?i:{address:08X}))\s*;[ \t]*\n?")).search(outside, 0)?;
        let kind = s(&outside[found[2]?..found[3]?]);
        let size = match kind.as_str() {
            "s16" | "u16" => 2,
            "s8" | "u8" => 1,
            _ => 4,
        };
        Some((kind, size, s(&outside[found[4]?..found[5]?]), found[0]?, found[1]?))
    };
    let mut members: BTreeMap<u64, (String, u64)> = BTreeMap::new();
    for one in run {
        for (k, &(_, _, address)) in one.names.iter().enumerate() {
            let Some((kind, size, ..)) = declared(address) else { return vec![] };
            let at = run[0].names[k].2;
            if members.insert(at, (kind.clone(), size)).is_some_and(|old| old.0 != kind) {
                return vec![];
            }
        }
    }
    let lowest = *members.keys().next().unwrap();
    let counter = "record_i";
    if re(&format!(r"\b{counter}\b")).search(clean, 0).is_some() {
        return vec![];
    }
    // every mention of the run's globals, to see which declarations the loop leaves unused
    let used_elsewhere = |symbol: &str| {
        let word = re(&format!(r"\b{symbol}\b"));
        let inside = word.find_all(&clean[opening..end]).iter().any(|m| {
            let at = opening + m[0].unwrap();
            !(run[0].start..run[n - 1].end).contains(&at)
        });
        inside || word.find_all(outside).len() > 1
    };
    let mut out = vec![];
    'start: for below in [4, 0, 8] {
        let Some(base) = lowest.checked_sub(below) else { continue };
        let mut fields = String::new();
        let mut at = 0;
        for (address, (kind, size)) in &members {
            let offset = address - base;
            if offset < at || offset % size != 0 || offset + size > step {
                continue 'start;
            }
            if offset > at {
                fields.push_str(&format!(" char pad{at:X}[{}];", offset - at));
            }
            fields.push_str(&format!(" {kind} m{offset:X};"));
            at = offset + size;
        }
        if at < step {
            fields.push_str(&format!(" char pad{at:X}[{}];", step - at));
        }
        let symbol = format!("D_{base:08X}");
        let record = format!("Rec_{symbol}");
        let own = declared(base);
        if re(&format!(r"\b{record}\b")).search(clean, 0).is_some() {
            continue;
        }
        // the record's symbol may be one of the run's globals, but not one something else reads as a scalar
        if re(&format!(r"\b(?i:{symbol})\b")).search(clean, 0).is_some() && (own.is_none() || used_elsewhere(&own.as_ref().unwrap().2)) {
            continue;
        }
        let mut loop_body = String::new();
        let mut from = run[0].start;
        for &(a, b, address) in &run[0].names {
            loop_body.push_str(&s(&source[from..a]));
            loop_body.push_str(&format!("{symbol}[{counter}].m{:X}", address - base));
            from = b;
        }
        loop_body.push_str(&s(&source[from..run[0].end]));
        let line = source[..run[0].start].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
        let indent: String = source[line..run[0].start].iter().take_while(|c| c.is_whitespace()).collect();
        let mut edits: Vec<Edit> = vec![
            (opening + 1, opening + 1, cs(&format!("\n{indent}s32 {counter};"))),
            (run[0].start, run[n - 1].end, cs(&format!("for ({counter} = 0; {counter} < {n}; {counter}++) {{\n{indent}    {loop_body}\n{indent}}}"))),
        ];
        let mut gone = BTreeSet::new();
        for one in run {
            for &(_, _, address) in &one.names {
                let Some((_, _, spelt, a, b)) = declared(address) else { continue };
                if (address == base || !used_elsewhere(&spelt)) && gone.insert(a) {
                    edits.push((a, b, vec![]));
                }
            }
        }
        let head = re(&format!(r"(?m)^[^\n;#]*\b{}\s*\(", s(name))).search(outside, 0).and_then(|m| m[0]).unwrap_or(0);
        edits.push((head, head, cs(&format!("typedef struct {{{fields} }} {record};\nextern {record} {symbol}[];\n"))));
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "named_global_blocks_loop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUN: &str = "extern s32 D_80001004;\nextern s32 D_80001008;\nextern s32 D_80001104;\nextern s32 D_80001108;\nextern s32 D_80001204;\nextern s32 D_80001208;\ns32 f(s32 x) {\n    if ((D_80001004 != 0) && (x == D_80001008)) {\n        return 1;\n    }\n    if ((D_80001104 != 0) && (x == D_80001108)) {\n        return 1;\n    }\n    if ((D_80001204 != 0) && (x == D_80001208)) {\n        return 1;\n    }\n    return 0;\n}\n";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    #[test]
    fn statements_a_stride_apart_become_a_loop_over_records() {
        let out = run(RUN);
        assert_eq!(out[0], "typedef struct { char pad0[4]; s32 m4; s32 m8; char padC[244]; } Rec_D_80001000;\nextern Rec_D_80001000 D_80001000[];\ns32 f(s32 x) {\n    s32 record_i;\n    for (record_i = 0; record_i < 3; record_i++) {\n        if ((D_80001000[record_i].m4 != 0) && (x == D_80001000[record_i].m8)) {\n        return 1;\n    }\n    }\n    return 0;\n}\n");
        // the lowest name itself as the start, and two words below it
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[1].contains("extern Rec_D_80001004 D_80001004[];") && !out[1].contains("extern s32 D_80001004;"), "{}", out[1]);
    }

    #[test]
    fn leaves_uneven_short_or_jumping_runs() {
        assert!(run(&RUN.replace("x == D_80001208", "x == D_80001108")).is_empty());
        assert!(run(&RUN.replace("return 1;", "goto done;")).is_empty());
        let two = RUN.replace("    if ((D_80001204 != 0) && (x == D_80001208)) {\n        return 1;\n    }\n", "");
        assert!(run(&two).is_empty());
        assert!(run(&RUN.replace("extern s32 D_80001104;\n", "")).is_empty());
    }


    #[test]
    fn statements_that_differ_in_a_literal_are_not_one_statement() {
        let src = "extern s32 D_80001004;\nextern s32 D_80001104;\nextern s32 D_80001204;\nvoid f(void) {\n    g(\"a\", D_80001004);\n    g(\"b\", D_80001104);\n    g(\"c\", D_80001204);\n}\n";
        assert!(run(src).is_empty());
        assert!(run(&src.replace("\"b\"", "\"a\"").replace("\"c\"", "\"a\"")).len() > 0);
        assert!(run(&src.replace("\"a\"", "'a'").replace("\"b\"", "'b'").replace("\"c\"", "'c'")).is_empty());
    }
}
