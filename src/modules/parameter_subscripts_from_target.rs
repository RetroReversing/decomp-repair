//! Rust-only repair: the constant subscripts of a pointer parameter renumbered from the offsets the target loads off
//! that parameter's register. For C taken from a sibling function that reads the same table in another order (a
//! matrix product and the product by the transpose), where every instruction is right but the offsets.
//!
//! Two families, both of which change which elements the function reads, so only the target's code can ask for them:
//!
//! * `measured_parameter_subscript_order` reads the judge's rows. A row whose two sides are the same kind of load
//!   off the same argument register (`$a0`-`$a3`), at different offsets, says which element the target
//!   reads where the candidate reads another: `lwc1 $f30, 0x18($a2)` beside `lwc1 $f30, 8($a2)` is `m[2]` that should
//!   be `m[6]`. When those pairs, with the loads that already agree, are one exchange of the offsets among
//!   themselves, and the parameter is only ever read at constant subscripts, each subscript is written as its pair.
//!   One child.
//! * `parameter_cursor_stride_from_target` reads the target's listing. A parameter the source steps once by a
//!   constant (`p += 3;`) and otherwise reads at constant subscripts (`p[0]`, `p[1]`, `p[2]`), where the target steps
//!   its register once by another amount (`addiu $a1, $a1, 4`) and loads the same number of offsets off it
//!   (`0($a1)`, `0xC($a1)`, `0x18($a1)`): the subscripts become the target's offsets in order and the step the
//!   target's (`p[0]`, `p[3]`, `p[6]`, `p += 1;`). One child.
//!
//! Measured on a 3x3 product by a transposed matrix (KMC GCC 2.7.2 `-O2 -g`) whose C was its plain sibling's: 1975 as
//! taken, 1500 with the first family's child, 1830 with the second's, 1355 with both, and `increment_ref_split` twice
//! then reaches 0.
//!
//! No JSON rule: the first needs the judge's rows, which no rule reads, and both compute the new subscripts from
//! offsets in the target's code by the parameter's element size.

use super::integer_repair_support::{edit, view};
use super::wave6m_util::decode_rows;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "parameter_subscripts_from_target",
    families: &["measured_parameter_subscript_order", "parameter_cursor_stride_from_target"],
    needs: &["source", "name", "rows", "asm"],
    order: 131,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const ORDER: &str = "measured_parameter_subscript_order";
const STRIDE: &str = "parameter_cursor_stride_from_target";
const LOADS: [&str; 8] = ["lw", "lwc1", "lh", "lhu", "lb", "lbu", "ldc1", "ld"];
const STORES: [&str; 6] = ["sw", "swc1", "sh", "sb", "sdc1", "sd"];

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn number(text: &str) -> Option<i64> {
    let t = text.trim();
    let (negative, t) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t),
    };
    let value = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => t.trim_end_matches(['u', 'U']).parse::<i64>().ok()?,
    };
    Some(if negative { -value } else { value })
}

/// One instruction as `(mnemonic, operands)`, a listing's `/* ... */` and `#` comment left out.
fn instruction(line: &str) -> Option<(String, Vec<String>)> {
    let line = match (line.find("/*"), line.find("*/")) {
        (Some(a), Some(b)) if a < b => format!("{}{}", &line[..a], &line[b + 2..]),
        _ => line.to_string(),
    };
    let line = line.split('#').next().unwrap_or("").trim().to_string();
    let (op, rest) = line.split_once(char::is_whitespace)?;
    Some((op.to_string(), rest.split(',').map(|a| a.trim().to_string()).collect()))
}

/// `OFF($aN)` as `(N, OFF)`; a bare `($aN)` is offset 0.
fn argument_memory(operand: &str) -> Option<(usize, i64)> {
    let open = operand.find('(')?;
    let register = operand[open + 1..].strip_suffix(')')?;
    let index = match register {
        "$a0" => 0,
        "$a1" => 1,
        "$a2" => 2,
        "$a3" => 3,
        _ => return None,
    };
    let offset = if operand[..open].trim().is_empty() { 0 } else { number(&operand[..open])? };
    Some((index, offset))
}

