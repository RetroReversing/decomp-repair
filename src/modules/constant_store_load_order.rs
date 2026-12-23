//! Rust-only repair: runs of constant stores to globals, put in the order in which the target loads their constants.
//!
//! ```text
//! C = 0x80561000;                         A = 0x804CB000;      lui $a0; ori $a0      (A's)
//! D = 3;                                  B = 0x80516000;      lui $v1; ori $v1      (B's)
//! A = 0x804CB000;                  ->     C = 0x80561000;      lui $v0; ori $v0      (C's)
//! B = 0x80516000;                         D = 3;               sw $v0 C; addiu $v0; sw $v0 D; sw $a0 A; sw $v1 B
//! ```
//!
//! Why (KMC GCC 2.7.2 `-O2`): sched1 takes the constants that need two instructions ahead of the stores and the stores in
//! another order, so m2c, which writes a statement where its store is, has the source's order wrong. The loads keep it, but for
//! one: the last store's constant can be loaded early too. An N64 memory setup routine with a run in each arm of an `if`:
//! 1200 -> 0, where moving one store at a time stops at 135.
//!
//! Not a rule: the order comes from where the target's code loads each value.
//!
//! Offered for runs of three or more `G = CONSTANT;` lines whose stores the target makes of that value. Every run
//! is ordered in one child: by the loads, and by the loads with the target's last store last.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re};
use super::RustRepairMeta;

const FAMILY: &str = "constant_store_load_order";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 641,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn string(x: &[char]) -> String {
    x.iter().collect()
}

fn number(x: &str) -> Option<i64> {
    let (sign, x) = x.strip_prefix('-').map_or((1, x), |rest| (-1, rest.trim_start()));
    let n = match x.strip_prefix("0x").or_else(|| x.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => x.parse().ok()?,
    };
    Some(sign * n)
}

/// A constant the target stores to a global: the symbol, the value's bits, where it starts loading it and where it stores it.
struct Stored {
    symbol: String,
    value: u32,
    load: usize,
    store: usize,
}

