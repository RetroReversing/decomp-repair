//! measured_ido_index_update.py: IDO's repeated index and registered owner for a final update, recovered from a target
//! and candidate assembly pair (`rows` are `(address, target_line, candidate_line)` triples; a missing side is empty).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, re_m, span, IDENT};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

const NUM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `' '.join(line.split())`.
fn squeeze(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn joined(rows: &[(Text, Text)], side: usize) -> Text {
    let mut out: Text = vec![];
    let mut first = true;
    for r in rows {
        let line = if side == 0 { &r.0 } else { &r.1 };
        if line.is_empty() {
            continue;
        }
        if !first {
            out.push('\n');
        }
        first = false;
        out.extend(squeeze(line));
    }
    out
}

/// `variants(source, name, header, rows)`: at most one child.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text)]) -> Vec<(String, Text)> {
    let target = joined(rows, 0);
    let candidate = joined(rows, 1);
    let target_index = re(&format!(
        r"lw \$t7, ({NUM})\(\$sp\)\nlw \$t9, ({NUM})\(\$t7\)\nsll \$t6, \$t9, 2\naddu \$t6, \$t6, \$t9\nsll \$t6, \$t6, 3\naddu \$t0, \$t7, \$t6\nsw \$t9, "
    ));
    let candidate_index = re(&format!(
        r"lw \$t7, ({NUM})\(\$sp\)\nlw \$s0, ({NUM})\(\$t7\)\nlw \$t9, \1\(\$sp\)\nsll \$t6, \$s0, 2\naddu \$t6, \$t6, \$s0\nsll \$t6, \$t6, 3\naddu \$t0, \$t9, \$t6\nsw \$s0, "
    ));
    let target_update = re(&format!(
        r"lw \$s0, ({NUM})\(\$sp\)\nlw \$t3, ({NUM})\(\$s0\)\naddiu \$t5, \$t3, 1\nsw \$t5, \2\(\$s0\)"
    ));
    let candidate_update = re(&format!(
        r"lw \$t3, ({NUM})\(\$sp\)\nlw \$t5, ({NUM})\(\$t3\)\naddiu \$t8, \$t5, 1\nsw \$t8, \2\(\$t3\)"
    ));
    let pairs: [(&Regex, &Text); 4] =
        [(&target_index, &target), (&candidate_index, &candidate), (&target_update, &target), (&candidate_update, &candidate)];
    let mut evidence: Vec<(Text, Text)> = vec![];
    for (rx, t) in pairs {
        let Some(m) = rx.search(t, 0) else { return vec![] };
        evidence.push((group(t, &m, 1).to_vec(), group(t, &m, 2).to_vec()));
    }
    if evidence[1..].iter().any(|e| *e != evidence[0]) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let body = part.body();
    let pattern = re(&format!(
        r"({IDENT})\s*=\s*({IDENT})\s*->\s*({IDENT})\s*;\s*\2\s*->\s*({IDENT})\s*\[\s*\1\s*\]\s*\.\s*({IDENT})\s*=\s*\1\s*;"
    ));
    let matches = pattern.find_all(body);
    if matches.len() != 1 {
        return vec![];
    }
    let m = &matches[0];
    let st = |k: usize| -> String { group(body, m, k).iter().collect() };
    let (temp, owner, count, array, member) = (st(1), st(2), st(3), st(4), st(5));
    let Some(decl) = re(&format!(r"\bregister\s+s32\s+{temp}\s*;")).search(body, 0) else { return vec![] };
    if re(&format!(r"\b{temp}\b")).find_all(body).len() != 4 {
        return vec![];
    }
    let signature = re(&format!(r"\b({IDENT})\s*\*\s*{owner}\b")).search(&part.clean[..part.opening], 0);
    let update = re(&format!(r"\b{owner}\s*->\s*{count}\s*\+=\s*1\s*;")).find_all(body);
    let (m0, m1) = span(m, 0);
    let Some(signature) = signature else { return vec![] };
    if update.len() != 1 || span(&update[0], 0).0 <= m1 {
        return vec![];
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re_m(&format!(r"^\s*#\s*define\s+(?:{owner}|{count}|{temp})\b")).search(&both, 0).is_some() {
        return vec![];
    }
    if re(&format!(r"\bvolatile\b[^;{{}}]*\b{count}\b")).search(header, 0).is_some() {
        return vec![];
    }
    let tmp = "__repair_owner";
    if re(&format!(r"\b{tmp}\b")).search(&both, 0).is_some() {
        return vec![];
    }
    let base = part.opening + 1;
    let (u0, u1) = span(&update[0], 0);
    for (a, b) in [(m0, m1), (u0, u1)] {
        let piece: String = source[(base + a).min(source.len())..(base + b).min(source.len())].iter().collect();
        if piece.contains("/*") || piece.contains("//") {
            return vec![];
        }
    }
    let ty: String = group(&part.clean[..part.opening], &signature, 1).iter().collect();
    let replacement = format!("{owner}->{array}[{owner}->{count}].{member} = {owner}->{count};");
    let (d0, d1) = span(&decl, 0);
    let edits = vec![
        (base + d0, base + d1, chars(&format!("register {ty} *{tmp};"))),
        (base + m0, base + m1, chars(&replacement)),
        (base + u0, base + u1, chars(&format!("{tmp} = {owner};\n    {tmp}->{count} += 1;"))),
    ];
    vec![("measured_ido_index_update".to_string(), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_ido_index_update.variants" => {
            let side = |x: &str| if x == "none" { vec![] } else { text(x) };
            let rows: Vec<(Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let it = items(r);
                    (side(it[1]), side(it[2]))
                })
                .collect();
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
