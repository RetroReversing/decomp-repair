//! private_record_padding.py: private padding removed and one neighbouring array moved.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, py_int, re, re_m, slice, span};
use super::wave5_l_util::*;

const FAMILY: &str = "private_record_padding";

/// `int(text, 0)` for text matching `0x[\da-fA-F]+|\d+` (ASCII): `None` when Python raises (leading zeros) or overflows.
fn int0(t: &[char]) -> Option<i128> {
    if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(t, 10)
}

/// `variants(source, name, rows, header='')`. `None`: keep the Python (non-ASCII frame text, or an `int` that raises).
pub fn variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((_, target, candidate)) = rows.first() else { return Some(vec![]) };
    if !target.is_ascii_text() || !candidate.is_ascii_text() {
        return None;
    }
    let frame = re(r"addiu \$sp, \$sp, -(0x[\da-fA-F]+|\d+)\Z");
    let (Some(ts), Some(cn)) = (frame.match_at(target, 0), frame.match_at(candidate, 0)) else { return Some(vec![]) };
    let (t, c) = (int0(group(target, &ts, 1))?, int0(group(candidate, &cn, 1))?);
    if c - t != 8 {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut start = part.opening + 1;
    while start < clean.len() && clean[start] == '\n' {
        start += 1;
    }
    let record = re_m(r"^([ \t]*)struct\s*\{([^{}]+)\}\s*([A-Za-z_]\w*)\s*;\n");
    let Some(record) = record.match_at(clean, start) else { return Some(vec![]) };
    let rend = record[1].unwrap();
    let neighbors = re(
        r"(?P<array>[ \t]*[A-Za-z_]\w*\s+[A-Za-z_]\w*\[[1-9]\d*\];\n)(?P<scalars>(?:[ \t]*volatile s32\s+[A-Za-z_]\w*;\n){1,2})",
    );
    let Some(neighbors) = neighbors.match_at(clean, rend) else { return Some(vec![]) };
    let inner = group(clean, &record, 2);
    let pads = re_m(r"^[ \t]+u32\s+(pad[A-Z]\w*)\s*;\n").find_all(inner);
    let mut both = clean.to_vec();
    both.extend_from_slice(header);
    if pads.len() != 2
        || pads.iter().any(|p| re(&format!(r"\b{}\b", esc(group(inner, p, 1)))).find_all(&both).len() != 1)
    {
        return Some(vec![]);
    }
    if re(r"\b(?:sizeof|offsetof|__builtin_offsetof)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let tail = slice(clean, rend, part.end);
    let uses = re(&format!(r"\b{}\b", esc(group(clean, &record, 3)))).find_all(tail);
    let after = re(r"\s*\.\s*[A-Za-z_]\w*");
    if uses.is_empty() || uses.iter().any(|u| after.match_at(slice(tail, u[1].unwrap(), tail.len()), 0).is_none()) {
        return Some(vec![]);
    }
    let r2 = span(&record, 2).0;
    let mut changes: Vec<(usize, usize, Text)> = pads.iter().map(|p| (r2 + p[0].unwrap(), r2 + p[1].unwrap(), vec![])).collect();
    let (arr, sc) = (span(&neighbors, 1), span(&neighbors, 2));
    let mut moved = source[sc.0..sc.1].to_vec();
    moved.extend_from_slice(&source[arr.0..arr.1]);
    changes.push((neighbors[0].unwrap(), neighbors[1].unwrap(), moved));
    Some(vec![(FAMILY.to_string(), edit(source, &changes))])
}

trait AsciiText {
    fn is_ascii_text(&self) -> bool;
}
impl AsciiText for Vec<char> {
    fn is_ascii_text(&self) -> bool {
        self.iter().all(|c| c.is_ascii())
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "private_record_padding.variants" => {
            let header = a.get(3).map_or(vec![], |h| text(h));
            Some(answer(variants(&text(a[0]), &text(a[1]), &rows(a[2]), &header)))
        }
        _ => None,
    }
}
