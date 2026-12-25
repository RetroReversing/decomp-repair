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
//! a 102-instruction tile lookup (agbcc -mthumb-interwork -O2), 7795 -> 3085. So has one that names the difference
//! first (`t = key - 0x21; switch (t)`).
//!
//! `jump_table_join_cases`: a value the table sends neither to the default nor where any named case goes. m2c leaves out
//! a case with no code of its own (`case 20: break;`, its entry is the code after the switch), and with four labels left
//! GCC writes compares and no table, so every row behind it moves: a 358-instruction GBA text editor (GCC 3.0 -O2),
//! 16480 -> 9345. Written as an empty case, and as a `goto` to each label outside the switch its arms already leave for.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "jump_table_default_labels",
    families: &["jump_table_default_labels", "jump_table_join_cases"],
    needs: &["source", "name", "asm"],
    order: 176,
    lanes: &["draft", "beam", "local"],
    archs: &["mips", "arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "jump_table_default_labels";
const JOIN: &str = "jump_table_join_cases";
/// The labels an arm leaves for that a lost case is sent to, at most.
const MAX_JOINS: usize = 2;

/// A number, or the address a listing's label is named by (`_080019FC`).
fn address(word: &str) -> Option<i64> {
    let word = word.trim().trim_start_matches('=');
    match word.strip_prefix("0x").or_else(|| word.strip_prefix('_')) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => word.parse().ok(),
    }
}

/// The Thumb jump tables of a listing: the lowest case value, the default's address, each entry's, and the places
/// branches go to: code an arm leaves for.
fn thumb_tables(asm: &str) -> (Vec<(i64, i64, Vec<i64>)>, Vec<i64>) {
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
        let entries: Option<Vec<i64>> = (0..=span).map(|k| word(table + 4 * k).map(|e| e & !1)).collect();
        out.extend(entries.map(|e| (low, default & !1, e)));
    }
    let left = code.iter().filter(|(o, _)| o.starts_with('b') && !matches!(o.as_str(), "bl" | "bx" | "blx" | "bic" | "bics")).filter_map(|(_, w)| w.first().and_then(|t| address(t))).collect();
    (out, left)
}

/// The children for a Thumb table: the default's values that no case names, written on `default:`, or as an empty arm at
/// the end of a switch without one (its table sends them past the switch).
fn thumb(source: &[char], clean: &[char], from: usize, to: usize, asm: &[char]) -> Vec<(Text, Text)> {
    let (tables, left_for) = thumb_tables(&asm.iter().collect::<String>());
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
        let counted_from = counted_from.or_else(|| {
            let m = re(r"switch\s*\(\s*([A-Za-z_]\w*)\s*\)\s*\Z").search(head, 0)?;
            let selector: String = head[m[2]?..m[3]?].iter().collect();
            // (its last write before the switch)
            let writes = re(&format!(r"(?<![\w.>])(?:{selector}\s*[-+*/%&|^]?=(?!=)|(?:\+\+|--){selector}\b|{selector}\s*(?:\+\+|--))([^;]*);"));
            let body = &clean[from..brace];
            let last = writes.find_all(body).pop()?;
            let written = &body[last[0]?..last[1]?];
            let taken = re(&format!(r"\A{selector}\s*=[^;]*-\s*(\w+)\s*\)*\s*;\Z")).search(written, 0)?;
            address(&written[taken[2]?..taken[3]?].iter().collect::<String>())
        });
        for (low, default_at, targets) in &tables {
            let entries: Vec<bool> = targets.iter().map(|t| t == default_at).collect();
            // m2c writes the subtraction before the table's test into the `switch`, whose cases then count from zero
            let low = if counted_from == Some(*low) { &0 } else { low };
            let held = |v: i64| (*low..low + entries.len() as i64).contains(&v);
            // the switch is this table's when every case is one of its values that does not go to the default
            if named.iter().any(|&v| !held(v)) || named.iter().all(|&v| entries[(v - low) as usize]) {
                continue;
            }
            if counted_from.map_or(true, |c| c == *low || *low == 0) {
                let lost = lost_values(&named, *low, &entries, targets, &left_for);
                joins(source, clean, (brace, close), &lost, &mut out);
            }
            let missing: Vec<i64> = (*low..).zip(&entries).filter(|(v, d)| **d && !named.contains(v)).map(|(v, _)| v).collect();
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
            if !missing.is_empty() && !out.contains(&item) && out.len() < 6 + MAX_JOINS + 1 {
                out.push(item);
            }
        }
    }
    out
}

