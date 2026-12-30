//! Rust-only repair: the case a sparse `switch` answers with its default arm, read from the target's compare tree.
//!
//! GCC writes a `switch` with few, far-apart labels as a tree of compares, and a label that shares the default's arm
//! still takes part in choosing the tree's pivots. m2c drops such a label (its arm is the default's), so the tree the C
//! builds tests other values in another order. The target shows the value: `li rK, V; beq rS, rK, L` where `L` is also
//! where the tree jumps unconditionally when nothing matched, and `V` is no case of the C.
//!
//! `case V:` is written before `default:`. `V` reaches the default arm either way, so no program changes meaning; the
//! listing only says which of all the values is worth a compile. Case: an N64 pickup handler (KMC gcc 2.7.2 -O2) whose
//! `case 0x62:` was lost, 1010 -> 150.
use super::csource::blank;
use super::integer_repair_support::view;
use super::jump_table_missing_cases::{labels, switches};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeSet, HashMap};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_compared_default_case",
    families: &["switch_compared_default_case"],
    needs: &["source", "name", "asm"],
    order: 181,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "switch_compared_default_case";
/// Values offered alone after the child that names them all.
const MAX_SINGLE: usize = 4;

/// One instruction of the listing: its mnemonic and operands.
fn instruction(line: &str) -> Option<(&str, Vec<&str>)> {
    let code = line.rsplit("*/").next()?.trim();
    let mut parts = code.splitn(2, char::is_whitespace);
    let op = parts.next()?;
    if op.is_empty() || op.ends_with(':') || op.starts_with('.') || op == "glabel" {
        return None;
    }
    Some((op, parts.next().unwrap_or("").split(',').map(str::trim).filter(|a| !a.is_empty()).collect()))
}

fn number(text: &str) -> Option<i64> {
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text),
    };
    let value = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => digits.parse().ok()?,
    };
    Some(sign * value)
}

/// (value, where a matching `beq` goes) for every compare with a loaded constant, and every unconditional destination.
fn compares(asm: &str) -> (Vec<(i64, &str)>, BTreeSet<&str>) {
    let mut loaded: HashMap<&str, i64> = HashMap::new();
    let mut found = vec![];
    let mut jumped = BTreeSet::new();
    // A branch reads its registers before the instruction in its delay slot writes them.
    for (op, args) in asm.lines().filter_map(instruction) {
        match (op, args.as_slice()) {
            ("beq" | "beql", [a, b, to]) => {
                if let Some(&value) = loaded.get(b).or_else(|| loaded.get(a)) {
                    found.push((value, *to));
                }
            }
            ("j" | "b", [to]) => {
                jumped.insert(*to);
            }
            ("li", [r, v]) | ("addiu" | "ori", [r, "$zero", v]) => match number(v) {
                Some(value) => {
                    loaded.insert(r, value);
                }
                None => {
                    loaded.remove(r);
                }
            },
            ("sw" | "sh" | "sb" | "swc1" | "bne" | "bnel" | "beqz" | "bnez" | "jal" | "jalr" | "jr", _) => {}
            (_, [r, ..]) => {
                loaded.remove(r);
            }
            _ => {}
        }
    }
    (found, jumped)
}

/// The offset of the switch's own `default` word.
fn default_at(clean: &[char], open: usize, close: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in open..close {
        match clean[i] {
            '{' => depth += 1,
            '}' => depth -= 1,
            'd' if depth == 1
                && clean[i..close].starts_with(&['d', 'e', 'f', 'a', 'u', 'l', 't'])
                && !(clean[i - 1].is_ascii_alphanumeric() || clean[i - 1] == '_')
                && clean[i + 7..close].iter().find(|c| !c.is_whitespace()) == Some(&':') =>
            {
                return Some(i);
            }
            _ => {}
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char], asm: &str) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let (found, jumped) = compares(asm);
    let clean = blank(source);
    let mut out = vec![];
    for (open, close) in switches(&clean, part.opening + 1, part.end.saturating_sub(1)) {
        let (Some(have), Some(at)) = (labels(&clean, open, close), default_at(&clean, open, close)) else {
            continue;
        };
        // The tree compares this switch's own labels: two of them say the listing's constants are this switch's.
        if found.iter().filter(|(v, _)| have.contains_key(v)).map(|(v, _)| v).collect::<BTreeSet<_>>().len() < 2 {
            continue;
        }
        let (low, high) = match (have.keys().next(), have.keys().next_back()) {
            (Some(&low), Some(&high)) => (low, high),
            _ => continue,
        };
        let missing: BTreeSet<i64> = found
            .iter()
            .filter(|(v, to)| !have.contains_key(v) && (low..=high).contains(v) && jumped.contains(to))
            .map(|&(v, _)| v)
            .collect();
        let child = |values: &[i64]| -> (Vec<char>, Vec<char>) {
            let text: String = values.iter().map(|v| if (-10..10).contains(v) { format!("case {v}: ") } else if *v < 0 { format!("case -{:#x}: ", -v) } else { format!("case {v:#x}: ") }).collect();
            let mut child = source[..at].to_vec();
            child.extend(text.chars());
            child.extend_from_slice(&source[at..]);
            (cs(FAMILY), child)
        };
        let values: Vec<i64> = missing.into_iter().collect();
        if values.is_empty() {
            continue;
        }
        out.push(child(&values));
        if values.len() > 1 {
            out.extend(values.iter().take(MAX_SINGLE).map(|&v| child(&[v])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_compared_default_case.variants" => {
            let asm: String = if a.len() > 2 { text(a[2]).iter().collect() } else { String::new() };
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "
        addiu $v0, $zero, 0x12
        beq $a0, $v0, .L1
        addiu $v0, $zero, 0x40
        beq $a0, $v0, .Ldefault
        nop
        addiu $v0, $zero, 0x63
        beq $a0, $v0, .L2
        nop
        j .Ldefault
        nop";

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&source.chars().collect::<Vec<_>>(), &cs("f"), asm).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn a_value_compared_and_sent_to_the_default_is_named() {
        let source = "void f(int x) {\n    switch (x) {\n    case 0x12:\n        a();\n        break;\n    case 0x63:\n        b();\n        break;\n    default:\n        c();\n    }\n}\n";
        assert_eq!(run(source, ASM), [source.replace("default:", "case 0x40: default:")]);
    }

    #[test]
    fn no_child_without_the_evidence() {
        let source = "void f(int x) {\n    switch (x) {\n    case 0x12:\n        a();\n        break;\n    case 0x63:\n        b();\n        break;\n    default:\n        c();\n    }\n}\n";
        // The same compare going somewhere the tree never jumps to is a case of its own.
        assert!(run(source, &ASM.replace("beq $a0, $v0, .Ldefault", "beq $a0, $v0, .L3")).is_empty());
        assert!(run(source, "").is_empty());
        // Another switch's compares.
        assert!(run(&source.replace("0x12", "0x13").replace("0x63", "0x62"), ASM).is_empty());
        assert!(run(&source.replace("default:", "case 0x40:"), ASM).is_empty());
    }
}
