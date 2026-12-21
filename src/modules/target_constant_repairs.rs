//! target_constant_repairs.py: constants the target's instructions use in place of the ones in borrowed C.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, slice, span};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "target_constant";

/// `int(text, 0)` for `-?(0x[0-9a-fA-F]+|\d+)`. `Err`: Python raises (leading zero decimal, nonzero) or the value is beyond
/// 128 bits (the port leaves it to Python).
fn int0(t: &[char]) -> Result<i128, ()> {
    let (neg, t) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    let v = if t.len() > 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        py_int(&t[2..], 16).ok_or(())?
    } else {
        if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
            return Err(());
        }
        py_int(t, 10).ok_or(())?
    };
    Ok(if neg { -v } else { v })
}

/// `immediates(asm)`: the target's immediate operands in order. `None`: Python raises or the number is huge.
pub fn immediates(asm: &[char]) -> Option<Vec<i128>> {
    let r = re_m(r"\b(addiu|addi|ori|andi|xori|slti|sltiu|daddiu)\s+\$(\w+)\s*,\s*\$(\w+)\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))\s*$");
    let mut found = vec![];
    for m in finditer(&r, asm, 0, asm.len()) {
        let (a, b) = (group(asm, &m, 2), group(asm, &m, 3));
        if a == ['s', 'p'] || b == ['s', 'p'] {
            continue;
        }
        found.push(int0(group(asm, &m, 4)).ok()?);
    }
    Some(found)
}

/// The immediates of `immediates(asm)` that are the low half of an address or a wide constant: an `addiu`/`ori`/`daddiu`
/// whose source register was last written by a `lui`. Read in order, ignoring branches: a register a `lui` set and
/// nothing rewrote before the use.
fn low_halves(asm: &[char]) -> Vec<i128> {
    let instruction = re(r"^\s*(?:/\*[^*]*\*/)?\s*([a-z][a-z0-9.]*)\s+\$(\w+)\s*(?:,\s*\$(\w+)\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))\s*$)?");
    let mut high: Vec<Text> = vec![];
    let mut out = vec![];
    for line in asm.split(|&c| c == '\n') {
        let Some(m) = instruction.search(line, 0) else { continue };
        let op: String = group(line, &m, 1).iter().collect();
        let first = group(line, &m, 2).to_vec();
        if m[6].is_some() && matches!(op.as_str(), "addiu" | "ori" | "daddiu") && high.contains(&group(line, &m, 3).to_vec()) {
            if let Ok(v) = int0(group(line, &m, 4)) {
                out.push(v);
            }
        }
        // Stores, branches, jumps and moves to a coprocessor read their first register; anything else writes it.
        let reads_first = ["sb", "sh", "sw", "sd", "swl", "swr", "sdl", "sdr", "sc", "scd", "swc1", "sdc1", "mtc0", "mtc1", "dmtc1", "ctc1", "mthi", "mtlo", "jr", "j", "teq", "tne"]
            .contains(&op.as_str())
            || (op.starts_with('b') && op != "break");
        if op == "lui" {
            high.retain(|h| *h != first);
            high.push(first);
        } else if !reads_first {
            high.retain(|h| *h != first);
        }
    }
    out
}

/// A literal an immediate operand can hold: anything wider is built with `lui`, and its spelling in the C is an
/// address or a wide constant, never one of the target's immediates.
fn fits_immediate(v: i128) -> bool {
    (-0x8000..=0xFFFF).contains(&v)
}

