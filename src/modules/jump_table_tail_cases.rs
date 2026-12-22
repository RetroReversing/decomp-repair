//! jump_table_tail_cases: case values the target's jump table sends into the tail of another arm (`s->flag = 1; break;`
//! after a call in one case), written as arms of their own holding a copy of that tail, at their place in value order.
//!
//! An SN GCC 2.8.1 `-O2` N64 script interpreter (745 instructions, a 27-entry table) sent values 1 and 3 to the
//! `j; sb` that ends case 6 (`dbg = a->fn124(a); s->flag = 1; break;`), not to the start of any arm: cross-jumping
//! (jump.c) deleted their own `s->flag = 1; break;` arms and pointed the table at the copy it kept. No label names that
//! address, so `jump_table_missing_cases` (a value beside the case that enters the same address) and
//! `jump_table_label_cases` (a value before a code label) cannot reach it, and `switch_table_labels` leaves the values
//! on the empty default arm (`case 1: default: break;`). Written as `case 1: s->flag = 1; break;` before case 2 and
//! `case 3: s->flag = 1; break;` before case 4, the table matched byte for byte, every instruction already exact; the
//! arms placed together at the top or after the last case changed the code. The target's table does not say which tail
//! (it has no addresses for statements): one child per tail the switch's arms end with, the most common first.
//! Observed on one function.
use super::csource::blank;
use super::integer_repair_support::view;
use super::jump_table_missing_cases::{labels, parse_tables, switches};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "jump_table_tail_cases",
    families: &["jump_table_tail_cases"],
    needs: &["source", "name", "tables"],
    order: 85,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "jump_table_tail_cases";
const TAILS: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn word_at(clean: &[char], i: usize, word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    clean[i..].starts_with(&w)
        && (i == 0 || !(clean[i - 1].is_ascii_alphanumeric() || clean[i - 1] == '_'))
        && clean.get(i + w.len()).is_none_or(|c| !(c.is_ascii_alphanumeric() || *c == '_'))
}

