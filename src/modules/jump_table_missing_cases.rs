//! Rust-only repair: the case labels a `switch` is missing, read from the target's jump table and written beside the
//! case whose arm the target sends them to (`case 0: case 1: case 3: case 4:`).
//!
//! A value the C never names falls to `default:`, so the compiled table sends it to the default arm while the
//! target's table sends it to another case's code: the judge's "linked jump-table differences" rows with every
//! instruction equal (a score of 1). `linked_switch_labels` only exchanges the numbers of labels that exist and
//! `linked_switch_empty_arm` writes a new `break` arm, so neither reaches a value that shares an existing arm.
//! The target table (`tables`: [(lowest case value, [address each case enters])]) says which labelled case each
//! missing value goes with: the one whose entry is the same address.
//!
//! The case: a gradient fill (KMC gcc 2.7.2 -O1, 1173 instructions) whose colour `switch` listed cases 0, 2, 5, 6,
//! 7, 8 and 10 while the game also sent 1, 3 and 4 to case 0's arm and 9 to case 8's: 1 -> 0.
//!
//! Children: every missing label added at once, then one child per arm that gains labels.
use super::csource::blank;
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "jump_table_missing_cases",
    families: &["jump_table_missing_cases"],
    needs: &["source", "name", "tables"],
    order: 80,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "jump_table_missing_cases";

fn parse_int(t: &str) -> Option<i64> {
    let t = t.trim().trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t),
    };
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else {
        t.parse::<i64>().ok()?
    };
    Some(if neg { -v } else { v })
}