/// The values whose entry is neither the default's nor a named case's, when they all go to one place that other code
/// leaves for too: the code behind the switch. An address only the table names is an arm with code of its own.
fn lost_values(named: &[i64], low: i64, defaults: &[bool], targets: &[i64], left_for: &[i64]) -> Vec<i64> {
    let taken: Vec<i64> = named.iter().map(|v| targets[(v - low) as usize]).collect();
    let lost: Vec<usize> = (0..targets.len()).filter(|&k| !defaults[k] && !taken.contains(&targets[k])).collect();
    let one_place = lost.iter().all(|&k| targets[k] == targets[lost[0]] && left_for.contains(&targets[k]));
    if one_place { lost.iter().map(|&k| low + k as i64).collect() } else { vec![] }
}

/// `lost` as an empty case at the switch's top: one that breaks, and one per label outside the switch that its arms
/// leave for.
fn joins(source: &[char], clean: &[char], (brace, close): (usize, usize), lost: &[i64], out: &mut Vec<(Text, Text)>) {
    if lost.is_empty() {
        return;
    }
    let mut leaves: Vec<String> = vec![];
    for m in re(r"\bgoto\s+(\w+)\s*;").find_all(&clean[brace..close]) {
        let label: String = clean[brace + m[2].unwrap()..brace + m[3].unwrap()].iter().collect();
        let inside = re(&format!(r"(?<!\w){label}\s*:")).search(&clean[brace..close], 0).is_some();
        if !inside && !leaves.contains(&label) {
            leaves.push(label);
        }
    }
    let line = clean[..brace].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let own_line = clean[brace + 1..close].iter().find(|c| !matches!(c, ' ' | '\t')) == Some(&'\n');
    let indent: String = clean[line..brace].iter().take_while(|c| c.is_whitespace()).collect();
    let before = if own_line { format!("\n{indent}") } else { " ".to_string() };
    let labels: String = lost.iter().map(|v| format!("{before}case {v}:")).collect();
    let ways = std::iter::once("break;".to_string()).chain(leaves.iter().take(MAX_JOINS).map(|l| format!("goto {l};")));
    for way in ways {
        let mut child = source.to_vec();
        child.splice(brace + 1..brace + 1, format!("{labels} {way}").chars());
        let item = (cs(JOIN), child);
        if !out.contains(&item) {
            out.push(item);
        }
    }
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
    fn a_value_no_arm_takes_is_an_empty_case() {
        // value 4's entry (0x38) is neither the default's nor one of the two arms'
        let asm = THUMB.replace(".byte 0x40, 0x00, 0x00, 0x08, 0x34", ".byte 0x30, 0x00, 0x00, 0x08, 0x34").replace(".4byte 0x08000040, 0x08000034", ".4byte 0x08000030, 0x08000034");
        let asm = format!("{asm}\tb _08000038\n");
        let src = "s32 f(s32 x) {\n    s32 t;\n    t = x - 1;\n    switch (t) {\n    case 1:\n    case 4:\n        g();\n        goto out;\n    case 0:\n    case 3:\n        i();\n        goto more;\n    default:\n    case 5:\n        goto out;\n    more:\n        j();\n    }\nout:\n    return 0;\n}\n";
        let got = run(src, &asm);
        assert_eq!(got, vec![src.replace("switch (t) {", "switch (t) {\n    case 2: break;"), src.replace("switch (t) {", "switch (t) {\n    case 2: goto out;")]);
        // a selector written again after the subtraction counts from the table's own first value
        assert!(run(&src.replace("t = x - 1;", "t = x - 1;\n    t = h(t);"), &asm).iter().all(|s| !s.contains("case 2:")));
        // an address only the table names is a lost arm with code of its own
        assert!(run(src, asm.trim_end_matches("\tb _08000038\n")).is_empty());
        // two addresses nobody takes are two lost arms, not one empty case
        assert!(run(&src.replace("    case 0:\n    case 3:\n        i();\n        goto more;\n", ""), &asm).iter().all(|s| !s.contains("case 2: break")));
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
