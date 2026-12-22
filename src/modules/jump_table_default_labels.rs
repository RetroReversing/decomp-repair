//! Rust-only repair: the case labels on a `default:` arm made to span exactly the target's jump table.
//!
//! The guard `addiu t, x, -min; sltiu at, t, count` gives the table's range. A label outside it (m2c's `case 0:`) is
//! dropped and each value of the range no label names is added, so the compiler keeps a table of that range: a
//! 127-instruction N64 routine (IDO 7.1 -O2), 1558 -> 1363, the rest other rewrites'.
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
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "jump_table_default_labels";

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
}
