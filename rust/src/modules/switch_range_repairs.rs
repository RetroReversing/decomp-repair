//! switch_range_repairs.py: a switch's jump table as wide as the target's range check (`case` labels added on the default arm).
use super::csource::{blank, find, splitlines};
use super::default_alias_label_reset::int0;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};

type Text = Vec<char>;

const FAMILY: &str = "switch_range";
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `ranges(asm)`: each jump-table check, `(lowest value, count)`; `None` where Python's `int(x, 0)` would raise.
pub fn ranges(asm: &[char]) -> Option<Vec<(i128, i128)>> {
    let lines = splitlines(asm);
    let sltiu = re(&format!(r"\bsltiu\s+\$\w+\s*,\s*\$(\w+)\s*,\s*({NUMBER})"));
    let mut found = vec![];
    for (i, line) in lines.iter().enumerate() {
        let Some(check) = sltiu.search(line, 0) else { continue };
        let reg: String = group(line, &check, 1).iter().collect();
        let bias_re = re(&format!(r"\baddiu\s+\${reg}\s*,\s*\$\w+\s*,\s*({NUMBER})"));
        let mut low = 0;
        for before in lines[i.saturating_sub(4)..i].iter().rev() {
            if let Some(b) = bias_re.search(before, 0) {
                low = -int0(group(before, &b, 1))?;
                break;
            }
        }
        found.push((low, int0(group(line, &check, 2))?));
    }
    Some(found)
}

/// `variants(source, name, asm)`; `None` when a number does not read as Python's `int(x, 0)` (keep the Python).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Some(vec![]),
    };
    let checks = ranges(asm)?;
    let switch_re = re(r"\bswitch\s*\(");
    let case_re = re(&format!(r"\bcase\s+({NUMBER})\s*:"));
    let default_re = re_m(r"^([ \t]*)default\s*:");
    let mut result: Vec<(String, Text)> = vec![];
    for sw in finditer(&switch_re, &clean[opening..end], 0, end - opening) {
        let head = opening + sw[1].unwrap() - 1;
        let after = match close(&clean, head, '(', ')') {
            Some(c) if c != 0 => c,
            _ => head,
        };
        let Some(block_open) = (after..clean.len()).find(|&i| clean[i] == '{') else {
            // `clean.find` -> -1 then close(clean, -1): Python indexes from the end; leave that to Python
            return None;
        };
        let Some(block_close) = close(&clean, block_open, '{', '}').filter(|&c| c != 0) else { continue };
        let block = slice(&clean, block_open, block_close);
        let mut cases = vec![];
        for m in case_re.find_all(block) {
            cases.push(int0(group(block, &m, 1))?);
        }
        let Some(default) = default_re.search(block, 0) else { continue };
        if cases.is_empty() {
            continue;
        }
        let (low, high) = (*cases.iter().min().unwrap(), *cases.iter().max().unwrap());
        for &(start, count) in &checks {
            let top = start + count - 1;
            if start > low || top < high || (start, top) == (low, high) || count > 4 * (high - low + 1) + 8 {
                continue;
            }
            let mut labels: Text = vec![];
            let mut v = start;
            while v <= top {
                if !cases.contains(&v) && (v < low || v > high) {
                    labels.extend_from_slice(group(block, &default, 1));
                    labels.extend(chars(&format!("case {v}:\n")));
                }
                v += 1;
            }
            let at = block_open + span(&default, 0).0;
            let mut t = source[..at.min(source.len())].to_vec();
            t.extend_from_slice(&labels);
            t.extend_from_slice(&source[at.min(source.len())..]);
            if !result.iter().any(|(_, x)| *x == t) {
                result.push((FAMILY.to_string(), t));
            }
        }
    }
    result.truncate(2);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_range_repairs.ranges" => {
            Some(ranges(&text(a[0])).map_or("ni".into(), |r| list(&r, |(x, y)| tuple(&[x.to_string(), y.to_string()]))))
        }
        "switch_range_repairs.variants" => {
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&chars(f)), s(t)]))))
        }
        _ => None,
    }
}