/// The statements that end the switch's own arms just before their `break;` (brace depth 1 of the switch body), as
/// written, most common first: one plain assignment or call each, no block or control statement.
fn tails(source: &[char], clean: &[char], open: usize, close: usize) -> Vec<String> {
    let mut count: BTreeMap<String, (usize, usize)> = BTreeMap::new(); // statement -> (uses, first position)
    let mut depth = 0i64;
    let mut i = open;
    while i < close {
        match clean[i] {
            '{' => depth += 1,
            '}' => depth -= 1,
            'b' if depth == 1 && word_at(clean, i, "break") => {
                let mut j = i + 5;
                while j < close && clean[j].is_whitespace() {
                    j += 1;
                }
                if clean.get(j) != Some(&';') {
                    i += 1;
                    continue;
                }
                // the statement before: back to its `;`, then to the previous `;`, `{`, `}` or label colon
                let Some(semi) = clean[open..i].iter().rposition(|c| !c.is_whitespace()).map(|p| open + p) else {
                    i += 1;
                    continue;
                };
                if clean[semi] != ';' {
                    i += 1;
                    continue;
                }
                let start = clean[open..semi].iter().rposition(|c| matches!(c, ';' | '{' | '}' | ':')).map_or(open, |p| open + p + 1);
                let text = st(&clean[start..semi]);
                let plain = text.trim();
                let control = ["if", "else", "for", "while", "do", "return", "switch", "case", "default", "goto", "break", "continue"]
                    .iter()
                    .any(|w| plain.starts_with(w) && plain[w.len()..].starts_with(|c: char| !c.is_ascii_alphanumeric() && c != '_'));
                if !plain.is_empty() && !control && (plain.contains('=') || plain.contains('(')) && !plain.contains("==") {
                    let written: String = st(&source[start..semi + 1]).trim().to_string();
                    let entry = count.entry(written).or_insert((0, start));
                    entry.0 += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let mut ranked: Vec<(String, (usize, usize))> = count.into_iter().collect();
    ranked.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.1 .1.cmp(&b.1 .1)));
    ranked.into_iter().take(TAILS).map(|(t, _)| t).collect()
}

/// Runs of two or more plain statements that end a block, however deep, from which control only reaches the switch's
/// `break;`: cross-jumping keeps one copy of a run two arms end with and points a table entry at it (1 -> 0: four
/// stores ending a nested `else` of one case and an `else if` of another). Most common first.
fn tail_runs(source: &[char], clean: &[char], open: usize, close: usize) -> Vec<Vec<String>> {
    let skip_space = |mut i: usize| {
        while i < close && clean[i].is_whitespace() {
            i += 1;
        }
        i
    };
    let block_end = |at: usize| super::pattern_repairs::close(clean, at, '{', '}');
    // Past the closing brace at `brace`, its `else` chain and any enclosing blocks, is the next statement `break;`?
    let falls_to_break = |brace: usize| {
        let mut i = skip_space(brace + 1);
        loop {
            if i < close && word_at(clean, i, "else") {
                let Some(from) = clean[i..close].iter().position(|&c| c == '{').map(|p| i + p) else { return false };
                let Some(end) = block_end(from) else { return false };
                i = skip_space(end);
            } else if clean.get(i) == Some(&'}') {
                i = skip_space(i + 1);
            } else {
                return i < close && word_at(clean, i, "break");
            }
        }
    };
    // The plain statements just before `end`, first to last.
    let run_before = |end: usize| {
        let mut run: Vec<String> = vec![];
        let mut stop = end;
        loop {
            let Some(semi) = clean[open..stop].iter().rposition(|c| !c.is_whitespace()).map(|p| open + p) else { break };
            if clean[semi] != ';' {
                break;
            }
            let start = clean[open..semi].iter().rposition(|c| matches!(c, ';' | '{' | '}' | ':')).map_or(open, |p| open + p + 1);
            let text = st(&clean[start..semi]);
            let plain = text.trim();
            let word: String = plain.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            if plain.is_empty() || ["if", "else", "for", "while", "do", "return", "switch", "case", "default", "goto", "break", "continue"].contains(&word.as_str()) {
                break;
            }
            run.push(st(&source[start..semi + 1]).trim().to_string());
            stop = start;
        }
        run.reverse();
        run
    };
    let mut count: Vec<(Vec<String>, usize)> = vec![];
    let mut depth = 0i64;
    for i in open..close {
        let end = match clean[i] {
            '{' => {
                depth += 1;
                continue;
            }
            '}' => {
                depth -= 1;
                (depth >= 1 && falls_to_break(i)).then_some(i)
            }
            'b' if depth == 1 && word_at(clean, i, "break") => Some(i),
            _ => None,
        };
        let Some(end) = end else { continue };
        let run = run_before(end);
        if run.len() < 2 {
            continue;
        }
        // What two arms share is the end of each run, not the whole of it.
        for from in 0..=run.len() - 2 {
            let suffix = run[from..].to_vec();
            match count.iter_mut().find(|(r, _)| *r == suffix) {
                Some(found) => found.1 += 1,
                None => count.push((suffix, 1)),
            }
        }
    }
    // Only a run that ends two or more places was there to be shared.
    count.retain(|(_, n)| *n >= 2);
    count.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.len().cmp(&a.0.len())));
    count.into_iter().take(TAILS).map(|(r, _)| r).collect()
}

