//! Rust-only repair: when a `switch` arm assigns the same set of independent targets as its
//! sibling arms but in a different order (for example, m2c emitting an arm in scheduled store
//! order after IDO `as1` sank a shorter `mtc1 $zero` + `swc1` chain past two `lui + mtc1 + swc1`
//! chains), reorder that arm to match the sibling arms' assignment order and join the run onto a
//! single source line (plus a separate-line variant).
//!
//! Hypothesis (IDO 7.1 -O2, measured on `func_80313374` in `aero-fighters-assaul`, not read in the
//! compiler): IDO's `ugen` allocates float temporaries in source statement order, while `as1`
//! treats `.loc` directives between separate lines as scheduling tie-breakers/fences. When one
//! `case` arm sets one of the locals to `0.0f` (`mtc1 $zero`, 2-insn chain) alongside `lui + mtc1`
//! literals (3-insn chains), `as1` without `.loc` fences schedules the `0.0f` load and store last
//! while keeping its lower register from source order. m2c recovers the scheduled store order
//! (`sp2C, sp24, sp20, sp28`, score 30: 6 regalloc diffs); reordering to the sibling arms' order
//! (`sp2C, sp28, sp24, sp20`) on separate lines is neutral (score 30: registers match, 2-insn
//! schedule swap), and joining the reordered arm onto one line removes the `.loc` fences and
//! matches byte-for-byte (30 -> 0).
//!
//! `same_line_store_reverse` only joins a run in source order or full reverse order, so it cannot
//! reach a non-reversal permutation like moving the last statement back to position 2.
use std::collections::HashMap;

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_arm_same_line_order",
    families: &["switch_arm_same_line_order"],
    needs: &["source", "name"],
    order: 182,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "switch_arm_same_line_order";
const MIN_RUN: usize = 2;
const MAX_RUN: usize = 6;
const MAX_CHILDREN: usize = 48;