fn dedup(v: impl Iterator<Item = i128>) -> Vec<i128> {
    let mut out: Vec<i128> = vec![];
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// `variants(source, name, asm)`. `None`: Python's `int(.., 0)` raises (`010`) or a number is beyond 128 bits.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let opening = slice(&clean, sp.0, sp.1).iter().position(|&c| c == '{').map(|p| p + sp.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let targets = immediates(asm)?;
    if targets.is_empty() {
        return Some(vec![]);
    }
    let literal = re(r"(?<![\w.])(?<![eE][-+])(0[xX][0-9a-fA-F]+|\d+)([uUlL]*)(?![\w.])");
    let literals = finditer(&literal, &clean, opening, end);
    let mut values = vec![];
    for m in &literals {
        values.push(int0(group(&clean, m, 1)).ok()?);
    }
    let have = |v: i128| targets.contains(&v) || targets.contains(&-v);
    // #d577: `(SndGlobals *)0x80040000` was rewritten `(SndGlobals *)0xF0`, the low half of another address the target
    // built with `lui`/`addiu`: a different program that scored better by chance. A wide literal is never swapped, and
    // the low half of a `lui` pair is not a constant the C forgot.
    let lows = low_halves(asm);
    let missing = dedup(values.iter().copied().filter(|&v| !have(v) && v > 1 && fits_immediate(v)));
    let extra = dedup(targets.iter().copied().filter(|t| !values.contains(t) && !values.contains(&-t) && *t > 1 && !lows.contains(t)));
    if missing.is_empty() || missing.len() != extra.len() || missing.len() > 8 {
        return Some(vec![]);
    }
    let mut sorted_missing = missing.clone();
    sorted_missing.sort();
    let mut sorted_extra = extra.clone();
    sorted_extra.sort();
    let mut result: Vec<(Text, Text)> = vec![];
    for pairs in [sorted_missing.iter().zip(sorted_extra.iter()).collect::<Vec<_>>(), missing.iter().zip(extra.iter()).collect::<Vec<_>>()] {
        let mut text = source.to_vec();
        for (m, value) in literals.iter().zip(values.iter()).rev() {
            let Some((_, new)) = pairs.iter().find(|(k, _)| **k == *value) else { continue };
            let digits = group(&clean, m, 1);
            let hex = digits.len() >= 2 && digits[0] == '0' && (digits[1] == 'x' || digits[1] == 'X');
            let mut written = cs(&if hex { format!("0x{:X}", **new) } else { format!("{}", **new) });
            written.extend_from_slice(group(&clean, m, 2));
            let (s, e) = span(m, 0);
            let mut t = text[..s].to_vec();
            t.extend(written);
            t.extend_from_slice(&text[e..]);
            text = t;
        }
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((cs(FAMILY), text));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "target_constant_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        "target_constant_repairs.immediates" => Some(match immediates(&text(a[0])) {
            Some(v) => list(&v, |x| x.to_string()),
            None => "ni".into(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm)).unwrap().into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_constant_the_target_uses_in_place_of_the_sources_is_swapped() {
        assert_eq!(run("void f(void) {\n    y = z * 60L + 1;\n}\n", "addi $v0, $v0, 0x3c\naddiu $v0, $v0, 13\n").len(), 0);
        assert_eq!(run("void f(void) {\n    y = z * 60L + 1;\n}\n", "addiu $v0, $v0, 13\n"), ["void f(void) {\n    y = z * 13L + 1;\n}\n"]);
    }

    #[test]
    fn an_address_literal_is_never_swapped_for_the_low_half_of_another() {
        // #d577: the base of a struct at 0x80040000 became 0xF0, the low half of a neighbouring array the target builds
        let source = "void f(void) {\n    g = (Snd *)0x80040000;\n    g->n = 2;\n    D_800400F0[i] = 2;\n}\n";
        let asm = "lui $a0, 0x8004\naddiu $a0, $a0, 0xF0\naddiu $v0, $zero, 2\nlui $a1, 0x8004\nsh $v1, 0x158($a1)\n";
        assert!(run(source, asm).is_empty());
        // nor a small constant for a low half: `lui; addiu` builds an address, not a constant the C forgot
        assert!(run("void f(void) {\n    y = z * 60;\n}\n", "lui $a0, 0x8004\naddiu $a0, $a0, 0xF0\n").is_empty());
        // a register the `lui` set and something rewrote is no longer a high half
        assert_eq!(run("void f(void) {\n    y = z * 60;\n}\n", "lui $a0, 0x8004\nlw $a0, 0($a1)\naddiu $a0, $a0, 0xF0\n"), ["void f(void) {\n    y = z * 240;\n}\n"]);
    }
}