/// A load off an argument register: `(mnemonic, destination, argument index, offset)`.
fn argument_load(line: &str) -> Option<(String, String, usize, i64)> {
    let (op, args) = instruction(line)?;
    if !LOADS.contains(&op.as_str()) || args.len() != 2 {
        return None;
    }
    let (index, offset) = argument_memory(&args[1])?;
    Some((op, args[0].clone(), index, offset))
}

struct Parameter {
    name: String,
    /// The bytes of what it points at.
    size: i64,
}

/// The function's first four parameters; `None` for one that is no pointer to a plain number.
fn parameters(clean: &[char], opening: usize) -> Vec<Option<Parameter>> {
    let head: String = clean[..opening].iter().collect();
    let Some(close) = head.rfind(')') else { return vec![] };
    let Some(open) = head[..close].rfind('(') else { return vec![] };
    let list = &head[open + 1..close];
    if list.contains('(') {
        return vec![];
    }
    list.split(',')
        .take(4)
        .map(|piece| {
            let piece = piece.trim();
            let stars = piece.matches('*').count() + piece.matches("[]").count();
            let piece = piece.replace("[]", "");
            let words: Vec<&str> = piece.split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty()).collect();
            let (last, types) = words.split_last()?;
            let size = types.iter().filter_map(|w| match *w {
                "f32" | "s32" | "u32" | "float" | "int" | "long" => Some(4),
                "s16" | "u16" | "short" => Some(2),
                "s8" | "u8" | "char" => Some(1),
                "f64" | "double" | "s64" | "u64" => Some(8),
                "const" | "unsigned" | "signed" | "volatile" => None,
                _ => Some(0),
            }).collect::<Vec<i64>>();
            if stars != 1 || size.len() != 1 || size[0] == 0 || !last.chars().all(word_char) {
                return None;
            }
            Some(Parameter { name: last.to_string(), size: size[0] })
        })
        .collect()
}

/// Every mention of `name` in `clean[lo..hi]`: `(start, end, Some(subscript))` for `name[K]` (the span is the `K`),
/// `(start, end, None)` for any other mention (the span is the name).
fn mentions(clean: &[char], lo: usize, hi: usize, name: &str) -> Vec<(usize, usize, Option<i64>)> {
    let needle: Vec<char> = name.chars().collect();
    let mut out = vec![];
    let mut k = lo;
    while k + needle.len() <= hi {
        let here = clean[k..k + needle.len()] == needle[..] && (k == 0 || !(word_char(clean[k - 1]) || clean[k - 1] == '.' || (clean[k - 1] == '>' && k > 1 && clean[k - 2] == '-'))) && !clean.get(k + needle.len()).is_some_and(|c| word_char(*c));
        if !here {
            k += 1;
            continue;
        }
        let end = k + needle.len();
        let mut j = end;
        while j < hi && clean[j] == ' ' {
            j += 1;
        }
        let mut found = None;
        if j < hi && clean[j] == '[' {
            if let Some(close) = clean[j..hi].iter().position(|&c| c == ']') {
                let inner: String = clean[j + 1..j + close].iter().collect();
                if let Some(v) = number(&inner) {
                    found = Some((j + 1, j + close, v));
                }
            }
        }
        match found {
            Some((a, b, v)) => out.push((a, b, Some(v))),
            None => out.push((k, end, None)),
        }
        k = end;
    }
    out
}

fn written(value: i64) -> Text {
    cs(&if value > 9 { format!("0x{value:X}") } else { value.to_string() })
}

