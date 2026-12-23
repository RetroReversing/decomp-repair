//! identical_statement_comove.py: the same one-line statement moved the same way in every run that has it. Complete.
//!
//! Added since: a statement only passes statements it does not depend on (`passes`), and never into or out of a body
//! without braces. A GBA setter's `k |= p;` was moved above the `p = o->m0;` it reads: 445 against 790, another program.
use super::integer_repair_support::view;
use super::pattern_repairs::re;
use super::csource::sub;
use super::independent_statement_swap::independent;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "identical_statement_comove";
const LIMIT: usize = 96;
const PARTIAL_LIMIT: usize = 96;
const NEAREST: [i64; 6] = [-1, 1, -2, 2, -3, 3];
const OFFSETS: [i64; 6] = [-3, -2, -1, 1, 2, 3];

fn strip(t: &[char]) -> &[char] {
    super::wave3_m_util::strip(t)
}

fn starts(t: &[char], p: &str) -> bool {
    t.starts_with(&cs(p))
}

fn plain(line: &[char]) -> bool {
    let text = strip(line);
    if text.last() != Some(&';') {
        return false;
    }
    if ["if", "else", "while", "for", "switch", "return", "goto", "case", "default", "break", "continue", "#"].iter().any(|p| starts(text, p)) {
        return false;
    }
    if text.contains(&'{') || text.contains(&'}') || re(r"^(?:register\s+)?(?:u8|u16|u32|s8|s16|s32|f32|f64|unsigned|int|char|short|long|void|struct|const)\b").match_at(text, 0).is_some() {
        return false;
    }
    if re(r"(?<!\w):(?!:)").search(text, 0).is_some() || text.windows(8).any(|w| w == cs("volatile").as_slice()) {
        return false;
    }
    let stripped = sub(&re(r"\(\s*(?:u8|u16|u32|s8|s16|s32|f32|f64|int|unsigned|char|short|long)\s*\*?\s*\)"), text, &[]);
    re(r"\b[A-Za-z_]\w*\s*\(").search(&stripped, 0).is_none()
}

/// The statements of a plain line, which may hold several (`a = b; c = 1;`).
fn statements(line: &[char]) -> Vec<Text> {
    line.split_inclusive(|&c| c == ';').map(|t| strip(t).to_vec()).filter(|t| !t.is_empty()).collect()
}

/// Whether two plain lines may trade places: no statement of one writes what a statement of the other reads or writes.
/// A line that assigns inside a value (`a = b = c;`, `p = &x[i++];`) writes more than its left side says, so it stays.
fn passes(one: &[char], two: &[char]) -> bool {
    let assign = re(r"(?<![=!<>])=(?!=)|<<=|>>=");
    let step = re(r"\+\+|--");
    let (first, second) = (statements(one), statements(two));
    let simple = |t: &Text| assign.find_all(t).len() + step.find_all(t).len() == 1;
    first.iter().chain(&second).all(simple) && first.iter().all(|a| second.iter().all(|b| independent(a, b) == Some(true)))
}

/// Whether the line above `index` ends a statement or opens a block: after `if (x)`, `else` or an unfinished
/// expression, the line at `index` is not a statement of the run.
fn starts_statement(clean: &[Text], index: usize) -> bool {
    let above = clean[..index].iter().rev().map(|l| strip(l)).find(|l| !l.is_empty());
    above.is_some_and(|l| starts(l, "#") || l.last().is_some_and(|c| ";{}:".contains(*c)))
}

