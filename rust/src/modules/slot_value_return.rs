//! slot_value_return.py: a value-returning function with no `return`: return what the target's last loop branch leaves in `$v0`.
//! Complete for every argument (`asm` and `header` accept `None`, read as empty; `header` is unused by the Python too).
use super::csource::{find, rfind_char};
use super::integer_repair_support::{edit, view};
use super::nonvoid_no_return::{items, writes_v0, BRANCHES};
use super::pattern_repairs::{group, re, rstrip, slice};
use super::run_weight_scope::declared;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "slot_value_return";
const LIMIT: usize = 24;

/// `slot_writes(asm)`: the `(op, args)` of the slot of the target's loop branch that writes `$v0` and falls through to the exit.
pub fn slot_writes(asm: &[char]) -> Option<(String, String)> {
    let items = items(asm);
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let v0 = re(r"\$v0\b");
    for (i, (op, args)) in items.iter().enumerate() {
        if op == "label" {
            seen.insert(args.clone());
            continue;
        }
        if !BRANCHES.contains(&op.as_str()) || i + 1 >= items.len() {
            continue;
        }
        let target = args.split(',').last().unwrap().trim_matches(py_isspace);
        if !seen.contains(target) {
            continue;
        }
        let slot = &items[i + 1];
        if slot.0 == "label" || !writes_v0(&slot.0, &slot.1) {
            continue;
        }
        for (after, rest) in &items[i + 2..] {
            if after == "jr" && rest == "$ra" {
                return Some(slot.clone());
            }
            if after == "label" {
                continue;
            }
            if BRANCHES.contains(&after.as_str())
                || ["j", "jal", "jalr", "b"].contains(&after.as_str())
                || v0.search(&cs(rest), 0).is_some()
            {
                break;
            }
        }
    }
    None
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], _header: &[char]) -> Vec<(String, Text)> {
    let Some(slot) = slot_writes(asm) else { return vec![] };
    let Some(part) = view(source, name) else { return vec![] };
    let top = (rfind_char(source, '\n', find(source, name).unwrap().0) + 1) as usize;
    let nm: String = escape(name).iter().collect();
    let region = rstrip(slice(&part.clean, top, part.opening));
    let Some(head) = re(&format!(r"(?P<result>[^;{{}}]*?)\b{nm}\s*\([^()]*\)\s*$")).search(region, 0) else { return vec![] };
    let result = group(region, &head, 1);
    let body = slice(&part.clean, part.opening, part.end);
    if re(r"\bvoid\s*$").search(result, 0).is_some() || re(r"\breturn\b\s*[^;\s]").search(body, 0).is_some() {
        return vec![];
    }
    let words: Vec<String> = result
        .split(|&c| py_isspace(c))
        .filter(|w| !w.is_empty())
        .map(|w| w.iter().collect::<String>())
        .filter(|w| !["static", "inline", "extern"].contains(&w.as_str()))
        .collect();
    let kind = words.join(" ");
    let names = declared(&part);
    let body_s = body;
    let counters: Vec<String> = names
        .iter()
        .map(|n| n.iter().collect::<String>())
        .filter(|n| re(&format!(r"(?<![\w.>]){n}\s*(?:\+\+|\+=)|\+\+\s*{n}\b")).search(body_s, 0).is_some())
        .collect();
    let text = slice(&part.clean, 0, part.end);
    let pointers: Vec<String> = names
        .iter()
        .map(|n| n.iter().collect::<String>())
        .filter(|n| !counters.contains(n))
        .filter(|n| re(&format!(r"(?:\*\s*|\bvoid\s*\*\s*){n}\s*[,);=\[]")).search(text, 0).is_some())
        .collect();
    let mut values: Vec<String> = vec![];
    if slot.0 == "addu" {
        for i in &counters {
            for p in &pointers {
                values.push(format!("({kind}) ((u8 *) {p} + {i})"));
            }
        }
    }
    for i in &counters {
        values.push(format!("({kind}) {i}"));
    }
    // source.rfind('}', opening, end + 1)
    let stop = (part.end + 1).min(source.len());
    let Some(closing) = (part.opening..stop).rev().find(|&k| source[k] == '}') else { return vec![] };
    values
        .iter()
        .take(LIMIT)
        .map(|v| (FAMILY.to_string(), edit(source, &[(closing, closing, cs(&format!("    return {v};\n")))])))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt_text = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "slot_value_return.slot_writes" => Some(opt(slot_writes(&opt_text(a[0])), |(o, r)| tuple(&[s(&cs(&o)), s(&cs(&r))]))),
        "slot_value_return.variants" => {
            let header = a.get(3).map_or(vec![], |h| opt_text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &opt_text(a[2]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
