//! Rust-only repair: the case labels on a `default:` arm made to span exactly the target's jump table.
//!
//! The guard `addiu t, x, -min; sltiu at, t, count` gives the table's range. A label outside it (m2c's `case 0:`) is
//! dropped and each value of the range no label names is added, so the compiler keeps a table of that range: a
//! 127-instruction N64 routine (IDO 7.1 -O2), 1558 -> 1363, the rest other rewrites'.
//!
//! A Thumb table (`cmp r0, #SPAN; bls; b default` or `bhi default`, ... `mov pc, r0`) lies in the function's own listing,
//! so there each value whose entry is the default's address and that no case names is added, and only those. A switch
//! whose cases start above the table's first value compiles to a shorter table, or to compares below five cases:
//! a 100-instruction GBA function with cases 2 to 15 of a table from 0 (old_agbcc -mthumb-interwork -O2), 5875 -> 0.
//! A Thumb switch with no `default:` gets them as an empty arm at its end (`case 1: break;`): with four of the five values
//! of a table from 0 to 4 named, agbcc writes compares (a 930-line GBA text page, 18145 -> 0).
//! A draft that keeps the subtraction in the `switch` (`switch (t - 0x3C)` with cases from 0) has its labels from zero:
//! a 102-instruction tile lookup (agbcc -mthumb-interwork -O2), 7795 -> 3085.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "jump_table_default_labels",
    families: &["jump_table_default_labels"],
    needs: &["source", "name", "asm"],
    order: 176,
    lanes: &["draft", "beam", "local"],
    archs: &["mips", "arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "jump_table_default_labels";

/// A number, or the address a listing's label is named by (`_080019FC`).
fn address(word: &str) -> Option<i64> {
    let word = word.trim().trim_start_matches('=');
    match word.strip_prefix("0x").or_else(|| word.strip_prefix('_')) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => word.parse().ok(),
    }
}

/// The Thumb jump tables of a listing: the lowest case value, and whether each entry is the default's address.
fn thumb_tables(asm: &str) -> Vec<(i64, Vec<bool>)> {
    let mut code: Vec<(String, Vec<String>)> = vec![];
    // the data after each labelled address, byte by byte
    let mut data: Vec<(i64, u8)> = vec![];
    let mut at: Option<i64> = None;
    let mut words: Vec<(String, i64)> = vec![];
    for line in asm.lines() {
        let line = line.split('@').next().unwrap_or("").trim();
        let (label, rest) = match line.split_once(':') {
            Some((label, rest)) => (Some(label.trim()), rest.trim()),
            None => (None, line),
        };
        if let Some(label) = label {
            at = label.starts_with('_').then(|| address(label)).flatten();
        }
        let (op, operands) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let operands: Vec<String> = operands.split(',').map(|o| o.trim().to_string()).filter(|o| !o.is_empty()).collect();
        if matches!(op, ".4byte" | ".byte") {
            for operand in &operands {
                let value = address(operand);
                if let (Some(label), Some(value), ".4byte") = (label, value, op) {
                    words.push((label.to_string(), value));
                }
                let size = if op == ".byte" { 1 } else { 4 };
                if let (Some(place), Some(value)) = (at, value) {
                    data.extend((0..size).map(|i| (place + i, (value >> (8 * i)) as u8)));
                }
                at = at.map(|place| place + size);
            }
        } else if !op.is_empty() {
            at = None;
            code.push((op.to_string(), operands));
        }
    }
    let word = |place: i64| -> Option<i64> {
        (0..4).try_fold(0, |sum, i| data.iter().find(|d| d.0 == place + i).map(|d| sum | (d.1 as i64) << (8 * i)))
    };
    let step = |operands: &[String]| operands.last().and_then(|o| o.strip_prefix('#')).and_then(address);
    let mut out = vec![];
    for (i, (op, operands)) in code.iter().enumerate() {
        let (Some(span), true) = (step(operands), op == "cmp") else { continue };
        let default = match (code.get(i + 1), code.get(i + 2)) {
            (Some((b, to)), _) if b == "bhi" => to,
            (Some((b, _)), Some((jump, to))) if b == "bls" && jump == "b" => to,
            _ => continue,
        };
        let Some(default) = default.first().and_then(|o| address(o)) else { continue };
        let low = i.checked_sub(1).map(|p| &code[p]).filter(|(o, w)| matches!(o.as_str(), "sub" | "subs") && w.first() == operands.first());
        let low = low.and_then(|(_, w)| step(w)).unwrap_or(0);
        let Some(jump) = code[i..].iter().take(10).position(|(o, w)| o == "mov" && w.first().is_some_and(|r| r == "pc")) else { continue };
        let table = code[i..i + jump].iter().filter(|(o, _)| o == "ldr").find_map(|(_, w)| {
            let named = w.get(1)?;
            words.iter().find(|p| p.0 == *named).map(|p| p.1)
        });
        let Some(table) = table.filter(|_| (0..=255).contains(&span)) else { continue };
        let entries: Option<Vec<bool>> = (0..=span).map(|k| word(table + 4 * k).map(|e| e & !1 == default & !1)).collect();
        out.extend(entries.map(|e| (low, e)));
    }
    out
}