fn stored(asm: &str) -> Vec<Stored> {
    let code: Vec<Text> = asm.lines().map(|l| l.rsplit("*/").next().unwrap_or(l).trim().chars().collect()).collect();
    let word = re(r"^s[bhw]\s+\$(\w+),\s*%lo\(([A-Za-z_]\w*)\)\(");
    let lui = re(r"^lui\s+\$(\w+),\s*(?:\(\s*(0x[0-9A-Fa-f]+)\s*>>\s*16\)|(0x[0-9A-Fa-f]+))\s*\Z");
    let low = re(r"^(ori|addiu)\s+\$(\w+),\s*\$(\w+),\s*(?:\(\s*(0x[0-9A-Fa-f]+)\s*&\s*0xFFFF\)|(-?0x[0-9A-Fa-f]+|-?\d+))\s*\Z");
    let writes = |line: &[char], register: &str| {
        re(r"^(?!s[bhwd][lr]?\b|sw[clr]|b|j\b|jr\b|nop)[a-z][\w.]*\s+\$(\w+)").match_at(line, 0).is_some_and(|m| string(group(line, &m, 1)) == register)
    };
    let mut out = vec![];
    for (at, line) in code.iter().enumerate() {
        let Some(m) = word.match_at(line, 0) else { continue };
        let register = string(group(line, &m, 1));
        // the value's instructions: `lui`, or `lui; ori`, or `addiu $zero`
        let (mut from, mut below): (usize, Option<u32>) = (at, None);
        let value = loop {
            let Some(set) = (0..from).rev().find(|&i| writes(&code[i], &register)) else { break None };
            let text = &code[set];
            if let Some(m) = lui.match_at(text, 0) {
                let high = if m[4].is_some() { number(&string(group(text, &m, 2))).map(|n| (n >> 16) as u32) } else { number(&string(group(text, &m, 3))).map(|n| n as u32) };
                break high.map(|h| (set, (h << 16) | below.unwrap_or(0)));
            }
            let Some(m) = low.match_at(text, 0) else { break None };
            let shown = if m[8].is_some() { group(text, &m, 4) } else { group(text, &m, 5) };
            let Some(n) = number(&string(shown)) else { break None };
            if string(group(text, &m, 3)) == "zero" && below.is_none() {
                break Some((set, n as u32));
            }
            if string(group(text, &m, 1)) != "ori" || below.is_some() || string(group(text, &m, 3)) != register {
                break None;
            }
            below = Some(n as u32 & 0xFFFF);
            from = set;
        };
        if let Some((load, value)) = value {
            out.push(Stored { symbol: string(group(line, &m, 2)), value, load, store: at });
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let known = stored(&string(asm));
    if known.len() < 3 {
        return vec![];
    }
    let one = r"[ \t]*[A-Za-z_]\w*\s*=\s*(?:\(\s*\w+\s*\)\s*)?-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*;[ \t]*\n";
    let runs = re(&format!(r"(?<=\n)(?:{one}){{3,}}"));
    let each = re(r"([A-Za-z_]\w*)\s*=\s*(?:\(\s*\w+\s*\)\s*)?(-?(?:0[xX][0-9a-fA-F]+|\d+))[uUlL]*\s*;");
    let body = &part.clean[part.opening..part.end];
    let mut children: [Vec<(usize, usize, Text)>; 2] = [vec![], vec![]];
    for run in runs.find_all(body) {
        let (from, to) = (part.opening + run[0].unwrap(), part.opening + run[1].unwrap());
        let mut lines: Vec<(usize, usize)> = vec![];
        let mut at = from;
        for i in from..to {
            if part.clean[i] == '\n' {
                lines.push((at, i + 1));
                at = i + 1;
            }
        }
        // each line's place in the target; the same global twice has an order of its own, and a line the target does not show stays
        let mut names: Vec<String> = vec![];
        let mut placed: Vec<(usize, usize, usize)> = vec![];
        for (index, &(a, b)) in lines.iter().enumerate() {
            let line = &part.clean[a..b];
            let Some(m) = each.search(line, 0) else { continue };
            let symbol = string(group(line, &m, 1));
            let value = number(&string(group(line, &m, 2))).map(|n| n as u32);
            if names.contains(&symbol) {
                placed.clear();
                break;
            }
            let here: Vec<&Stored> = known.iter().filter(|s| s.symbol == symbol && Some(s.value) == value).collect();
            if let [only] = here[..] {
                placed.push((only.load, only.store, index));
            }
            names.push(symbol);
        }
        if placed.len() < 3 {
            continue;
        }
        let slots: Vec<usize> = placed.iter().map(|p| p.2).collect();
        let mut by_load = placed.clone();
        by_load.sort();
        let mut last_store = by_load.clone();
        let end = last_store.iter().enumerate().max_by_key(|(_, p)| p.1).unwrap().0;
        let moved = last_store.remove(end);
        last_store.push(moved);
        for (edits, order) in children.iter_mut().zip([by_load, last_store]) {
            let mut text: Vec<usize> = (0..lines.len()).collect();
            for (&slot, p) in slots.iter().zip(&order) {
                text[slot] = p.2;
            }
            if text.iter().enumerate().any(|(i, &n)| i != n) {
                edits.push((from, to, text.iter().flat_map(|&n| source[lines[n].0..lines[n].1].to_vec()).collect()));
            }
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    // (the last store last first: it is the exact order of both runs it was measured on)
    for edits in children.iter().rev().filter(|e| !e.is_empty()) {
        let text = edit(source, edits);
        if out.iter().all(|o| o.1 != text) {
            out.push((FAMILY.to_string(), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_store_load_order.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "/* 0 */ lui $a0, (0x804CB000 >> 16)\nori $a0, $a0, (0x804CB000 & 0xFFFF)\nlui $v0, (0x80560000 >> 16)\nlui $a1, (0x80667E00 >> 16)\nori $a1, $a1, (0x80667E00 & 0xFFFF)\nlui $at, %hi(C)\nsw $v0, %lo(C)($at)\naddiu $v0, $zero, 0x3\nlui $at, %hi(D)\nsw $v0, %lo(D)($at)\nlui $at, %hi(A)\nsw $a0, %lo(A)($at)\nlui $at, %hi(E)\nsw $a1, %lo(E)($at)\n";
    const SOURCE: &str = "void f(void) {\n    C = 0x80560000;\n    D = 3;\n    A = 0x804CB000;\n    E = 0x80667E00;\n    g();\n}\n";

    fn children(source: &str, asm: &str) -> Vec<String> {
        let t = |x: &str| x.chars().collect::<Text>();
        variants(&t(source), &t("f"), &t(asm)).into_iter().map(|(_, x)| string(&x)).collect()
    }

    #[test]
    fn constant_stores_follow_the_loads_of_their_values() {
        let out = children(SOURCE, ASM);
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0], "void f(void) {\n    A = 0x804CB000;\n    C = 0x80560000;\n    D = 3;\n    E = 0x80667E00;\n    g();\n}\n");
        assert!(out[1].contains("    A = 0x804CB000;\n    C = 0x80560000;\n    E = 0x80667E00;\n    D = 3;\n"), "{}", out[1]);
    }

    #[test]
    fn a_line_the_target_does_not_show_keeps_its_place() {
        let out = children(&SOURCE.replace("    D = 3;\n", "    X = 1;\n    D = 3;\n"), ASM);
        assert!(out[0].contains("    A = 0x804CB000;\n    X = 1;\n    C = 0x80560000;\n    D = 3;\n"), "{}", out[0]);
        assert!(children(&SOURCE.replace("0x804CB000", "0x804CB004").replace("D = 3", "D = 4"), ASM).is_empty(), "two placed lines are no run");
        assert!(children(&SOURCE.replace("E = 0x80667E00", "C = 0x80560000"), ASM).is_empty(), "one global twice");
    }
}