fn move_all(lines: &[Text], clean: &[Text], found: &[usize], offset: i64, low: usize, high: usize) -> Option<Vec<Text>> {
    let mut result = lines.to_vec();
    let mut order = found.to_vec();
    order.sort();
    if offset > 0 {
        order.reverse();
    }
    for index in order {
        let target = index as i64 + offset;
        if target < low as i64 || target >= high as i64 {
            return None;
        }
        let target = target as usize;
        for k in index.min(target)..=index.max(target) {
            if !plain(&result[k]) {
                return None;
            }
        }
        if !starts_statement(clean, index.min(target)) {
            return None;
        }
        // a copy of the statement itself on the way changes nothing by trading places
        let crossed = if target > index { index + 1..target + 1 } else { target..index };
        if crossed.into_iter().any(|k| strip(&result[k]) != strip(&result[index]) && !passes(&result[index], &result[k])) {
            return None;
        }
        let line = result.remove(index);
        result.insert(target, line);
    }
    if result == lines { None } else { Some(result) }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let lines: Vec<Text> = source.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let clean: Vec<Text> = part.clean.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let count = |end: usize| source[..end.min(source.len())].iter().filter(|&&c| c == '\n').count();
    let begin = count(part.opening);
    let finish = count(part.end);
    let mut where_: Vec<(Text, Vec<usize>)> = vec![];
    for index in (begin + 1)..finish.min(lines.len()) {
        if plain(&lines[index]) {
            let key = strip(&lines[index]).to_vec();
            match where_.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => v.push(index),
                None => where_.push((key, vec![index])),
            }
        }
    }
    let shared: Vec<&Vec<usize>> = where_.iter().map(|(_, v)| v).filter(|v| (2..=8).contains(&v.len())).collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let join = |m: &[Text]| -> Text { m.join(&'\n') };
    for found in &shared {
        for offset in OFFSETS {
            if let Some(moved) = move_all(&lines, &clean, found, offset, begin + 1, finish) {
                if !moved.is_empty() && out.len() < LIMIT {
                    out.push((cs(FAMILY), join(&moved)));
                }
            }
        }
    }
    let mut seen: Vec<Text> = out.iter().map(|(_, t)| t.clone()).collect();
    let mut partial = 0;
    for offset in NEAREST {
        for found in &shared {
            if found.len() < 3 {
                continue;
            }
            for skipped in 0..found.len() {
                let rest: Vec<usize> = found[..skipped].iter().chain(&found[skipped + 1..]).copied().collect();
                let text = move_all(&lines, &clean, &rest, offset, begin + 1, finish).map(|m| join(&m));
                if let Some(text) = text {
                    if !text.is_empty() && !seen.contains(&text) && partial < PARTIAL_LIMIT {
                        seen.push(text.clone());
                        out.push((cs(FAMILY), text));
                        partial += 1;
                    }
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "identical_statement_comove.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(body: &str) -> Vec<String> {
        let source = format!("void f(Obj *o) {{\n{body}}}\n");
        variants(&cs(&source), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_statement_never_passes_what_it_reads() {
        let out = all("    if (a) {\n        n = 1;\n        p = o->m0;\n        k |= p;\n        o->m0 = k;\n    }\n    if (b) {\n        n = 2;\n        p = o->m0;\n        k |= p;\n        o->m0 = k;\n    }\n");
        assert!(!out.is_empty());
        for text in &out {
            for arm in text.split("if (").skip(1) {
                let at = |s: &str| arm.find(s).unwrap();
                assert!(at("p = o->m0;") < at("k |= p;") && at("k |= p;") < at("o->m0 = k;"), "{text}");
            }
        }
    }

    #[test]
    fn independent_neighbours_are_still_passed() {
        let out = all("    if (a) {\n        x = 1;\n        y = z;\n    }\n    if (b) {\n        x = 2;\n        y = z;\n    }\n");
        assert!(out.iter().any(|t| t.contains("y = z;\n        x = 1;") && t.contains("y = z;\n        x = 2;")), "{out:#?}");
    }

    #[test]
    fn a_body_without_braces_keeps_its_statement() {
        assert!(all("    if (a)\n        x = 1;\n    y = z;\n    if (b)\n        x = 2;\n    y = z;\n").is_empty());
    }

    #[test]
    fn a_step_or_a_nested_assignment_stays() {
        assert!(all("    if (a) {\n        x = q[i++];\n        y = i;\n    }\n    if (b) {\n        x = q[i++];\n        y = i;\n    }\n").is_empty());
        assert!(all("    if (a) {\n        x = w = 1;\n        y = w;\n    }\n    if (b) {\n        x = w = 1;\n        y = w;\n    }\n").is_empty());
    }
}
