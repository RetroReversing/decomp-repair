//! stack_value_run_array.py: neighbouring stack locals the target keeps in memory, declared as one array.
//! Returns `None` (`"ni"`) when:
//! - `int(hit[2], 0)` in `stored(asm)` raises `ValueError` (leading-zero nonzero decimal like `010`) or overflows `u128`;
//! - `int(hit['slot'], 16)` overflows `u128`;
//! - two `DECL` matches have the same `(slot, type)`, where Python `sorted((slot, kind, hit) ...)` raises `TypeError`
//!   comparing `re.Match < re.Match`.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{digit_value, finditer, group, re, re_m, Edit};
use super::wave10_p_util::gn;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "stack_value_run_array";

fn size_of(kind: &str) -> u128 {
    match kind {
        "s8" | "u8" => 1,
        "s16" | "u16" => 2,
        _ => 4,
    }
}

fn store_width(op: &str) -> usize {
    match op {
        "sb" => 1,
        "sh" => 2,
        _ => 4,
    }
}

fn parse_u128_int0(t: &[char]) -> Option<u128> {
    if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        let hex: String = t[2..].iter().collect();
        return u128::from_str_radix(&hex, 16).ok();
    }
    if t.len() > 1 && digit_value(t[0]) == Some(0) && t.iter().any(|&c| digit_value(c) != Some(0)) {
        return None;
    }
    let mut val = 0u128;
    for &c in t {
        let d = digit_value(c)? as u128;
        val = val.checked_mul(10)?.checked_add(d)?;
    }
    Some(val)
}

pub fn stored(asm: &[char]) -> Option<BTreeSet<(u128, usize)>> {
    let store_re = re(r"\b(sb|sh|sw|swc1)\s+\$\w+\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)");
    let mut out = BTreeSet::new();
    for hit in store_re.find_all(asm) {
        let op: String = group(asm, &hit, 1).iter().collect();
        let off = parse_u128_int0(group(asm, &hit, 2))?;
        out.insert((off, store_width(&op)));
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let (low, high) = (part.opening, part.end);
    let seen = stored(asm)?;
    let decl_re = re_m(r"^[ \t]*(?P<type>[su](?:8|16|32)|f32)[ \t]+sp(?P<slot>[0-9A-F]+);(?:[ \t]*/\*[^\n]*\*/)?[ \t]*\n");
    let mut declared: Vec<(u128, String, usize, usize)> = Vec::new();
    for hit in finditer(&decl_re, clean, low, high) {
        let slot_str: String = gn(clean, &hit, &decl_re, "slot").into_iter().collect();
        let slot = u128::from_str_radix(&slot_str, 16).ok()?;
        let kind: String = gn(clean, &hit, &decl_re, "type").into_iter().collect();
        let (ds, de) = (hit[0].unwrap(), hit[1].unwrap());
        declared.push((slot, kind, ds, de));
    }
    declared.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    if declared.windows(2).any(|w| w[0].0 == w[1].0 && w[0].1 == w[1].1) {
        return None;
    }
    let body = &clean[low..high];
    let plain = |slot: u128, kind: &str| -> bool {
        let local = format!("sp{slot:X}");
        seen.contains(&(slot, size_of(kind) as usize))
            && re(&format!(r"(?&)\s*{local}\b")).search(body, 0).is_none()
            && re(&format!(r"(?<![\w.>]){local}\s*(?:\[|\.|->)")).search(body, 0).is_none()
    };
    let mut runs: Vec<Vec<(u128, String, usize, usize)>> = Vec::new();
    let mut k = 0;
    while k < declared.len() {
        let (slot, ref kind, _, _) = declared[k];
        let step = size_of(kind);
        let mut run = vec![declared[k].clone()];
        while k + run.len() < declared.len() {
            let next = &declared[k + run.len()];
            let expected = (run.len() as u128).checked_mul(step).and_then(|o| slot.checked_add(o));
            if expected == Some(next.0) && next.1 == *kind {
                run.push(next.clone());
            } else {
                break;
            }
        }
        if run.len() > 1 && run.iter().all(|e| plain(e.0, &e.1)) {
            runs.push(run.clone());
        }
        k += run.len();
    }
    if runs.is_empty() {
        return Some(vec![]);
    }
    let mut edits: Vec<Edit> = Vec::new();
    for run in runs {
        let array = format!("sp{:X}", run[0].0);
        let run_len = run.len();
        for (index, (slot, kind, ds, de)) in run.into_iter().enumerate() {
            let local = format!("sp{slot:X}");
            let line = &source[ds..de];
            let indent: String = line.iter().take_while(|&&c| c == ' ' || c == '\t').collect();
            let repl = if index == 0 {
                cs(&format!("{indent}{kind} {array}[{run_len}];\n"))
            } else {
                vec![]
            };
            edits.push((ds, de, repl));
            let use_re = re(&format!(r"(?<![\w.>]){local}(?!\w)"));
            for u in use_re.find_all(body) {
                let (us, ue) = (u[0].unwrap(), u[1].unwrap());
                let at = low + us;
                if !(ds <= at && at < de) {
                    edits.push((at, low + ue, cs(&format!("{array}[{index}]"))));
                }
            }
        }
    }
    Some(vec![(FAMILY.to_string(), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_value_run_array.variants" => {
            let asm = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &asm) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