/// The `{ ... }` of each `switch (...)` in `clean[from..to]`: (open brace, close brace).
pub(crate) fn switches(clean: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let text: Vec<char> = clean.to_vec();
    let mut i = from;
    while i + 6 <= to {
        let word: String = text[i..i + 6].iter().collect();
        let before_ok = i == 0 || !(text[i - 1].is_ascii_alphanumeric() || text[i - 1] == '_');
        if word == "switch" && before_ok && !(text[i + 6].is_ascii_alphanumeric() || text[i + 6] == '_') {
            // The condition's parentheses, then the brace.
            let mut j = i + 6;
            while j < to && text[j] != '(' {
                j += 1;
            }
            let mut depth = 0i64;
            while j < to {
                if text[j] == '(' {
                    depth += 1;
                } else if text[j] == ')' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                j += 1;
            }
            let mut k = j + 1;
            while k < to && text[k].is_whitespace() {
                k += 1;
            }
            if k < to && text[k] == '{' {
                let mut depth = 0i64;
                for e in k..to {
                    if text[e] == '{' {
                        depth += 1;
                    } else if text[e] == '}' {
                        depth -= 1;
                        if depth == 0 {
                            out.push((k, e));
                            break;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// The switch's own `case N:` labels (not those of a nested switch): value -> offset of the line start.
pub(crate) fn labels(clean: &[char], open: usize, close: usize) -> Option<BTreeMap<i64, usize>> {
    let mut out = BTreeMap::new();
    let mut depth = 0i64;
    let mut i = open;
    while i < close {
        let c = clean[i];
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
        } else if depth == 1 && c == 'c' && clean[i..].starts_with(&['c', 'a', 's', 'e'])
            && (i == 0 || !(clean[i - 1].is_ascii_alphanumeric() || clean[i - 1] == '_'))
            && i + 4 < close && !(clean[i + 4].is_ascii_alphanumeric() || clean[i + 4] == '_')
        {
            let mut j = i + 4;
            while j < close && clean[j] != ':' {
                j += 1;
            }
            let value: String = clean[i + 4..j].iter().collect();
            let v = parse_int(&value)?; // a named constant: leave the switch alone
            let mut line = i;
            while line > 0 && clean[line - 1] != '\n' {
                line -= 1;
            }
            out.insert(v, line);
            i = j;
        }
        i += 1;
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char], tables: &[(i64, Vec<i64>)]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = blank(source);
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for (open, close) in switches(&clean, part.opening + 1, part.end.saturating_sub(1)) {
        let Some(have) = labels(&clean, open, close) else {
            continue;
        };
        if have.is_empty() {
            continue;
        }
        for (low, targets) in tables {
            let high = low + targets.len() as i64 - 1;
            if !have.keys().all(|v| *low <= *v && *v <= high) {
                continue;
            }
            // Address -> the first labelled value entering it; missing values grouped under it.
            let mut host: BTreeMap<i64, i64> = BTreeMap::new();
            for (&v, _) in &have {
                host.entry(targets[(v - low) as usize]).or_insert(v);
            }
            let mut adds: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
            for (k, &addr) in targets.iter().enumerate() {
                let v = low + k as i64;
                if have.contains_key(&v) {
                    continue;
                }
                if let Some(&h) = host.get(&addr) {
                    adds.entry(h).or_default().push(v);
                }
            }
            if adds.is_empty() {
                continue;
            }
            let indent_of = |line: usize| -> String { clean[line..].iter().take_while(|c| **c == ' ' || **c == '\t').collect() };
            let build = |only: Option<i64>| -> Vec<char> {
                // Insert in descending offset order so earlier offsets stay valid.
                let mut inserts: Vec<(usize, String)> = adds
                    .iter()
                    .filter(|(h, _)| only.map_or(true, |o| o == **h))
                    .map(|(h, vs)| {
                        let line = have[h];
                        let ind = indent_of(line);
                        (line, vs.iter().map(|v| format!("{ind}case {v}:\n")).collect::<String>())
                    })
                    .collect();
                inserts.sort_by(|a, b| b.0.cmp(&a.0));
                let mut cand = source.to_vec();
                for (at, text) in inserts {
                    let ins: Vec<char> = text.chars().collect();
                    cand.splice(at..at, ins);
                }
                cand
            };
            let mut plans: Vec<Option<i64>> = vec![None];
            if adds.len() > 1 {
                plans.extend(adds.keys().map(|h| Some(*h)));
            }
            for only in plans {
                let cand = build(only);
                if cand != source && seen.insert(cand.clone()) {
                    out.push((cs(FAMILY), cand));
                }
            }
        }
    }
    out
}

pub(crate) fn parse_tables(a: &str) -> Vec<(i64, Vec<i64>)> {
    use super::fmt::items;
    let mut out = vec![];
    if !a.starts_with('[') {
        return out;
    }
    for item in items(a) {
        if !item.starts_with('[') {
            continue;
        }
        let parts = items(item);
        if parts.len() != 2 || !parts[1].starts_with('[') {
            continue;
        }
        let Some(low) = parse_int(parts[0]) else { continue };
        let targets: Vec<i64> = items(parts[1]).iter().filter_map(|t| parse_int(t)).collect();
        out.push((low, targets));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "jump_table_missing_cases.variants" => {
            let tables = if a.len() > 2 { parse_tables(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &tables);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(v: &[char]) -> String {
        v.iter().collect()
    }

    const SWITCH: &str = "void f(void)\n{\n    switch (D_8006FB10) {\n    case 0:\n        a = 1;\n        break;\n    case 2:\n        a = 2;\n        break;\n    case 8:\n        a = 3;\n        break;\n    default:\n        a = 4;\n        break;\n    }\n}\n";

    #[test]
    fn adds_the_values_the_target_sends_to_existing_arms() {
        // 0,1,3 -> case 0's arm; 2 -> case 2; 4 -> default; 8,9 -> case 8.
        let a0 = 0x100;
        let tables = vec![(0, vec![a0, a0, 0x200, a0, 0x400, 0x400, 0x400, 0x400, 0x300, 0x300])];
        let res = variants(&cs(SWITCH), &cs("f"), &tables);
        let all = st(&res[0].1);
        assert!(all.contains("    case 1:\n    case 3:\n    case 0:\n        a = 1;"));
        assert!(all.contains("    case 9:\n    case 8:\n        a = 3;"));
        assert!(!all.contains("case 4:"));
        // The combined child and one per arm.
        assert_eq!(res.len(), 3);
    }

    #[test]
    fn decodes_the_registry_encoding() {
        let t = parse_tables("[[0,[256,256,512]]]");
        assert_eq!(t, vec![(0, vec![256, 256, 512])]);
        let encoded = format!("u:{}", "void f(void)\n{\n    switch (x) {\n    case 0:\n        a = 1;\n        break;\n    case 2:\n        a = 2;\n        break;\n    }\n}\n");
        let out = dispatch("jump_table_missing_cases.variants", &[&encoded, "u:f", "[[0,[256,256,512]]]"]).unwrap();
        // One child (value 1 joins case 0), encoded as a one-item list.
        assert!(out.starts_with("[(") && out.ends_with(")]"));
    }

    #[test]
    fn no_table_no_children() {
        assert!(variants(&cs(SWITCH), &cs("f"), &[]).is_empty());
    }
}