/// The labels (`case N:` and `default:`) that open arms whose only statement is `break;`: value -> the label's span.
fn empty_arm_labels(clean: &[char], close: usize, have: &BTreeMap<i64, usize>) -> BTreeMap<i64, (usize, usize)> {
    let mut out = BTreeMap::new();
    for (&v, &line) in have {
        let Some(at) = clean[line..close].iter().position(|c| !c.is_whitespace()).map(|p| line + p) else { continue };
        let Some(colon) = clean[at..close].iter().position(|&c| c == ':').map(|p| at + p) else { continue };
        // skip the labels after it, then the next statement must be `break;`
        let mut j = colon + 1;
        loop {
            while j < close && clean[j].is_whitespace() {
                j += 1;
            }
            if word_at(clean, j, "case") || word_at(clean, j, "default") {
                match clean[j..close].iter().position(|&c| c == ':') {
                    Some(p) => j += p + 1,
                    None => break,
                }
                continue;
            }
            break;
        }
        if word_at(clean, j, "break") && clean[j + 5..close].iter().find(|c| !c.is_whitespace()) == Some(&';') {
            // the whole line goes when the label is alone on it
            let end = clean[colon + 1..close].iter().position(|&c| c == '\n').map_or(colon + 1, |p| colon + 2 + p);
            let alone = clean[colon + 1..end].iter().all(|c| c.is_whitespace());
            // otherwise the label and the blanks after it, so `case 1: default:` keeps `default:` where the label was
            let after = colon + 1 + clean[colon + 1..close].iter().take_while(|c| **c == ' ' || **c == '\t').count();
            out.insert(v, if alone { (line, end) } else { (at, after) });
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], tables: &[(i64, Vec<i64>)]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let mut out: Vec<(String, Text)> = vec![];
    for (open, close) in switches(&clean, part.opening + 1, part.end.saturating_sub(1)) {
        let Some(have) = labels(&clean, open, close) else { continue };
        if have.is_empty() {
            continue;
        }
        let empty = empty_arm_labels(&clean, close, &have);
        for (low, targets) in tables {
            let high = low + targets.len() as i64 - 1;
            if !have.keys().all(|v| *low <= *v && *v <= high) {
                continue;
            }
            // addresses an arm with code enters: a value going there is `jump_table_missing_cases`' to add
            let entered: BTreeSet<i64> = have.keys().filter(|v| !empty.contains_key(v)).map(|v| targets[(v - low) as usize]).collect();
            // values sent somewhere no arm with code starts, grouped by address; an address only one value reaches is
            // its own arm or the default's, and a tail shared by cross-jumping is reached by at least two values
            let mut groups: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
            for (k, &addr) in targets.iter().enumerate() {
                let v = low + k as i64;
                if (!have.contains_key(&v) || empty.contains_key(&v)) && !entered.contains(&addr) {
                    groups.entry(addr).or_default().push(v);
                }
            }
            let runs = tail_runs(source, &clean, open, close);
            // One value alone is its own arm or the default's, unless the tail it would copy is a run of statements.
            groups.retain(|_, vs| vs.len() >= 2 || !runs.is_empty());
            if groups.is_empty() {
                continue;
            }
            let kept: BTreeMap<i64, usize> = have.iter().filter(|(v, _)| !empty.contains_key(v)).map(|(v, l)| (*v, *l)).collect();
            let label_indent = |line: usize| -> String { clean[line..].iter().take_while(|c| **c == ' ' || **c == '\t').collect() };
            let Some(&first_line) = kept.values().min() else { continue };
            let ind = label_indent(first_line);
            let single = tails(source, &clean, open, close);
            let joiner = format!("\n{ind}    ");
            let runs: Vec<String> = runs.iter().map(|run| run.join(&joiner)).collect();
            for (tail, of_one) in single.into_iter().map(|t| (t, false)).chain(runs.into_iter().map(|t| (t, true))) {
                for (_, values) in groups.iter().filter(|(_, vs)| of_one || vs.len() >= 2) {
                    // insertions: before the line of the smallest kept label above each value (the switch's last line
                    // when none), several values meeting at one place sharing one arm
                    let mut at: BTreeMap<usize, Vec<i64>> = BTreeMap::new();
                    let end_line = clean[..close].iter().rposition(|&c| c == '\n').map_or(close, |p| p + 1);
                    for &v in values {
                        let place = kept.range(v + 1..).next().map_or(end_line, |(_, &line)| line);
                        at.entry(place).or_default().push(v);
                    }
                    let mut edits: Vec<(usize, usize, String)> = vec![];
                    for (&place, vs) in &at {
                        let labels: String = vs.iter().map(|v| format!("{ind}case {v}:\n")).collect();
                        edits.push((place, place, format!("{labels}{ind}    {tail}\n{ind}    break;\n")));
                    }
                    for v in values {
                        if let Some(&(s, e)) = empty.get(v) {
                            edits.push((s, e, String::new()));
                        }
                    }
                    edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
                    let mut text = source.to_vec();
                    for (s, e, r) in edits {
                        text.splice(s..e, r.chars());
                    }
                    if text != source && !out.iter().any(|(_, t)| *t == text) {
                        out.push((FAMILY.to_string(), text));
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
        "jump_table_tail_cases.variants" => {
            let tables = if a.len() > 2 { parse_tables(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &tables), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str, tables: &[(i64, Vec<i64>)]) -> Vec<String> {
        variants(&cs(src), &cs("f"), tables).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(S *s, A *a) {\n    switch (s->type) {\n    case 2:\n        g(a);\n        s->flag = 1;\n        break;\n    case 4:\n        s->dbg = h(a);\n        s->flag = 1;\n        break;\n    case 5:\n        if (k(a)) s->flag = 1;\n        break;\n    case 6:\n        s->flag = 1;\n        s->state = 0;\n        break;\n    case 1:\n    default:\n        break;\n    }\n}\n";
    const SAME_LINE: &str = "void f(S *s, A *a) {\n    switch (s->type) {\n    case 2:\n        g(a);\n        s->flag = 1;\n        break;\n    case 4:\n        s->dbg = h(a);\n        s->flag = 1;\n        break;\n    case 5:\n        k(a);\n        break;\n    case 6:\n        s->state = 0;\n        break;\n    case 1: default:\n        break;\n    }\n}\n";

    // 1 and 3 go to case 4's `s->flag = 1; break;` (0x150), 2 -> 0x100, 4 -> 0x140, 5 -> 0x160, 6 -> 0x180
    fn table() -> Vec<(i64, Vec<i64>)> {
        vec![(1, vec![0x150, 0x100, 0x150, 0x140, 0x160, 0x180])]
    }

    #[test]
    fn values_sent_into_a_shared_tail_get_arms_of_their_own_in_value_order() {
        let k = kids(SRC, &table());
        let c = k.first().expect("a child");
        assert!(c.contains("    switch (s->type) {\n    case 1:\n        s->flag = 1;\n        break;\n    case 2:\n"), "{c}");
        assert!(c.contains("        break;\n    case 3:\n        s->flag = 1;\n        break;\n    case 4:\n"), "{c}");
        // the value leaves the empty default arm
        assert!(c.contains("\n    default:\n        break;\n    }\n") && !c.contains("case 1:\n    default:"), "{c}");
    }

    #[test]
    fn a_label_sharing_its_line_with_default_leaves_default_in_place() {
        let k = kids(SAME_LINE, &table());
        assert!(k[0].contains("        break;\n    default:\n        break;\n    }\n"), "{}", k[0]);
    }

    #[test]
    fn one_child_per_tail_most_common_first() {
        let k = kids(SRC, &table());
        assert!(k.len() >= 2, "{k:?}");
        assert!(k[0].contains("    case 1:\n        s->flag = 1;\n"), "{}", k[0]);
        assert!(k.iter().any(|c| c.contains("    case 1:\n        s->state = 0;\n")), "{k:?}");
        // a condition (`if (k(a)) s->flag = 1;`) is no tail
        assert!(!k.iter().any(|c| c.contains("case 1:\n        if")), "{k:?}");
    }

    #[test]
    fn nothing_when_the_table_sends_each_value_to_an_arm_start() {
        // 1 and 3 to case 2's entry: `jump_table_missing_cases` adds them beside it
        assert!(kids(SRC, &[(1, vec![0x100, 0x100, 0x100, 0x140, 0x160, 0x180])]).is_empty());
        // a single stray value is the default's or its own arm's
        assert!(kids(SRC, &[(1, vec![0x150, 0x100, 0x190, 0x140, 0x160, 0x180])]).is_empty());
    }

    #[test]
    fn one_value_sent_to_a_run_that_ends_nested_blocks_gets_an_arm_holding_the_run() {
        let src = "void f(S *s) {\n    switch (s->type) {\n    case 1:\n        if (s->x) {\n            g();\n        } else {\n            s->a = 0;\n            s->b = 4;\n        }\n        break;\n    case 3:\n        h();\n        s->a = 0;\n        s->b = 4;\n        break;\n    }\n}\n";
        let k = kids(src, &[(1, vec![0x100, 0x140, 0x180])]);
        assert!(k.iter().any(|c| c.contains("    case 2:\n        s->a = 0;\n        s->b = 4;\n        break;\n    case 3:")), "{k:?}");
    }
}
