//! Rust-only repair: case values the C never names whose target jump-table entry is a code label inside the switch
//! (m2c's `block_76:`), not any labelled case's arm, written as `case 9: case 10:` just before each such label.
//!
//! A value the C leaves out goes where `default:` goes; the target sent 9 and 10 of a 12-entry table to the block
//! that reloads the state byte (`block_76:`, inside the default's own block) while out-of-range values skip that
//! reload (SN GCC 2.7.2 `-O1`, a 593-instruction N64 menu state machine: "Linked jump-table differences" 9 and 10,
//! then 0). `jump_table_missing_cases` adds a value beside a case that enters the same address, and
//! `linked_switch_labels` permutes labels that exist; when no case enters the address the table names, only a label
//! can be the place, and the target's table does not say which label (no addresses for labels): one child per label.
use super::csource::blank;
use super::integer_repair_support::view_with_defines;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "jump_table_label_cases";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "jump_table_label_cases",
    families: &[FAMILY],
    needs: &["source", "name", "tables"],
    order: 81,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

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

fn matching(clean: &[char], open: usize, end: usize) -> Option<usize> {
    let (o, c) = if clean[open] == '(' { ('(', ')') } else { ('{', '}') };
    let mut depth = 0i64;
    for (i, ch) in clean.iter().enumerate().take(end).skip(open) {
        if *ch == o {
            depth += 1;
        } else if *ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn word_at(clean: &[char], i: usize, word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    i + w.len() < clean.len() && clean[i..i + w.len()] == w[..] && (i == 0 || !ident_char(clean[i - 1])) && !ident_char(clean[i + w.len()])
}

/// The braces of every `switch (...) { }` in `clean[from..to]`.
fn switches(clean: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for i in from..to {
        if !word_at(clean, i, "switch") {
            continue;
        }
        let Some(paren) = (i + 6..to).find(|&k| !clean[k].is_whitespace()) else { continue };
        if clean[paren] != '(' {
            continue;
        }
        let Some(cond) = matching(clean, paren, to) else { continue };
        let Some(brace) = (cond + 1..to).find(|&k| !clean[k].is_whitespace()) else { continue };
        if clean[brace] != '{' {
            continue;
        }
        if let Some(shut) = matching(clean, brace, to) {
            out.push((brace, shut));
        }
    }
    out
}

/// This switch's own `case N:` values and its plain code labels (line start of each), skipping nested switches.
fn own(clean: &[char], open: usize, shut: usize, nested: &[(usize, usize)]) -> Option<(Vec<i64>, Vec<usize>)> {
    let mut values = vec![];
    let mut labels = vec![];
    let mut i = open + 1;
    while i < shut {
        if let Some(&(_, inner_shut)) = nested.iter().find(|&&(o, s)| o == i && s < shut) {
            i = inner_shut + 1;
            continue;
        }
        if word_at(clean, i, "case") {
            let colon = (i..shut).find(|&k| clean[k] == ':')?;
            values.push(parse_int(&clean[i + 4..colon].iter().collect::<String>())?);
            i = colon + 1;
            continue;
        }
        if (i == 0 || clean[i - 1] == '\n' || clean[..i].iter().rev().take_while(|&&c| c != '\n').all(|c| *c == ' ' || *c == '\t'))
            && (clean[i].is_ascii_alphabetic() || clean[i] == '_')
        {
            let mut k = i;
            while k < shut && ident_char(clean[k]) {
                k += 1;
            }
            let word: String = clean[i..k].iter().collect();
            let mut j = k;
            while j < shut && (clean[j] == ' ' || clean[j] == '\t') {
                j += 1;
            }
            if j < shut && clean[j] == ':' && clean.get(j + 1) != Some(&':') && word != "default" && word != "case" {
                let line = clean[..i].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                labels.push(line);
            }
            i = k;
            continue;
        }
        i += 1;
    }
    Some((values, labels))
}

pub fn variants(source: &[char], name: &[char], tables: &[(i64, Vec<i64>)]) -> Vec<(Text, Text)> {
    let Some((part, _)) = view_with_defines(source, name) else { return vec![] };
    let clean = blank(source);
    let all = switches(&clean, part.opening + 1, part.end.saturating_sub(1));
    let mut out: Vec<(Text, Text)> = vec![];
    for &(open, shut) in &all {
        let nested: Vec<(usize, usize)> = all.iter().copied().filter(|&(o, s)| open < o && s < shut).collect();
        let nested_switch_heads: Vec<(usize, usize)> = nested.clone();
        let Some((values, labels)) = own(&clean, open, shut, &nested_switch_heads) else { continue };
        if values.is_empty() || labels.is_empty() {
            continue;
        }
        for (low, targets) in tables {
            let high = low + targets.len() as i64 - 1;
            if !values.iter().all(|v| *low <= *v && *v <= high) {
                continue;
            }
            let hosted: Vec<i64> = values.iter().map(|v| targets[(v - low) as usize]).collect();
            let mut groups: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
            for (k, &addr) in targets.iter().enumerate() {
                let v = low + k as i64;
                if !values.contains(&v) && !hosted.contains(&addr) {
                    groups.entry(addr).or_default().push(v);
                }
            }
            for missing in groups.values() {
                for &line in labels.iter().take(LIMIT) {
                    let indent: String = clean[line..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
                    let text: String = missing.iter().map(|v| format!("{indent}case {v}:\n")).collect();
                    let mut child = source.to_vec();
                    child.splice(line..line, text.chars());
                    if !out.iter().any(|(_, t)| *t == child) {
                        out.push((cs(FAMILY), child));
                    }
                }
            }
        }
    }
    out
}

fn parse_tables(a: &str) -> Vec<(i64, Vec<i64>)> {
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
        "jump_table_label_cases.variants" => {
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

    const MENU: &str = "s32 f(void) {\n    s32 k;\n    k = g;\n    switch (k) {\n    case 0:\n        a();\n        goto reload;\n    case 2:\n        b();\n        goto reload;\n    default: {\n        goto loaded;\nreload:\n        k = g;\nloaded:\n        switch (k) {\n        case 3:\n            c();\n            break;\n        default:\n        inner:\n            return 0;\n        }\n        return 1;\n    }\n    }\n}\n";

    #[test]
    fn a_value_sent_to_no_case_goes_before_each_label() {
        // 0 -> case 0, 1 -> 0x500 (reload: in no case's arm), 2 -> case 2.
        let tables = vec![(0, vec![0x100, 0x500, 0x200])];
        let out: Vec<String> = variants(&cs(MENU), &cs("f"), &tables).into_iter().map(|(_, t)| st(&t)).collect();
        assert!(out.iter().any(|t| t.contains("        goto loaded;\ncase 1:\nreload:\n")), "{out:?}");
        assert!(out.iter().any(|t| t.contains("case 1:\nloaded:\n")), "{out:?}");
        // never a label inside the nested switch
        assert!(!out.iter().any(|t| t.contains("case 1:\n        inner:")), "{out:?}");
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn values_another_case_hosts_are_left_to_jump_table_missing_cases() {
        let tables = vec![(0, vec![0x100, 0x100, 0x200])];
        assert!(variants(&cs(MENU), &cs("f"), &tables).is_empty());
    }

    #[test]
    fn decodes_the_registry_encoding() {
        let out = dispatch("jump_table_label_cases.variants", &[&format!("u:{MENU}"), "u:f", "[[0,[256,1280,512]]]"]).unwrap();
        assert!(out.starts_with("[(") && out.ends_with(")]"));
    }
}
