//! Rust-only repair: an `else { goto L; }` that m2c shared with another arm's `L: x = k;`, written as the statement
//! itself, with the labelled `if`/`else` optionally turned around.
//!
//! A pair of steppers (`if (n != 0) n--; else n = 1;` and `if (n != 0) n = 0; else n = 1;`) compiles to one shared
//! store of 1, and m2c writes the first arm's `else` as a `goto` into the second. Compiled back, the goto keeps the
//! store where m2c put it, and the branch around it comes out the other way round. In a 5,800-instruction N64 menu
//! handler (SN GCC 2.8.1) writing the store in both arms and the second test as `if (n == 0) n = 1; else n = 0;`
//! took the judge from 9660 to 9425 (and an earlier pair of the same shape matched its region).
//!
//! The label must stand alone at the head of the last arm of an `if (C) { ... } else { L: S }`, S a single
//! expression statement, and be the target of exactly one `goto L;`, itself the whole of its arm.
//! S may set a local of the labelled arm's own block (per-arm splits make those); the copy then sets what the
//! goto's sibling arm sets last.
//! Children: the goto replaced by S and the label dropped; that and the labelled `if` inverted (`!C`, arms swapped).
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, negate, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_arm_statement_copy",
    families: &["goto_arm_statement_copy"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "goto_arm_statement_copy";

fn text(slice: &[char]) -> String {
    slice.iter().collect()
}

/// The `{` matching the `}` at `close_at`, scanning back.
fn open_of(clean: &[char], close_at: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = close_at;
    while i > 0 {
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// The statement as it can stand at `at`: itself, or, when the local it sets is declared only in blocks that do not
/// reach `at`, setting what the other arm of the `if` whose `else` starts before `at` sets last.
fn in_scope(clean: &[char], statement: &str, at: usize, opening: usize) -> Option<String> {
    let Some((left, right)) = statement.split_once('=') else { return Some(statement.to_string()) };
    let local = left.trim();
    if local.is_empty() || !local.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()) || right.starts_with('=') {
        return Some(statement.to_string());
    }
    let declaration = re(&format!(r"(?<=[;{{}}])\s*(?!return\b|goto\b)[A-Za-z_]\w*[\s*]+{local}\s*(?:\[[^\]]*\]\s*)?[;=]"));
    let found = finditer(&declaration, clean, opening, clean.len());
    let reaches = |m: &Vec<Option<usize>>| {
        let from = m[0].unwrap();
        let Some(block) = open_of(clean, from) else { return true };
        block < at && close(clean, block, '{', '}').is_none_or(|end| at < end)
    };
    if found.is_empty() || found.iter().any(reaches) {
        return Some(statement.to_string());
    }
    if finditer(&re(&format!(r"\b{local}\b")), &cs(right), 0, right.chars().count()).len() > 0 {
        return None;
    }
    // `if (C) { ...; W = k; } else { goto L; }`, `at` being the goto's `{`.
    let before: String = clean[opening..at].iter().collect();
    let arm = before.trim_end().strip_suffix("else")?.trim_end().strip_suffix('}')?.trim_end();
    let last = arm.strip_suffix(';')?.rsplit([';', '{', '}']).next()?;
    let (other, value) = last.split_once('=')?;
    let other = other.trim();
    let plain = !other.is_empty() && other.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()) && !value.starts_with('=');
    plain.then(|| format!("{other} ={right}"))
}

/// Where control goes on from `at`, the end of a statement: past the braces that close an `if` or `else` arm and the
/// `else` arms not taken, to the first thing left to run (or the end of a loop, a `switch` or a plain block).
fn runs_on(clean: &[char], mut at: usize) -> usize {
    let head = re(r"\s*else\b[^{};]*\{");
    loop {
        while at < clean.len() && clean[at].is_whitespace() {
            at += 1;
        }
        if at >= clean.len() {
            return at;
        }
        if clean[at] == '}' {
            let Some(open) = open_of(clean, at) else { return at };
            let before: String = clean[..open].iter().collect();
            let word = before.trim_end();
            if !(word.ends_with("else") || word.ends_with(')') && opened_by_if(clean, word.chars().count() - 1)) {
                return at;
            }
            at += 1;
        } else if let Some(m) = head.match_at(clean, at) {
            let Some(end) = close(clean, m[1].unwrap() - 1, '{', '}') else { return at };
            at = end;
        } else {
            return at;
        }
    }
}

/// Whether the goto's arm, left at `a`, runs what the labelled arm, left at `b`, runs: both reach one place, through
/// the same statements once the local the labelled statement sets (`theirs`) is read as the one the copy sets.
fn same_rest(clean: &[char], mut a: usize, mut b: usize, theirs: &str, ours: &str) -> bool {
    let plain = re(r"[^;{}:]*;");
    let renamed = re(&format!(r"\b{theirs}\b"));
    loop {
        (a, b) = (runs_on(clean, a), runs_on(clean, b));
        if a == b {
            return true;
        }
        let (Some(first), Some(second)) = (plain.match_at(clean, a), plain.match_at(clean, b)) else { return false };
        let (first, second): (String, String) = (clean[a..first[1].unwrap()].iter().collect(), clean[b..second[1].unwrap()].iter().collect());
        (a, b) = (a + first.chars().count(), b + second.chars().count());
        let mut expected = cs(&second);
        for found in finditer(&renamed, &cs(&second), 0, second.chars().count()).iter().rev() {
            expected.splice(found[0].unwrap()..found[1].unwrap(), cs(ours));
        }
        if cs(&first) != expected || first.trim_start().starts_with("goto") {
            return false;
        }
    }
}

/// Whether the `)` at `paren` closes the condition of an `if`.
fn opened_by_if(clean: &[char], paren: usize) -> bool {
    let mut depth = 0;
    let mut i = paren + 1;
    while i > 0 {
        i -= 1;
        match clean[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return clean[..i].iter().collect::<String>().trim_end().ends_with("if");
                }
            }
            _ => {}
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = blank(&part.clean);
    let clean = &clean;
    // `else {` + label + one statement + `}`.
    let shape = re(r"\belse\s*\{\s*([A-Za-z_]\w*)\s*:(?!:)\s*([^;{}:]*;)\s*\}");
    let if_head = re(r"\bif\s*\(");
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for m in finditer(&shape, clean, part.opening + 1, part.end) {
        let label = text(group(clean, &m, 1));
        let statement = text(group(&part.source, &m, 2));
        if statement.trim_start().starts_with("goto") || statement.trim_start().starts_with("return") {
            continue;
        }
        let (else_at, label_at) = (m[0].unwrap(), m[2].unwrap());
        // The label and its colon, with the line break after it.
        let mut label_end = clean[m[3].unwrap()..].iter().position(|&c| c == ':').unwrap() + m[3].unwrap() + 1;
        if clean.get(label_end) == Some(&'\n') {
            label_end += 1;
        }
        let goto_re = re(&format!(r"\{{\s*goto\s+{label}\s*;\s*\}}"));
        let gotos = finditer(&goto_re, clean, part.opening + 1, part.end);
        let all_gotos = finditer(&re(&format!(r"\bgoto\s+{label}\s*;")), clean, part.opening + 1, part.end);
        if gotos.len() != 1 || all_gotos.len() != 1 {
            continue;
        }
        let (g_start, g_end) = (gotos[0][0].unwrap(), gotos[0][1].unwrap());
        // `{ goto L; }` -> `{ S }`, keeping the goto's own line layout.
        let goto_text = text(&part.source[g_start..g_end]);
        let goto_at = goto_text.find("goto").unwrap();
        let goto_stop = goto_text.find(';').unwrap() + 1;
        let Some(statement) = in_scope(clean, statement.trim(), g_start, part.opening) else { continue };
        // the goto's arm must run on as the labelled statement does
        let local = |t: &str| t.split_once('=').map_or("", |(l, _)| l.trim()).to_string();
        let (theirs, ours) = (local(text(group(clean, &m, 2)).trim()), local(&statement));
        let theirs = if theirs.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()) && !theirs.is_empty() { theirs } else { "__none".into() };
        let ours = if theirs == "__none" { theirs.clone() } else { ours };
        if !same_rest(clean, g_end, m[1].unwrap(), &theirs, &ours) {
            continue;
        }
        let replaced = format!("{}{}{}", &goto_text[..goto_at], statement, &goto_text[goto_stop..]);
        let base: Vec<Edit> = vec![(g_start, g_end, cs(&replaced)), (label_at, label_end, vec![])];
        let first = edit(source, &base);
        if first != source && seen.insert(first.clone()) {
            out.push((cs(FAMILY), first));
        }
        // The `if (C) { T } else` before this `else`: invert it.
        let before = clean[..else_at].iter().rposition(|c| !c.is_whitespace());
        let Some(then_close) = before.filter(|&i| clean[i] == '}') else { continue };
        let Some(then_open) = open_of(clean, then_close) else { continue };
        let head_end = clean[..then_open].iter().rposition(|c| !c.is_whitespace());
        let Some(paren_close) = head_end.filter(|&i| clean[i] == ')') else { continue };
        let Some(if_match) = finditer(&if_head, clean, part.opening + 1, paren_close).into_iter().last() else { continue };
        let paren_open = if_match[1].unwrap() - 1;
        if close(clean, paren_open, '(', ')') != Some(paren_close + 1) && close(clean, paren_open, '(', ')') != Some(paren_close) {
            continue;
        }
        let condition = &part.source[paren_open + 1..paren_close];
        let Some(inverse) = negate(condition) else { continue };
        let else_close = m[1].unwrap() - 1;
        let then_body = text(&part.source[then_open + 1..then_close]);
        let else_body = text(&part.source[label_end..else_close]);
        let else_lead = text(&part.source[clean[..label_at].iter().rposition(|&c| c == '{').unwrap() + 1..label_at]);
        let mut swapped = cs("(");
        swapped.extend(inverse);
        swapped.extend(cs(&format!(") {{{}{}}} else {{{}}}", else_lead, else_body, then_body)));
        let mut edits = vec![(g_start, g_end, cs(&replaced))];
        edits.push((paren_open, else_close + 1, swapped));
        let second = edit(source, &edits);
        if second != source && seen.insert(second.clone()) {
            out.push((cs(FAMILY), second));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_arm_statement_copy.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(void) {\n    if (a & 1) {\n        if (n != 0) {\n            n -= 1;\n        } else {\n            goto L1;\n        }\n    } else if (a & 2) {\n        if (n != 0) {\n            n = 0;\n        } else {\nL1:\n            n = 1;\n        }\n    }\n}\n";

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn copies_the_statement_and_inverts_the_labelled_if() {
        let out = texts(SOURCE);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], "void f(void) {\n    if (a & 1) {\n        if (n != 0) {\n            n -= 1;\n        } else {\n            n = 1;\n        }\n    } else if (a & 2) {\n        if (n != 0) {\n            n = 0;\n        } else {\n            n = 1;\n        }\n    }\n}\n");
        assert_eq!(out[1], "void f(void) {\n    if (a & 1) {\n        if (n != 0) {\n            n -= 1;\n        } else {\n            n = 1;\n        }\n    } else if (a & 2) {\n        if (n == 0) {\n            n = 1;\n        } else {\n            n = 0;\n        }\n    }\n}\n");
    }

    #[test]
    fn a_local_of_the_labelled_arm_becomes_the_other_arms() {
        let source = "void f(void) {\n    int v;\n    if (p) {\n        if (a) { v = 3; } else { goto L; }\n        g = v;\n    } else {\n        char w;\n        if (a) { w = 3; } else {\nL:\n            w = d;\n        }\n        g = w;\n    }\n}\n";
        let out = texts(source);
        assert!(out[0].contains("if (a) { v = 3; } else { v = d; }"), "{}", out[0]);
    }

    #[test]
    fn leaves_a_goto_with_code_left_to_run_after_it() {
        let more = SOURCE.replace("            goto L1;\n        }\n", "            goto L1;\n        }\n        goto top;\n");
        assert!(texts(&more).is_empty());
    }

    #[test]
    fn leaves_shared_or_complex_targets() {
        // Two gotos to the label: it is a real join.
        let two = SOURCE.replace("    }\n}\n", "    }\n    if (b) { goto L1; }\n}\n");
        assert!(texts(&two).is_empty());
        // A goto that is not the whole arm.
        assert!(texts(&SOURCE.replace("            goto L1;", "            x = 2;\n            goto L1;")).is_empty());
    }
}
