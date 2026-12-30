//! A record table walked by its byte offset, written as the array it is, indexed by a counter.
//!
//! m2c drafts a key/value scan as `off += 8;` with `*((M2C_UNK *)((s8 *)&D_801705C8 + off))` and the second member read
//! through the symbol four bytes on (`&D_801705CC + off`). The rule `parallel_word_tables_record_array` covers the case
//! where a counter is beside the offset (`off = i * 8;`); here the offset is the only counter. It becomes
//! `typedef struct { s32 m0; s32 m4; } Rec; extern Rec D_801705C8[];`, `D_801705C8[off].m4` and `off += 1`. A second
//! child also puts the `return` that follows the loop in place of its one `break`: an SN GCC 2.7.2 key scan went
//! 115 -> 0 with both, and 635 with the array alone.
//!
//! The meaning is kept: the same addresses are read (a `D_` name is the symbol's address, so the member offsets are
//! exact), and the offset variable has no other use, so counting records instead of bytes changes nothing.
//!
//! A rule can't say this: the member offsets are differences of symbol addresses, and every use of the offset has to
//! be counted.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "offset_counter_record_array",
    families: &["offset_counter_record_array"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "offset_counter_record_array";
/// The most offset variables taken in one function: two children each.
const LIMIT: usize = 3;
const LARGEST_RECORD: u64 = 64;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

struct Read {
    start: usize,
    end: usize,
    kind: String,
    symbol: String,
    offset: String,
}

/// The `}` that closes the `{` at `open`.
fn closing(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, c) in t.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// `source` with the `return` after the endless loop holding `off += 1;` in place of the loop's one `break`.
fn return_in_loop(source: &[char], name: &[char], off: &str) -> Option<Text> {
    let part = view(source, name)?;
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let step = opening + re(&format!(r"(?<![\w.>])\b{off}\s*\+=\s*1\s*;")).search(&clean[opening..end], 0)?[0]?;
    let head = re(r"\bfor\s*\(\s*;\s*;\s*\)\s*\{|\bwhile\s*\(\s*1\s*\)\s*\{");
    for m in head.find_all(&clean[opening..end]) {
        let brace = opening + m[1]? - 1;
        let close = closing(clean, brace)?;
        if !(brace < step && step < close) {
            continue;
        }
        let inside = &clean[brace..close];
        // a `break` of a nested loop or switch would leave that one
        if re(r"\b(?:for|while|do|switch)\b").search(inside, 0).is_some() {
            return None;
        }
        let breaks = re(r"\bbreak\s*;").find_all(inside);
        let [found] = breaks.as_slice() else { return None };
        let tail = &clean[close + 1..end];
        let last = re(r"\A\s*(return\b[^;{}]*;)\s*\}").search(tail, 0)?;
        let (a, b) = (close + 1 + last[2]?, close + 1 + last[3]?);
        return Some(edit(source, &[(brace + found[0]?, brace + found[1]?, source[a..b].to_vec()), (a, b, vec![])]));
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (opening, end) = (part.opening, part.end);
    let read = re(&format!(
        r"\*\s*\(\s*\(\s*(s32|u32|int|M2C_UNK|M2C_UNK32)\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*(?&)\s*(D_[0-9A-Fa-f]{{8}})\s*\+\s*({IDENT})\s*\)\s*\)"
    ));
    let mut offsets: Vec<(String, Vec<Read>)> = vec![];
    for m in read.find_all(&clean[opening..end]) {
        let text = |k: usize| s(&clean[opening + m[2 * k].unwrap()..opening + m[2 * k + 1].unwrap()]);
        let kind = text(1);
        let kind = if kind.starts_with("M2C") { "s32".to_string() } else { kind };
        let one = Read { start: opening + m[0].unwrap(), end: opening + m[1].unwrap(), kind, symbol: text(2), offset: text(3) };
        match offsets.iter_mut().find(|o| o.0 == one.offset) {
            Some(o) => o.1.push(one),
            None => offsets.push((one.offset.clone(), vec![one])),
        }
    }
    let mut out = vec![];
    'offsets: for (off, reads) in offsets.iter().take(LIMIT) {
        let body = &clean[opening..end];
        let uses = re(&format!(r"(?<![\w.>])\b{off}\b")).find_all(body).len();
        let declared = re(&format!(r"\b(?:s32|u32|int)\s+{off}\s*;")).find_all(body);
        let zero = re(&format!(r"(?<![\w.>])\b{off}\s*=\s*0\s*;")).find_all(body);
        let steps = re(&format!(r"(?<![\w.>])\b{off}\s*\+=\s*(0x[0-9A-Fa-f]+|\d+)\s*;")).find_all(body);
        if declared.len() != 1 || zero.len() != 1 || steps.len() != 1 || uses != reads.len() + 3 {
            continue;
        }
        let number = s(&body[steps[0][2].unwrap()..steps[0][3].unwrap()]);
        let step = number.strip_prefix("0x").map_or_else(|| number.parse::<u64>().ok(), |h| u64::from_str_radix(h, 16).ok());
        let Some(step) = step.filter(|k| (8..=LARGEST_RECORD).contains(k) && k % 4 == 0) else { continue };
        let address = |sym: &str| u64::from_str_radix(&sym[2..], 16).unwrap_or(0);
        let base = reads.iter().min_by_key(|r| address(&r.symbol)).unwrap().symbol.clone();
        let mut members: BTreeMap<u64, &str> = BTreeMap::new();
        for r in reads {
            let d = address(&r.symbol) - address(&base);
            if d >= step || d % 4 != 0 || *members.entry(d).or_insert(&r.kind) != r.kind.as_str() {
                continue 'offsets;
            }
        }
        // one symbol is a plain table stepped over every few words, not two members
        if members.len() < 2 || re(&format!(r"\b{base}\b")).find_all(body).len() != reads.iter().filter(|r| r.symbol == base).count() {
            continue;
        }
        let record = format!("Rec_{base}");
        if re(&format!(r"\b{record}\b")).search(clean, 0).is_some() {
            continue;
        }
        let outside = &clean[..opening];
        let declaration = |sym: &str| re(&format!(r"\bextern\s+{IDENT}(?:\s*\*)*\s*\b{sym}\s*;[ \t]*\n?")).search(outside, 0);
        let Some(first) = declaration(&base) else { continue };
        if re(&format!(r"\b{base}\b")).find_all(outside).len() != 1 {
            continue;
        }
        let mut fields = String::new();
        let mut at = 0;
        for (d, kind) in &members {
            if *d > at {
                fields.push_str(&format!(" char pad{at:X}[{}];", d - at));
            }
            fields.push_str(&format!(" {kind} m{d:X};"));
            at = d + 4;
        }
        if at < step {
            fields.push_str(&format!(" char pad{at:X}[{}];", step - at));
        }
        let mut edits: Vec<Edit> = vec![(first[0].unwrap(), first[1].unwrap(), cs(&format!("typedef struct {{{fields} }} {record};\nextern {record} {base}[];\n")))];
        // the other symbols' declarations go with their last use
        for sym in reads.iter().map(|r| &r.symbol).filter(|s| **s != base).collect::<std::collections::BTreeSet<_>>() {
            let here = reads.iter().filter(|r| r.symbol == *sym).count();
            let word = re(&format!(r"\b{sym}\b"));
            if let Some(d) = declaration(sym) {
                if word.find_all(body).len() == here && word.find_all(outside).len() == 1 {
                    edits.push((d[0].unwrap(), d[1].unwrap(), vec![]));
                }
            }
        }
        for r in reads {
            let d = address(&r.symbol) - address(&base);
            edits.push((r.start, r.end, cs(&format!("{base}[{off}].m{d:X}"))));
        }
        let (a, b) = (opening + steps[0][0].unwrap(), opening + steps[0][1].unwrap());
        edits.push((a, b, cs(&format!("{off} += 1;"))));
        let array = edit(source, &edits);
        if let Some(both) = return_in_loop(&array, name, off) {
            out.push((cs(FAMILY), both));
        }
        out.push((cs(FAMILY), array));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "offset_counter_record_array.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCAN: &str = "extern M2C_UNK D_80001000;\nextern M2C_UNK D_80001004;\ns32 f(s32 key) {\n    s32 k;\n    s32 off;\n\n    off = 0;\n    for (;;) {\n        k = *((M2C_UNK *)((s8 *)&D_80001000 + off));\n        if (k == 0) {\n            return 0;\n        }\n        if (k == key) {\n            break;\n        }\n        off += 8;\n    }\n    return *((M2C_UNK *)((s8 *)&D_80001004 + off));\n}\n";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    #[test]
    fn a_byte_offset_scan_becomes_a_record_array() {
        let out = run(SCAN);
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0], "typedef struct { s32 m0; s32 m4; } Rec_D_80001000;\nextern Rec_D_80001000 D_80001000[];\ns32 f(s32 key) {\n    s32 k;\n    s32 off;\n\n    off = 0;\n    for (;;) {\n        k = D_80001000[off].m0;\n        if (k == 0) {\n            return 0;\n        }\n        if (k == key) {\n            return D_80001000[off].m4;\n        }\n        off += 1;\n    }\n    \n}\n");
        assert!(out[1].contains("            break;\n") && out[1].contains("    return D_80001000[off].m4;\n"), "{}", out[1]);
    }

    #[test]
    fn keeps_the_offset_that_has_another_use_or_a_member_outside_the_record() {
        assert!(run(&SCAN.replace("if (k == 0)", "if (off == 0)")).is_empty());
        assert!(run(&SCAN.replace("off += 8;", "off += 4;")).is_empty());
        assert!(run(&SCAN.replace("D_80001004", "D_80001008")).is_empty());
        assert!(run(&SCAN.replace("off = 0;", "off = 8;")).is_empty());
        // one symbol is no record
        assert!(run(&SCAN.replace("D_80001004", "D_80001000")).is_empty());
    }

    #[test]
    fn leaves_the_return_where_a_nested_loop_has_the_break() {
        let out = run(&SCAN.replace("            return 0;\n", "            while (g()) { break; }\n            return 0;\n"));
        assert_eq!(out.len(), 1, "{out:?}");
    }
}