/// The exchange of offsets the rows show for each argument register: candidate offset -> target offset.
fn measured(rows: &[Row]) -> BTreeMap<usize, BTreeMap<i64, i64>> {
    let mut maps: BTreeMap<usize, BTreeMap<i64, i64>> = BTreeMap::new();
    let mut broken: Vec<usize> = vec![];
    for (_, target, ours) in rows {
        let (target, ours): (String, String) = (target.iter().collect(), ours.iter().collect());
        let (t, o) = (argument_load(&target), argument_load(&ours));
        match (t, o) {
            (Some(t), Some(o)) if t.2 != o.2 || t.0 != o.0 => {
                broken.push(t.2);
                broken.push(o.2);
            }
            (Some(t), Some(o)) => {
                let map = maps.entry(t.2).or_default();
                if map.insert(o.3, t.3).is_some_and(|old| old != t.3) {
                    broken.push(t.2);
                }
            }
            (Some(t), _) => broken.push(t.2),
            (_, Some(o)) => broken.push(o.2),
            _ => {}
        }
    }
    maps.retain(|index, map| {
        let mut targets: Vec<i64> = map.values().copied().collect();
        targets.sort();
        let sources: Vec<i64> = map.keys().copied().collect();
        !broken.contains(index) && targets == sources && map.iter().filter(|(o, t)| o != t).count() >= 2
    });
    maps
}

fn reordered(source: &[char], clean: &[char], lo: usize, hi: usize, params: &[Option<Parameter>], rows: &[Row]) -> Vec<(Text, Text)> {
    let mut out = vec![];
    for (index, map) in measured(rows) {
        let Some(Some(p)) = params.get(index) else { continue };
        let uses = mentions(clean, lo, hi, &p.name);
        if uses.is_empty() || uses.iter().any(|u| u.2.is_none()) {
            continue;
        }
        let mut edits = vec![];
        for (a, b, k) in &uses {
            let Some(&target) = map.get(&(k.unwrap() * p.size)) else { continue };
            if target % p.size != 0 {
                edits.clear();
                break;
            }
            if target != k.unwrap() * p.size {
                edits.push((*a, *b, written(target / p.size)));
            }
        }
        if !edits.is_empty() {
            out.push((cs(ORDER), edit(source, &edits)));
        }
    }
    out
}

/// For each argument register the target steps once and otherwise only loads or stores through: `(step, offsets)`.
fn target_cursors(asm: &str) -> BTreeMap<usize, (i64, Vec<i64>)> {
    let names = ["$a0", "$a1", "$a2", "$a3"];
    let mut steps: BTreeMap<usize, Vec<i64>> = BTreeMap::new();
    let mut offsets: BTreeMap<usize, Vec<i64>> = BTreeMap::new();
    let mut other: Vec<usize> = vec![];
    for line in asm.lines() {
        let Some((op, args)) = instruction(line) else { continue };
        for (index, register) in names.iter().enumerate() {
            if !args.iter().any(|a| a.contains(register)) {
                continue;
            }
            if op == "addiu" && args.len() == 3 && args[0] == *register && args[1] == *register {
                match number(&args[2]) {
                    Some(v) => steps.entry(index).or_default().push(v),
                    None => other.push(index),
                }
            } else if (LOADS.contains(&op.as_str()) || STORES.contains(&op.as_str())) && args.len() == 2 && args[0] != *register {
                match argument_memory(&args[1]) {
                    Some((i, offset)) if i == index => {
                        let list = offsets.entry(index).or_default();
                        if !list.contains(&offset) {
                            list.push(offset);
                        }
                    }
                    _ => other.push(index),
                }
            } else {
                other.push(index);
            }
        }
    }
    let mut out = BTreeMap::new();
    for (index, step) in steps {
        if step.len() == 1 && !other.contains(&index) {
            let mut list = offsets.remove(&index).unwrap_or_default();
            list.sort();
            out.insert(index, (step[0], list));
        }
    }
    out
}