/// The children for a Thumb table: the default's values that no case names, written on `default:`, or as an empty arm at
/// the end of a switch without one (its table sends them past the switch).
fn thumb(source: &[char], clean: &[char], from: usize, to: usize, asm: &[char]) -> Vec<(Text, Text)> {
    let tables = thumb_tables(&asm.iter().collect::<String>());
    let mut out: Vec<(Text, Text)> = vec![];
    for (brace, close, inside) in super::switch_empty_case::switches(clean, from, to) {
        let labels: Vec<Option<i64>> = re(r"(?<![\w])case\b([^:;{}]*):")
            .find_all(&inside)
            .iter()
            .map(|m| address(&inside[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>()))
            .collect();
        let Some(named) = labels.into_iter().collect::<Option<Vec<i64>>>().filter(|n| !n.is_empty()) else { continue };
        let default = re(r"(?<![\w])default\s*:").search(&inside, 0).map(|m| brace + m[0].unwrap());
        let line_of = |at: usize| clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent_of = |at: usize| clean[line_of(at)..at].iter().take_while(|c| c.is_whitespace()).collect::<String>();
        let head = &clean[brace.saturating_sub(200)..brace];
        let counted_from = re(r"-\s*(\w+)\s*\)\s*\Z").search(head, 0).and_then(|m| address(&head[m[2]?..m[3]?].iter().collect::<String>()));
        for (low, entries) in &tables {
            // m2c writes the subtraction before the table's test into the `switch`, whose cases then count from zero
            let low = if counted_from == Some(*low) { &0 } else { low };
            let held = |v: i64| (*low..low + entries.len() as i64).contains(&v);
            // the switch is this table's when every case is one of its values that does not go to the default
            if named.iter().any(|&v| !held(v)) || named.iter().all(|&v| entries[(v - low) as usize]) {
                continue;
            }
            let missing: Vec<i64> = (*low..).zip(entries).filter(|(v, d)| **d && !named.contains(v)).map(|(v, _)| v).collect();
            let (at, labels) = match default {
                Some(at) => (at, missing.iter().map(|v| format!("case {v}:\n{}", indent_of(at))).collect::<String>()),
                None => {
                    let own_line = clean[line_of(close)..close].iter().all(|c| c.is_whitespace());
                    let indent = if own_line { indent_of(close) } else { " ".to_string() };
                    let end = if own_line { "\n" } else { " " };
                    let arm: String = missing.iter().map(|v| format!("{indent}case {v}:{end}")).collect();
                    let inner = if own_line { "    " } else { "" };
                    (if own_line { line_of(close) } else { close }, format!("{arm}{indent}{inner}break;{end}"))
                }
            };
            let mut child = source.to_vec();
            child.splice(at..at, labels.chars());
            let item = (cs(FAMILY), child);
            if !missing.is_empty() && !out.contains(&item) && out.len() < 6 {
                out.push(item);
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let add = re(r"\baddiu\s+(\$\w+)\s*,\s*\$\w+\s*,\s*-(0x[0-9A-Fa-f]+|\d+)\b");
    let test = re(r"\bsltiu\s+\$\w+\s*,\s*(\$\w+)\s*,\s*(0x[0-9A-Fa-f]+|\d+)\b");
    let number = |t: &str| t.strip_prefix("0x").map_or_else(|| t.parse::<i64>().ok(), |h| i64::from_str_radix(h, 16).ok());
    let at = |line: &[char], m: &[Option<usize>], i: usize| line[m[2 * i].unwrap()..m[2 * i + 1].unwrap()].iter().collect::<String>();
    let mut ranges: Vec<(i64, i64)> = vec![];
    // register -> the minimum its last `addiu` took off
    let mut biased: Vec<(String, i64)> = vec![];
    for line in asm.split(|&c| c == '\n') {
        if let Some(m) = add.search(line, 0) {
            if let Some(min) = number(&at(line, &m, 2)) {
                let register = at(line, &m, 1);
                biased.retain(|b| b.0 != register);
                biased.push((register, min));
            }
        }
        if let Some(m) = test.search(line, 0) {
            let register = at(line, &m, 1);
            let min = biased.iter().find(|b| b.0 == register).map(|b| b.1);
            if let (Some(min), Some(count)) = (min, number(&at(line, &m, 2))) {
                if count <= 64 {
                    ranges.push((min, min + count - 1));
                }
            }
        }
    }
    let end = part.end.min(part.clean.len());
    if ranges.is_empty() {
        return thumb(source, &part.clean, part.opening, end, asm);
    }
    let body = &part.clean[part.opening..end];
    let mut out: Vec<(Text, Text)> = vec![];
    // a run of case labels ending in `default:`
    let run = re_m(r"^([ \t]*)((?:case\s+\d+\s*:\s*)+)default\s*:");
    for hit in run.find_all(body) {
        let indent: String = body[hit[2].unwrap()..hit[3].unwrap()].iter().collect();
        let labels: String = body[hit[4].unwrap()..hit[5].unwrap()].iter().collect();
        // the switch around the run
        let mut depth = 0;
        let Some(open) = (0..hit[0].unwrap()).rev().find(|&i| match body[i] {
            '}' => {
                depth += 1;
                false
            }
            '{' if depth == 0 => true,
            '{' => {
                depth -= 1;
                false
            }
            _ => false,
        }) else { continue };
        let Some(close) = super::pattern_repairs::close(body, open, '{', '}') else { continue };
        let all: Vec<i64> = re(r"\bcase\s+(\d+)\s*:")
            .find_all(&body[open..close])
            .iter()
            .filter_map(|m| body[open..close][m[2].unwrap()..m[3].unwrap()].iter().collect::<String>().parse().ok())
            .collect();
        let held: Vec<i64> = labels.split("case").filter_map(|w| w.trim().trim_end_matches(':').trim().parse().ok()).collect();
        for &(min, max) in &ranges {
            let others: Vec<i64> = all.iter().copied().filter(|v| !held.contains(v)).collect();
            if others.is_empty() || others.iter().any(|&v| v < min || v > max) {
                continue;
            }
            let wanted: Vec<i64> = (min..=max).filter(|v| !others.contains(v)).collect();
            if wanted == held {
                continue;
            }
            let mut written = String::new();
            for v in wanted {
                written.push_str(&format!("{indent}case {v}:\n"));
            }
            written.push_str(&format!("{indent}default:"));
            let mut child = source.to_vec();
            child.splice(part.opening + hit[0].unwrap()..part.opening + hit[1].unwrap(), written.chars());
            let item = (cs(FAMILY), child);
            if !out.contains(&item) && out.len() < 6 {
                out.push(item);
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "jump_table_default_labels.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_span_the_table() {
        let asm = cs("addiu $t6, $a3, -1\nsltiu $at, $t6, 6\n");
        let src = "void f(s32 x) {\n    switch (x) {\n    case 1:\n    case 2:\n    case 4:\n    case 6:\n        g();\n        break;\n    case 0:\n    default:\n        h();\n    }\n}\n";
        let out = variants(&cs(src), &cs("f"), &asm);
        assert!(out[0].1.iter().collect::<String>().contains("    case 3:\n    case 5:\n    default:"));
    }

    const THUMB: &str = "\tldrb r0, [r0, #0x00]\n\tsubs r0, #0x01\n\tcmp r0, #0x05\n\tbls _08000010\n\tb _08000040\n_08000010:\n\tlsls r0, r0, #0x02\n\tldr r1, _08000018 @ =0x0800001C\n\tadds r0, r0, r1\n\tldr r0, [r0, #0x00]\n\tmov pc, r0\n_08000014: .4byte 0x03000000\n_08000018: .4byte 0x0800001C\n\t.byte 0x40, 0x00, 0x00, 0x08, 0x34, 0x00, 0x00, 0x08\n\t.4byte _08000038\n\t.4byte 0x08000040, 0x08000034\n\t.4byte _08000040\n_08000034:\n\tmovs r0, #1\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_thumb_tables_default_entries_are_labelled() {
        let src = "void f(s32 x) {\n    switch (x) {\n    case 2:\n    case 0x5:\n        g();\n        break;\n    case 3:\n        i();\n        break;\n    default:\n        h();\n    }\n}\n";
        let want = src.replace("    default:", "    case 1:\n    case 4:\n    case 6:\n    default:");
        assert_eq!(run(src, THUMB), vec![want.clone()]);
        assert_eq!(run(src, &THUMB.replace("\tbls _08000010\n\tb _08000040\n", "\tbhi _08000040\n")), vec![want.clone()]);
        // nothing missing, a case the table has no entry for, a named case, or a table that is not there
        assert!(run(&want, THUMB).is_empty());
        assert!(run(&src.replace("case 3:", "case 9:"), THUMB).is_empty());
        assert!(run(&src.replace("case 3:", "case THREE:"), THUMB).is_empty());
        assert!(run(src, &THUMB.replace("\t.4byte _08000040\n", "")).is_empty());
    }

    #[test]
    fn a_thumb_switch_without_a_default_gets_an_empty_arm() {
        let src = "void f(s32 x) {\n    switch (x) {\n    case 2:\n    case 5:\n        g();\n        break;\n    case 3:\n        i();\n        break;\n    }\n    h();\n}\n";
        let want = src.replace("    }\n    h();", "    case 1:\n    case 4:\n    case 6:\n        break;\n    }\n    h();");
        assert_eq!(run(src, THUMB), vec![want.clone()]);
        assert!(run(&want, THUMB).is_empty());
        assert_eq!(
            run("void f(s32 x) { switch (x) { case 2: case 5: g(); break; case 3: i(); } h(); }\n", THUMB),
            vec!["void f(s32 x) { switch (x) { case 2: case 5: g(); break; case 3: i();  case 1:  case 4:  case 6:  break; } h(); }\n".to_string()]
        );
        // a value the table sends to an arm of its own is not an empty case
        assert!(run(&src.replace("    case 3:\n        i();\n        break;\n", ""), THUMB).iter().all(|s| !s.contains("case 3:")));
    }

    #[test]
    fn a_switch_that_subtracts_the_tables_first_value_counts_from_zero() {
        let src = "void f(s32 x) {\n    switch (x - 0x1) {\n    case 1:\n    case 4:\n        g();\n        break;\n    case 2:\n        i();\n        break;\n    default:\n        h();\n    }\n}\n";
        let want = src.replace("    default:", "    case 0:\n    case 3:\n    case 5:\n    default:");
        assert_eq!(run(src, THUMB), vec![want]);
        // another number, or a name, taken off is not the table's: the cases count from its first value
        for other in ["x - 2", "x - y"] {
            let source = src.replace("x - 0x1", other);
            assert_eq!(run(&source, THUMB), vec![source.replace("    default:", "    case 6:\n    default:")]);
        }
    }
}
