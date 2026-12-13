//! measured_ring_global_capture.py: retain a measured global ring pointer across the guarded update.
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, re_m, span};
use super::{cs, escape};

type Text = Vec<char>;

/// `count(sub)` of `str.count`: non-overlapping occurrences.
pub fn count_sub(t: &[char], sub: &str) -> usize {
    let s = cs(sub);
    let (mut n, mut i) = (0, 0);
    while i + s.len() <= t.len() {
        if t[i..i + s.len()] == s[..] {
            n += 1;
            i += s.len();
        } else {
            i += 1;
        }
    }
    n
}

fn has(t: &[char], sub: &str) -> bool {
    count_sub(t, sub) > 0
}

fn joined(lines: Vec<Text>) -> Text {
    let mut out = vec![];
    for (k, l) in lines.iter().enumerate() {
        if k > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

/// `variants(source, name, header, rows)`: `rows` are `(marker, target_line, candidate_line)`. Outer `None`: a
/// hexadecimal digit `normalized_integer_lines` cannot read in Rust (keep the Python).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    if !(35..=65).contains(&rows.len()) {
        return Some(vec![]);
    }
    let target = joined(normalized_integer_lines(&rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect::<Vec<_>>())?);
    let witness = re(&format!(
        r"lui \$a1, %hi\(({IDENT})\)\nlw \$a1, %lo\(\1\)\(\$a1\)\naddiu \$sp, \$sp, -24\nbeqz \$a1, [^\n]+\nsw \$ra, 16\(\$sp\)\nlw \$a0, 8\(\$a1\)\nlw \$v1, 16\(\$a1\)\nslt \$v0, \$a0, \$v1"
    ))
    .search(&target, 0);
    let Some(witness) = witness else { return Some(vec![]) };
    let ring = group(&target, &witness, 1).to_vec();
    let rs: String = ring.iter().collect();
    if count_sub(&target, &format!("%hi({rs})")) != 1
        || !has(&target, "sw $a0, ($v1)")
        || !has(&target, "sw $v0, 8($a1)")
        || !has(&target, "lw $v1, ($a1)")
    {
        return Some(vec![]);
    }
    let candidate = joined(normalized_integer_lines(&rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect::<Vec<_>>())?);
    if count_sub(&candidate, &format!("%hi({rs})")) != 2 || !has(&candidate, "sw $v0, 8($a0)") {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__|__repair_ring)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    let before = &part.clean[..part.opening];
    let n: String = escape(name).iter().collect();
    let r: String = escape(&ring).iter().collect();
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re(&format!(r"\bvoid\s+{n}\s*\(\s*void\s*\)\s*$")).search(before, 0).is_none()
        || re(&format!(r"\bextern\s+void\s*\*\s*{r}\s*;")).search(before, 0).is_none()
        || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{r}\b")).search(&both, 0).is_some()
        || re(r"\b__repair_ring\b").search(header, 0).is_some()
    {
        return Some(vec![]);
    }
    // `part.end = end`: the body is read up to the brace the scan found.
    let body = &part.clean[(part.opening + 1).min(part.clean.len())..(end - 1).min(part.clean.len())];
    let Some(guard) = re(&format!(r"\bif\s*\(\s*{r}\s*!=\s*NULL\s*\)")).search(body, 0) else { return Some(vec![]) };
    let lead = &body[..guard[0].unwrap()];
    if re(&format!(r"(?:\s*(?:s32\s+{IDENT}\s*;\s*)+)\Z")).match_at(lead, 0).is_none() {
        return Some(vec![]);
    }
    let uses = re(&format!(r"\b{r}\b")).find_all(body);
    if uses.len() < 6 || re(&format!(r"\b{r}\s*=(?!=)|(?&)\s*{r}\b")).search(body, 0).is_some() {
        return Some(vec![]);
    }
    let original = &source[(part.opening + 1).min(source.len())..(end - 1).min(source.len())];
    if has(original, "/*") || has(original, "//") || has(original, "#") {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let g = start + guard[0].unwrap();
    let mut changes = vec![(start, start, cs("\n    void *__repair_ring;")), (g, g, cs(&format!("__repair_ring = {rs};\n    ")))];
    for u in &uses {
        let (a, b) = span(u, 0);
        changes.push((start + a, start + b, cs("__repair_ring")));
    }
    Some(vec![("measured_ring_global_capture".to_string(), edit(source, &changes))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_ring_global_capture.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
