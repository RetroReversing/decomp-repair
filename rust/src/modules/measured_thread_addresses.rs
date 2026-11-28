//! measured_thread_addresses.py: recover independently relocated queue and stack addresses in a thread setup.
//!
//! `variants(source, name, header, rows, resolve)` takes `resolve`, a Python callable (symbol -> address or `None`),
//! as a closure. The wire stand-in (the generator's WRAPPERS) is `dict(table).get`: `table` is a list of
//! `[symbol, address]` pairs, a symbol absent from it answers `None`.
use super::csource::blank;
use super::fmt::*;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, slice, Edit};
use super::wave5_l_util::Text;
use super::{cs, escape};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn lines_of(lines: &[Text]) -> Option<Vec<Text>> {
    normalized_integer_lines(lines)
}

/// `variants(source, name, header, rows, resolve)`. `None`: a literal Python's `int` reads differently (keep the Python).
pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    rows: &[(Text, Text, Text)],
    resolve: &dyn Fn(&[char]) -> Option<i128>,
) -> Option<Vec<(String, Text)>> {
    if rows.len() != 32 {
        return Some(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = lines_of(&lefts)?.join(&'\n');
    let target_re = re(&format!(
        r"lui \$a0, %hi\(({IDENT})\)\naddiu \$a0, \$a0, %lo\(\1\)\nlui \$a1, %hi\(({IDENT})\)\naddiu \$a1, \$a1, %lo\(\2\)\naddiu \$a2, \$zero, 1\nsw \$ra, \d+\(\$sp\)\njal ({IDENT})\nsw \$s0, \d+\(\$sp\)\nlui \$s0, %hi\([^\n]+\)\naddiu \$s0, \$s0, %lo\([^\n]+\)\nmove \$a0, \$s0\naddiu \$a1, \$zero, 10\nlui \$a2, %hi\(({IDENT})\)\naddiu \$a2, \$a2, %lo\(\4\)\nlui \$v0, %hi\(({IDENT})\)\naddiu \$v0, \$v0, %lo\(\5\)\nsw \$v0, 16\(\$sp\)\naddiu \$v0, \$zero, 127\nmove \$a3, \$zero\njal ({IDENT})\nsw \$v0, 20\(\$sp\)\njal ({IDENT})\nmove \$a0, \$s0"
    ));
    let Some(hit) = target_re.search(&target, 0) else { return Some(vec![]) };
    let (queue, messages, createqueue, entry, stack, createthread, start) = (
        group(&target, &hit, 1).to_vec(),
        group(&target, &hit, 2).to_vec(),
        group(&target, &hit, 3).to_vec(),
        group(&target, &hit, 4).to_vec(),
        group(&target, &hit, 5).to_vec(),
        group(&target, &hit, 6).to_vec(),
        group(&target, &hit, 7).to_vec(),
    );
    let mut m_line = cs("lui $a1, %hi(");
    m_line.extend_from_slice(&messages);
    m_line.push(')');
    let mut s_line = cs("lui $v0, %hi(");
    s_line.extend_from_slice(&stack);
    s_line.push(')');
    let (mut has_m, mut has_s) = (false, false);
    for (tag, left, right) in rows {
        if tag == &cs(" ") {
            continue;
        }
        let pair = lines_of(&[left.clone(), right.clone()])?;
        if pair[1].is_empty() {
            has_m |= pair[0] == m_line;
            has_s |= pair[0] == s_line;
        }
    }
    if !has_m || !has_s {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    part.end = end;
    let body = part.body();
    let draft_re = re(&format!(
        r"({IDENT})\(\(char \*\)&({IDENT}) \+ ({NUMBER}), (\(char \*\)&({IDENT}) \+ ({NUMBER})), 1\);\s*({IDENT}) = \(char \*\)&({IDENT}) \+ ({NUMBER});\s*({IDENT})\(\7, 0xA, &({IDENT}), 0, (\(char \*\)&({IDENT}) \+ ({NUMBER})), 0x7F\);\s*({IDENT})\(\7\);"
    ));
    let Some(d) = draft_re.search(body, 0) else { return Some(vec![]) };
    let g = |k: usize| group(body, &d, k).to_vec();
    if g(1) != createqueue || g(10) != createthread || g(15) != start || g(11) != entry || messages == stack {
        return Some(vec![]);
    }
    for (base_g, off_g, actual) in [(2usize, 3usize, &queue), (5, 6, &messages), (13, 14, &stack)] {
        let Some(base) = resolve(&g(base_g)) else { return Some(vec![]) };
        let off = integer(&g(off_g))?;
        if Some(base + off) != resolve(actual) {
            return Some(vec![]);
        }
    }
    let mut context = part.clean.clone();
    context.extend(blank(header));
    let mut additions: Text = vec![];
    for symbol in [&messages, &stack] {
        if re(&format!(r"\b{}\b", esc(symbol))).search(&context, 0).is_some() {
            if re(&format!(r"\bextern char {}\[\];", esc(symbol))).search(&context, 0).is_none() {
                return Some(vec![]);
            }
        } else {
            additions.extend(cs(&format!("extern char {}[];\n", st(symbol))));
        }
    }
    let head = slice(&part.clean, 0, part.opening);
    let sig = re(&format!(r"\bvoid\s+{}\(void\)\s*$", esc(name)));
    let Some(signature) = sig.search(head, 0) else { return Some(vec![]) };
    let origin = part.opening + 1;
    let mut changes: Vec<Edit> = vec![];
    for (gi, symbol) in [(4usize, &messages), (12, &stack)] {
        let mut t = cs("(char *)&");
        t.extend_from_slice(symbol);
        changes.push((origin + d[2 * gi].unwrap(), origin + d[2 * gi + 1].unwrap(), t));
    }
    if !additions.is_empty() {
        additions.push('\n');
        changes.push((signature[0].unwrap(), signature[0].unwrap(), additions));
    }
    Some(vec![("measured_thread_symbol_addresses".to_string(), edit(source, &changes))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "measured_thread_addresses.variants" => {
            let table: Vec<(Text, i128)> = items(a[4])
                .iter()
                .map(|p| {
                    let kv = items(p);
                    (text(kv[0]), kv[1].parse::<i128>().unwrap())
                })
                .collect();
            let resolve = |sym: &[char]| table.iter().find(|(k, _)| k == sym).map(|(_, v)| *v);
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &super::wave5_l_util::rows(a[3]), &resolve) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
