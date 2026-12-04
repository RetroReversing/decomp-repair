//! target_byte_index_scale.py: correct a draft's doubled index scale when the target proves byte indexing.
use super::csource::{splitlines, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, rstrip};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape};
use crate::pyre::IGNORECASE;

type Text = Vec<char>;
const FAMILY: &str = "target_byte_index_scale";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn fm(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

/// `int(text, 0)` for `NUM`. `None`: Python raises (`010`) or the value is beyond 128 bits: keep the Python.
fn num(t: &[char]) -> Option<u128> {
    int0(t).ok().flatten()
}

/// `_sites(asm)`: the `(field offset, word offset)` pairs the target proves. `None`: Python raises on a number.
fn sites(asm: &[char]) -> Option<Vec<(u128, u128)>> {
    let comment = re(r"/\*.*?\*/");
    let spaces = re(r"\s+");
    let lines: Vec<Text> = splitlines(asm)
        .iter()
        .map(|row| {
            let no_comment = sub(&comment, row, &[]);
            let stripped = lstrip(rstrip(&no_comment)).to_vec();
            sub(&spaces, &stripped, &[' '])
        })
        .collect();
    let mut out: Vec<(u128, u128)> = vec![];
    for (i, line) in lines.iter().enumerate() {
        let Some(load) = fullmatch(&[&cs(&format!(r"(?i:lw) (\$\w+),\s*({NUM})\((\$\w+)\)"))], 0, line) else { continue };
        let base = group(line, &load, 1).to_vec();
        let field = num(group(line, &load, 2))?;
        let tail = &lines[(i + 1).min(lines.len())..(i + 12).min(lines.len())];
        for (n, row) in tail.iter().enumerate() {
            let Some(shift) = fm(r"(?i:sll) (\$\w+),\s*(\$\w+),\s*(?:0x2|2)", row) else { continue };
            if n + 2 >= tail.len() {
                continue;
            }
            let (s1, s2) = (group(row, &shift, 1).to_vec(), group(row, &shift, 2).to_vec());
            let prefix = &tail[..n];
            let mut proof = false;
            for (j, text) in prefix.iter().enumerate() {
                let Some(half) = fm(&format!(r"(?i:lh) (\$\w+),\s*(?:0x0|0)\({}\)", esc(&base)), text) else { continue };
                let h1 = group(text, &half, 1).to_vec();
                for k in j + 1..prefix.len() {
                    let Some(compare) = fm(&format!(r"(?i:slt) (\$\w+),\s*{},\s*{}", esc(&s2), esc(&h1)), &prefix[k]) else { continue };
                    let c1 = group(&prefix[k], &compare, 1).to_vec();
                    let beqz = re(&format!(r"(?i:beqz) {}\s*,", esc(&c1)));
                    if prefix[k + 1..].iter().any(|item| beqz.match_at(item, 0).is_some()) {
                        proof = true;
                    }
                }
            }
            if !proof {
                continue;
            }
            let reg = esc(&s1);
            if fm(&format!(r"(?i:addu) {reg},\s*{reg},\s*{}", esc(&base)), &tail[n + 1]).is_none() {
                continue;
            }
            if let Some(word) = fm(&format!(r"(?i:lw) \$\w+,\s*({NUM})\({reg}\)"), &tail[n + 2]) {
                let item = (field, num(group(&tail[n + 2], &word, 1))?);
                if !out.contains(&item) {
                    out.push(item);
                }
            }
        }
    }
    let _ = IGNORECASE;
    Some(out)
}

/// `variants(source, name, asm)`. `None`: Python raises on a number such as `010`: keep the Python.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let found = sites(asm)?;
    if found.is_empty() {
        return Some(vec![]);
    }
    let pattern = re(&format!(
        r"M2C_FIELD\s*\(\s*\(\s*\(\s*{IDENT}\s*\*\s*(?:4|0x4)\s*\)\s*\+\s*(M2C_FIELD\s*\(\s*{IDENT}\s*,\s*s16\s*\*\s*\*\s*,\s*({NUM})\s*\))\s*\)\s*,\s*s32\s*\*\s*,\s*({NUM})\s*\)"
    ));
    let mut result = vec![];
    for m in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let key = (num(group(&part.clean, &m, 2))?, num(group(&part.clean, &m, 3))?);
        if !found.contains(&key) {
            continue;
        }
        let at = m[2].unwrap();
        result.push((cs(FAMILY), edit(source, &[(at, at, cs("(u8 *) "))])));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "target_byte_index_scale.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