fn restepped(source: &[char], clean: &[char], lo: usize, hi: usize, params: &[Option<Parameter>], asm: &str) -> Vec<(Text, Text)> {
    let mut out = vec![];
    for (index, (step, offsets)) in target_cursors(asm) {
        let Some(Some(p)) = params.get(index) else { continue };
        let uses = mentions(clean, lo, hi, &p.name);
        let bare: Vec<&(usize, usize, Option<i64>)> = uses.iter().filter(|u| u.2.is_none()).collect();
        if bare.len() != 1 || offsets.len() < 2 || step <= 0 || step % p.size != 0 || offsets.iter().any(|o| o % p.size != 0) {
            continue;
        }
        // the one bare mention is the step: `p += N;`, `p++;` or `p += 1;` as a statement of its own
        let (a, b, _) = *bare[0];
        let before: String = clean[lo..a].iter().rev().take_while(|c| **c != ';' && **c != '{' && **c != '}').collect();
        let end = clean[b..hi].iter().position(|&c| c == ';').map_or(hi, |q| b + q);
        let tail: String = clean[b..end].iter().collect();
        if !before.trim().is_empty() {
            continue;
        }
        let old = match tail.trim() {
            "++" => 1,
            t => match t.strip_prefix("+=").and_then(number) {
                Some(v) if v > 0 => v,
                _ => continue,
            },
        };
        let mut subscripts: Vec<i64> = uses.iter().filter_map(|u| u.2).collect();
        subscripts.sort();
        subscripts.dedup();
        let wanted: Vec<i64> = offsets.iter().map(|o| o / p.size).collect();
        if subscripts.len() != wanted.len() || (subscripts == wanted && old == step / p.size) {
            continue;
        }
        let mut edits = vec![(b, end, cs(&format!(" += {}", String::from_iter(written(step / p.size)))))];
        for (s, e, k) in &uses {
            let Some(k) = k else { continue };
            let new = wanted[subscripts.iter().position(|x| x == k).unwrap()];
            if new != *k {
                edits.push((*s, *e, written(new)));
            }
        }
        out.push((cs(STRIDE), edit(source, &edits)));
    }
    out
}