/// `LHS = RHS;` on one line: (indent, lhs, rhs).
fn assignment(line: &str) -> Option<(String, String, String)> {
    let body = line.trim_end();
    let stmt = body.trim_start();
    let indent = body[..body.len() - stmt.len()].to_string();
    if indent.is_empty() {
        return None;
    }
    let stmt = stmt.strip_suffix(';')?;
    if stmt.contains(';')
        || stmt.contains('{')
        || stmt.contains('}')
        || stmt.contains("//")
        || stmt.contains("/*")
    {
        return None;
    }
    for kw in [
        "return", "if", "while", "for", "switch", "case", "goto", "do", "else", "break",
    ] {
        if stmt.starts_with(kw)
            && !stmt[kw.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        {
            return None;
        }
    }
    let chars: Vec<char> = stmt.chars().collect();
    let mut depth = 0i32;
    for i in 0..chars.len() {
        match chars[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let prev = if i > 0 { chars[i - 1] } else { ' ' };
                let next = chars.get(i + 1).copied().unwrap_or(' ');
                if next == '=' || "=<>!+-*/%&|^".contains(prev) {
                    return None;
                }
                let lhs: String = chars[..i].iter().collect();
                let rhs: String = chars[i + 1..].iter().collect();
                let (lhs, rhs) = (lhs.trim().to_string(), rhs.trim().to_string());
                if lhs.is_empty()
                    || rhs.is_empty()
                    || rhs.contains('=')
                    || rhs.contains("++")
                    || rhs.contains("--")
                {
                    return None;
                }
                return Some((indent, lhs, rhs));
            }
            _ => {}
        }
    }
    None
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn mentions(expression: &str, target: &str) -> bool {
    let bytes = expression.as_bytes();
    expression.match_indices(target).any(|(start, _)| {
        let end = start + target.len();
        (start == 0 || !word_byte(target.as_bytes()[0]) || !word_byte(bytes[start - 1]))
            && (end == bytes.len()
                || !word_byte(target.as_bytes()[target.len() - 1])
                || !word_byte(bytes[end]))
    })
}

fn assigned_expression(lvalue: &str) -> &str {
    let bare = lvalue.trim_start_matches('(').trim_end_matches(')');
    if !bare.is_empty() && bare.bytes().all(word_byte) {
        bare
    } else {
        lvalue
    }
}

fn looks_like_call(r: &str) -> bool {
    let c: Vec<char> = r.chars().collect();
    (1..c.len()).any(|i| c[i] == '(' && (c[i - 1].is_ascii_alphanumeric() || c[i - 1] == '_'))
}

fn independent(run: &[(String, String, String)]) -> bool {
    let lhs: Vec<_> = run.iter().map(|(_, l, _)| squash(l)).collect();
    // Require distinct targets so reordering is a clean bijection.
    for i in 0..lhs.len() {
        for j in (i + 1)..lhs.len() {
            if lhs[i] == lhs[j] {
                return false;
            }
        }
    }
    for (i, l) in lhs.iter().enumerate() {
        let target = assigned_expression(l);
        if lhs
            .iter()
            .enumerate()
            .any(|(j, other)| i != j && mentions(other, target))
        {
            return false;
        }
    }
    run.iter().all(|(_, _, r)| {
        let r = squash(r);
        !lhs.iter().any(|l| mentions(&r, assigned_expression(l))) && !looks_like_call(&r)
    })
}

fn is_case_label(line: &str) -> bool {
    let t = line.trim();
    if let Some(rest) = t.strip_prefix("case") {
        rest.starts_with(char::is_whitespace) && t.ends_with(':')
    } else {
        t == "default:"
    }
}

fn is_arm_end(line: &str) -> bool {
    let t = line.trim();
    t == "break;" || t == "}" || is_case_label(line)
}

#[derive(Clone)]
struct CaseArmRun {
    start: usize,
    len: usize,
    indent: String,
    lhs_keys: Vec<String>,
    sorted_key: Vec<String>,
    stmts: Vec<String>,
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split('\n').collect();
    let parsed: Vec<Option<(String, String, String)>> = lines.iter().map(|l| assignment(l)).collect();

    // Collect every case arm that consists purely of a run of 2..=MAX_RUN independent assignments.
    let mut arms: Vec<CaseArmRun> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if !is_case_label(lines[i]) {
            i += 1;
            continue;
        }
        // Skip stacked case labels (e.g. case 1: \n case 2:).
        let mut j = i + 1;
        while j < lines.len() && (lines[j].trim().is_empty() || is_case_label(lines[j])) {
            j += 1;
        }
        let start = j;
        let mut run: Vec<(String, String, String)> = Vec::new();
        while j < lines.len() {
            if let Some(ref a) = parsed[j] {
                if !run.is_empty() && a.0 != run[0usize].0 {
                    break;
                }
                run.push(a.clone());
                j += 1;
            } else {
                break;
            }
        }
        let mut end = j;
        while end < lines.len() && lines[end].trim().is_empty() {
            end += 1;
        }
        if run.len() >= MIN_RUN
            && run.len() <= MAX_RUN
            && end < lines.len()
            && is_arm_end(lines[end])
            && independent(&run)
        {
            let lhs_keys: Vec<String> = run.iter().map(|(_, l, _)| squash(l)).collect();
            let mut sorted_key = lhs_keys.clone();
            sorted_key.sort();
            let stmts: Vec<String> = lines[start..start + run.len()]
                .iter()
                .map(|l| l.trim().to_string())
                .collect();
            arms.push(CaseArmRun {
                start,
                len: run.len(),
                indent: run[0].0.clone(),
                lhs_keys,
                sorted_key,
                stmts,
            });
        }
        i = j.max(i + 1);
    }

    // Group arms by (indent, sorted LHS set) so siblings in the same switch share a group.
    let mut groups: HashMap<(String, Vec<String>), Vec<usize>> = HashMap::new();
    for (idx, arm) in arms.iter().enumerate() {
        groups
            .entry((arm.indent.clone(), arm.sorted_key.clone()))
            .or_default()
            .push(idx);
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for (_, arm_indices) in groups {
        if arm_indices.len() < 2 {
            continue;
        }
        // Count how often each LHS order appears among the siblings; prefer majority orders first.
        let mut order_counts: Vec<(Vec<String>, usize)> = Vec::new();
        for &idx in &arm_indices {
            let ord = &arms[idx].lhs_keys;
            if let Some(entry) = order_counts.iter_mut().find(|(o, _)| o == ord) {
                entry.1 += 1;
            } else {
                order_counts.push((ord.clone(), 1));
            }
        }
        if order_counts.len() < 2 {
            continue;
        }
        order_counts.sort_by(|a, b| b.1.cmp(&a.1));

        for &idx in &arm_indices {
            let arm = &arms[idx];
            for (target_order, _) in &order_counts {
                if target_order == &arm.lhs_keys {
                    continue;
                }
                let mut reordered: Vec<String> = Vec::with_capacity(arm.len);
                for key in target_order {
                    if let Some(pos) = arm.lhs_keys.iter().position(|k| k == key) {
                        reordered.push(arm.stmts[pos].clone());
                    }
                }
                if reordered.len() != arm.len {
                    continue;
                }
                // 1. Joined onto one source line (removes IDO `.loc` scheduler fences).
                // 2. Separate lines in the sibling order.
                let joined_line = format!("{}{}", arm.indent, reordered.join(" "));
                let sep_lines: Vec<String> = reordered
                    .iter()
                    .map(|s| format!("{}{}", arm.indent, s))
                    .collect();

                for replacement in [vec![joined_line], sep_lines] {
                    if out.len() >= MAX_CHILDREN {
                        return out;
                    }
                    let mut new_lines: Vec<String> =
                        lines[..arm.start].iter().map(|s| s.to_string()).collect();
                    new_lines.extend(replacement);
                    new_lines.extend(
                        lines[arm.start + arm.len..]
                            .iter()
                            .map(|s| s.to_string()),
                    );
                    let candidate: Vec<char> = new_lines.join("\n").chars().collect();
                    if candidate != source && !out.iter().any(|(_, c)| c == &candidate) {
                        out.push((cs(FAMILY), candidate));
                    }
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_arm_same_line_order.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&src.chars().collect::<Vec<_>>(), &cs("f"))
            .into_iter()
            .map(|(_, c)| c.into_iter().collect())
            .collect()
    }

    #[test]
    fn aligns_mismatched_case_arm_to_sibling_order_on_one_line() {
        // func_80313374 in aero-fighters-assaul (IDO 7.1 -O2, score 30 -> 0)
        let src = "\
void f(int k) {
    float sp2C, sp28, sp24, sp20;
    switch (k) {
    case 3:
        sp2C = 1.0f;
        sp28 = 2.0f;
        sp24 = 3.0f;
        sp20 = 330.0f;
        break;
    case 4:
        sp2C = 4.0f;
        sp28 = 5.0f;
        sp24 = 75.0f;
        sp20 = 150.0f;
        break;
    case 7:
        sp2C = 6.0f;
        sp24 = 450.0f;
        sp20 = 270.0f;
        sp28 = 0.0f;
        break;
    }
}
";
        let out = kids(src);
        assert!(
            out.iter().any(|c| c.contains(
                "    case 7:\n        sp2C = 6.0f; sp28 = 0.0f; sp24 = 450.0f; sp20 = 270.0f;\n        break;\n"
            )),
            "expected sibling-ordered single-line case 7, got: {out:?}"
        );
    }

    #[test]
    fn skips_when_all_sibling_arms_already_agree() {
        let src = "\
void f(int k) {
    float a, b;
    switch (k) {
    case 1:
        a = 1.0f;
        b = 2.0f;
        break;
    case 2:
        a = 3.0f;
        b = 4.0f;
        break;
    }
}
";
        assert!(kids(src).is_empty());
    }

    #[test]
    fn skips_dependent_assignments() {
        let src = "\
void f(int k) {
    int a, b;
    switch (k) {
    case 1:
        a = 1;
        b = 2;
        break;
    case 2:
        b = 3;
        a = b + 1;
        break;
    }
}
";
        assert!(kids(src).is_empty());
    }
}