pub fn variants(source: &[char], name: &[char], rows: &[Row], asm: &[char]) -> Vec<(Text, Text)> {
    if rows.is_empty() && asm.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let params = parameters(&part.clean, part.opening);
    if params.iter().all(Option::is_none) {
        return vec![];
    }
    let mut out = reordered(source, &part.clean, lo, hi, &params, rows);
    out.extend(restepped(source, &part.clean, lo, hi, &params, &String::from_iter(asm)));
    out.retain(|(_, child)| child != source);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "parameter_subscripts_from_target.variants" => {
            let rows = if a.len() > 2 { decode_rows(a[2]) } else { vec![] };
            let asm = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &rows, &asm), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(f32 *out, f32 *in, const f32 *m) {\n    f32 a = m[0];\n    f32 b = m[1];\n    f32 c = m[2];\n    f32 d = m[3];\n    u32 i;\n\n    for (i = 0; i < 2; i++) {\n        out[i] = in[0] * a + in[1] * b;\n        out[i + 2] = in[0] * c + in[1] * d;\n        in += 2;\n    }\n}\n";

    fn row(kind: &str, target: &str, ours: &str) -> Row {
        (cs(kind), cs(target), cs(ours))
    }

    fn kids(source: &str, rows: &[Row], asm: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f"), rows, &cs(asm)).into_iter().map(|(f, t)| (f.into_iter().collect(), t.into_iter().collect())).collect()
    }

    fn rows() -> Vec<Row> {
        vec![
            row(" ", "lwc1 $f4, ($a2)", "lwc1 $f4, ($a2)"),
            row("i", "lwc1 $f6, 8($a2)", "lwc1 $f6, 4($a2)"),
            row("i", "lwc1 $f8, 4($a2)", "lwc1 $f8, 8($a2)"),
            row("r", "lwc1 $f10, 0xc($a2)", "lwc1 $f12, 0xc($a2)"),
        ]
    }

    #[test]
    fn subscripts_follow_the_offsets_the_rows_pair() {
        let k = kids(SOURCE, &rows(), "");
        assert_eq!(k.len(), 1, "{k:?}");
        assert_eq!(k[0].0, ORDER);
        assert_eq!(k[0].1, SOURCE.replace("b = m[1]", "b = m[2]").replace("c = m[2]", "c = m[1]"));
    }

    #[test]
    fn rows_that_are_no_exchange_are_left_alone() {
        // one pair only; two loads the target reads at one offset; a row with a load on one side only; another base
        assert!(kids(SOURCE, &rows()[..2], "").is_empty());
        let mut twice = rows();
        twice[2] = row("i", "lwc1 $f8, 8($a2)", "lwc1 $f8, 8($a2)");
        assert!(kids(SOURCE, &twice, "").is_empty());
        let mut lone = rows();
        lone.push(row("i", "lwc1 $f8, 4($a2)", "addiu $v0, $a2, 4"));
        assert!(kids(SOURCE, &lone, "").is_empty());
        let other: Vec<Row> = rows().into_iter().map(|(k, t, o)| (k, cs(&String::from_iter(t).replace("$a2", "$v1")), cs(&String::from_iter(o).replace("$a2", "$v1")))).collect();
        assert!(kids(SOURCE, &other, "").is_empty());
        // the parameter is used other than at constant subscripts, or is no pointer to a number
        assert!(kids(&SOURCE.replace("f32 a = m[0];", "f32 a = *m;"), &rows(), "").is_empty());
        assert!(kids(&SOURCE.replace("const f32 *m", "Mat *m"), &rows(), "").is_empty());
    }

    #[test]
    fn a_stepped_parameter_takes_the_targets_offsets_and_step() {
        let asm = "lwc1 $f0, 0x0($a1)\nlwc1 $f2, 0x8($a1)\naddiu $a1, $a1, 0x4\nswc1 $f0, 0x0($v1)\njr $ra\n";
        let k = kids(SOURCE, &[], asm);
        assert_eq!(k.len(), 1, "{k:?}");
        assert_eq!(k[0].0, STRIDE);
        assert_eq!(k[0].1, SOURCE.replace("in[1]", "in[2]").replace("in += 2;", "in += 1;"));
        // a listing's spelling
        let listing = "/* 0 0 0 */  lwc1       $fv0, 0x0($a1)\n/* 0 0 0 */  lwc1       $fv1, 0x8($a1)\n/* 0 0 0 */  addiu      $a1, $a1, 0x4\n";
        assert_eq!(kids(SOURCE, &[], listing).len(), 1);
    }

    #[test]
    fn a_cursor_the_target_agrees_with_or_uses_otherwise_is_left_alone() {
        // the same offsets and step; another count of offsets; the register also copied; stepped twice
        assert!(kids(SOURCE, &[], "lwc1 $f0, 0x0($a1)\nlwc1 $f2, 0x4($a1)\naddiu $a1, $a1, 0x8\n").is_empty());
        assert!(kids(SOURCE, &[], "lwc1 $f0, 0x0($a1)\nlwc1 $f2, 0x8($a1)\nlwc1 $f4, 0x10($a1)\naddiu $a1, $a1, 0x4\n").is_empty());
        assert!(kids(SOURCE, &[], "move $v1, $a1\nlwc1 $f0, 0x0($a1)\nlwc1 $f2, 0x8($a1)\naddiu $a1, $a1, 0x4\n").is_empty());
        assert!(kids(SOURCE, &[], "lwc1 $f0, 0x0($a1)\nlwc1 $f2, 0x8($a1)\naddiu $a1, $a1, 0x4\naddiu $a1, $a1, 0x4\n").is_empty());
        // the source never steps the parameter
        assert!(kids(&SOURCE.replace("        in += 2;\n", ""), &[], "lwc1 $f0, 0x0($a1)\nlwc1 $f2, 0x8($a1)\naddiu $a1, $a1, 0x4\n").is_empty());
    }
}
