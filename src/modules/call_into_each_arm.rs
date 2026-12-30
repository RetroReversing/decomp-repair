//! call_into_each_arm.py: a call written once after an `if`/`else` chain, written at the end of each arm.
//! `variants(source, name)`: `None` (keep the Python) only when `brace_pairs` hands the span back to Python (never for a
//! function `view` found).
//!
//! Also the call after a `switch` with a `default` whose arms each end `v = K; break;` and pass `v`: each arm makes the
//! call with its `K` (`v` kept where something reads it later), and further children each give the two labels of one shared
//! arm an arm of their own. Case: a KMC GCC 2.7.2 `-O2` sound picker, 200 -> 0 with both (its jump table's arms).
use super::arm_block_support::{arm_chain, brace_pairs, indentation, line_start, IDENT, KEYWORDS};
use super::csource::{grp, strip};
use super::integer_repair_support::{address_taken, edit, view, View};
use super::pattern_repairs::{close, finditer, re, re_m, rstrip};
use super::wave5_l_util::{answer, Text};
use super::cs;
use std::collections::{BTreeSet, HashMap};

const FAMILY: &str = "call_into_each_arm";
/// The arms two labels share that are each tried apart.
const SPLITS: usize = 3;
/// The most children one draft is offered.
const LIMIT: usize = 6;

/// `_assigned(text)`.
fn assigned(text: &[char]) -> BTreeSet<Text> {
    re(&format!(r"(?<![\w.>\]])({IDENT})\s*(?:[-+*/|&^]|<<|>>)?=(?!=)"))
        .find_all(text)
        .iter()
        .map(|m| grp(text, m, 1).unwrap().to_vec())
        .collect()
}

/// `before` without the plain counter steps (`row += 1;`, `i++;`) written after the chain: a local nobody takes the
/// address of, which the call doesn't mention, so the call reads and does the same from the end of each arm.
fn without_steps<'a>(part: &View, mut before: &'a [char], arguments: &[char]) -> &'a [char] {
    let step = re(&format!(r"(?<=[;}}])\s*({IDENT})\s*(?:\+\+|--|[-+]=\s*(?:0[xX][0-9A-Fa-f]+|\d+))\s*;\Z"));
    while let Some(found) = step.search(before, 0) {
        let local: String = before[found[2].unwrap()..found[3].unwrap()].iter().collect();
        let declared = re_m(&format!(r"^[ \t]*(?:(?:unsigned|signed)[ \t]+)?(?:[su](?:8|16|32|64)|int|short|char|long)[ \t]+{local}[ \t]*(?:=[^;]*)?;"));
        let mentioned = re(&format!(r"(?<![\w.>]){local}\b"));
        if declared.search(part.body(), 0).is_none() || address_taken(part.body(), &cs(&local)) || mentioned.search(arguments, 0).is_some() {
            break;
        }
        before = rstrip(&before[..found[0].unwrap()]);
    }
    before
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut out = once(source, name)?;
    // and the call moved all the way down at once: an `if` whose arms each hold a `switch` takes three steps, and the
    // ones between can score worse than the draft (a sound picker: 700 -> 700 or 1250 -> 300)
    let mut deepest = out.first().map(|x| x.1.clone());
    let mut steps = 0;
    while steps < 3 {
        let Some(from) = &deepest else { break };
        let Some(next) = once(from, name)?.into_iter().next() else { break };
        deepest = Some(next.1);
        steps += 1;
    }
    if let Some(text) = deepest.filter(|text| steps > 0 && !out.iter().any(|(_, t)| t == text)) {
        out.push((FAMILY.to_string(), text));
    }
    Some(out)
}

/// The call moved one level in.
fn once(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize)? {
        Some(p) if !p.is_empty() => p,
        _ => return Some(vec![]),
    };
    let by_close: HashMap<usize, usize> = pairs.iter().map(|&(o, c)| (c, o)).collect();
    let call = re_m(&format!(r"^([ \t]*)({IDENT})\s*\("));
    let exits = re(r"(?:return|goto|break|continue)\b[^;{}]*;\s*$");
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&call, clean, part.opening + 1, part.end.saturating_sub(1)) {
        let callee = grp(clean, &hit, 2).unwrap();
        if KEYWORDS.iter().any(|k| cs(k) == callee) {
            continue;
        }
        let opening = hit[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '(', ')') else { continue };
        if end == 0 {
            continue;
        }
        let Some(stop) = re(r";[ \t]*(?=\n)").match_at(clean, end) else { continue };
        let before = without_steps(&part, rstrip(&clean[..hit[0].unwrap()]), &clean[opening + 1..end - 1]);
        if before.last() != Some(&'}') {
            continue;
        }
        let Some(blocks) = arm_chain(clean, &by_close, before.len() - 1) else { continue };
        let mut arms: Text = vec![];
        for (i, &(a, b)) in blocks.iter().enumerate() {
            if i > 0 {
                arms.push(' ');
            }
            arms.extend_from_slice(&clean[a + 1..b]);
        }
        let arguments = &clean[opening + 1..end - 1];
        let names: BTreeSet<Text> = re(IDENT).find_all(arguments).iter().map(|m| arguments[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        if names.intersection(&assigned(&arms)).next().is_none() {
            continue;
        }
        let mut edits = vec![];
        let mut broke = false;
        for &(a, b) in &blocks {
            if exits.search(rstrip(&clean[a + 1..b]), 0).is_some() {
                continue;
            }
            let ls = line_start(clean, b as isize)?;
            if !strip(&clean[ls..b]).is_empty() {
                broke = true;
                break;
            }
            let mut inner = indentation(clean, b as isize)?;
            inner.extend(cs("  "));
            let (cstart, _) = (hit[4].unwrap(), 0);
            let mut text = inner;
            text.extend_from_slice(strip(&source[cstart..end]));
            text.extend(cs(";\n"));
            edits.push((ls, ls, text));
        }
        if broke || edits.is_empty() {
            continue;
        }
        let first = line_start(clean, hit[0].unwrap() as isize)?;
        let last = stop[1].unwrap();
        edits.push((first, last + 1, vec![]));
        let text = edit(source, &edits);
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY.to_string(), text));
        }
    }
    out.extend(switch_arms(source, name));
    // every child is a compile: a draft with many switches was offered nine
    out.truncate(LIMIT);
    Some(out)
}

/// The call after a `switch`, made in each arm with the literal the arm chose.
fn switch_arms(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = &clean[..part.end.saturating_sub(1)];
    let head = re_m(r"^([ \t]*)switch[ \t]*\(");
    let call = re(&format!(r"\s*((?:{IDENT})\s*\([^;{{}}]*\)\s*;)[ \t]*\n?"));
    let label = re(r"\s*(case\b[^;:{}]+:|default\s*:)");
    let chosen = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*(-?(?:0x[0-9A-Fa-f]+|\d+)U?)\s*;(\s*)break\s*;"));
    let mut out = vec![];
    for hit in finditer(&head, body, part.opening + 1, body.len()) {
        // not the arm of an `if` with no braces: the call after it runs either way
        if !matches!(rstrip(&clean[..hit[0].unwrap()]).last(), Some('{' | '}' | ';' | ':')) {
            continue;
        }
        let Some(paren) = close(clean, hit[1].unwrap() - 1, '(', ')') else { continue };
        let Some(open) = (paren..clean.len()).find(|&i| !clean[i].is_whitespace()).filter(|&i| clean[i] == '{') else { continue };
        let Some(end) = close(clean, open, '{', '}') else { continue };
        let Some(after) = call.match_at(body, end) else { continue };
        let (from, to) = (after[2].unwrap(), after[3].unwrap());
        // (labels, statements from, past the `break;`, the assignment, its variable and value, the blank before `break`)
        let mut arms = vec![];
        let (mut at, mut defaulted, mut whole) = (open + 1, false, true);
        while at < end - 1 && !clean[at..end - 1].iter().all(|c| c.is_whitespace()) {
            let mut labels = vec![];
            while let Some(m) = label.match_at(body, at) {
                defaulted |= clean[m[2].unwrap()] == 'd';
                labels.push((m[2].unwrap(), m[3].unwrap()));
                at = m[1].unwrap();
            }
            let Some(set) = chosen.search(&body[..end - 1], at) else {
                whole = false;
                break;
            };
            let (start, stop) = (set[0].unwrap(), set[1].unwrap());
            let earlier: String = clean[at..start].iter().collect();
            if labels.is_empty() || earlier.contains('{') || ["break", "case ", "default", "continue", "return", "goto"].iter().any(|w| earlier.contains(w)) {
                whole = false;
                break;
            }
            arms.push((labels, at, stop, set));
            at = stop;
        }
        let Some(first) = arms.first() else { continue };
        let variable = clean[first.3[2].unwrap()..first.3[3].unwrap()].to_vec();
        if !whole || !defaulted || arms.iter().any(|a| clean[a.3[2].unwrap()..a.3[3].unwrap()] != variable[..]) {
            continue;
        }
        let passed = re(&format!(r"(?<![\w.>&]){}\b", variable.iter().collect::<String>()));
        let made = &clean[from..to];
        let places: Vec<(usize, usize)> = passed.find_all(made).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
        if places.is_empty() {
            continue;
        }
        // any other mention (a read before the switch in a loop, its address, a later read) keeps the assignment
        let any = re(&format!(r"(?<![\w.>]){}\b", variable.iter().collect::<String>()));
        let declared = re_m(&format!(r"^[ \t]*(?:(?:unsigned|signed|struct)[ \t]+)?[A-Za-z_]\w*[ \t*]+{}[ \t]*;", variable.iter().collect::<String>()));
        let known = arms.len() + places.len() + declared.find_all(part.body()).len();
        let later = passed.search(body, to).is_some() || any.find_all(part.body()).len() != known || declared.find_all(part.body()).len() != 1;
        let arm_text = |arm: &(Vec<(usize, usize)>, usize, usize, Vec<Option<usize>>)| -> Text {
            let set = &arm.3;
            let value = &source[set[4].unwrap()..set[5].unwrap()];
            let mut made_here = source[from..to].to_vec();
            for &(a, b) in places.iter().rev() {
                made_here.splice(a..b, value.iter().copied());
            }
            let indent: Text = source[..set[0].unwrap()].iter().rev().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
            let mut text = source[arm.1..set[0].unwrap()].to_vec();
            if later {
                text.extend_from_slice(&source[set[0].unwrap()..set[6].unwrap()]);
                text.push('\n');
                text.extend(indent.iter().rev());
            }
            text.extend(made_here);
            text.extend_from_slice(&source[set[6].unwrap()..arm.2]);
            text
        };
        // as they are, then each shared arm apart on its own: which labels the source gave their own arm is not known
        let shared: Vec<usize> = (0..arms.len()).filter(|&k| arms[k].0.len() == 2).take(SPLITS).collect();
        for split in std::iter::once(None).chain(shared.into_iter().map(Some)) {
            let mut edits = vec![];
            for (k, arm) in arms.iter().enumerate() {
                let text = arm_text(arm);
                if split == Some(k) {
                    let (one, two) = (arm.0[0], arm.0[1]);
                    let indent: Text = source[..one.0].iter().rev().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
                    let mut own = text.clone();
                    own.push('\n');
                    own.extend(indent.iter().rev());
                    own.extend_from_slice(&source[two.0..two.1]);
                    own.extend(text);
                    edits.push((one.1, arm.2, own));
                } else {
                    edits.push((arm.1, arm.2, text));
                }
            }
            // the call after the switch, with its line
            let line = clean[..from].iter().rposition(|&c| c == '\n').map_or(from, |i| i + 1);
            edits.push((line, after[1].unwrap(), vec![]));
            out.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_into_each_arm.variants" => Some(answer(variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}

#[cfg(test)]
mod switch_tests {
    use super::*;

    const SOURCE: &str = "void f(s32 s) {\n    s32 v;\n    switch (s) {\n    case 2:\n    case 9:\n        v = 0x24A;\n        break;\n    default:\n        v = 0x198;\n        break;\n    }\n    g(v, 0);\n}\n";

    fn made(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).unwrap().iter().map(|x| x.1.iter().collect()).collect()
    }

    #[test]
    fn the_call_moves_past_a_counter_step_into_each_arm() {
        let source = "void f(s32 c) {\n    s32 row;\n    s32 v;\n\n    row = 0;\n    if (c) {\n        v = 1;\n    } else {\n        v = 2;\n    }\n    row += 1;\n    g(v);\n    h(row);\n}\n";
        let out = made(source);
        assert!(out[0].contains("v = 1;\n      g(v);\n    } else {\n        v = 2;\n      g(v);\n    }\n    row += 1;\n    h(row);"), "{}", out[0]);
        // the call reads the counter, the counter is a global, or its address is taken: the call stays
        assert!(made(&source.replace("g(v);", "g(v + row);")).is_empty());
        assert!(made(&source.replace("    s32 row;\n", "")).is_empty());
        assert!(made(&source.replace("row = 0;", "k(&row);")).is_empty());
    }

    #[test]
    fn each_arm_makes_the_call() {
        let out = made(SOURCE);
        assert_eq!(out[0], "void f(s32 s) {\n    s32 v;\n    switch (s) {\n    case 2:\n    case 9:\n        g(0x24A, 0);\n        break;\n    default:\n        g(0x198, 0);\n        break;\n    }\n}\n");
        assert!(out[1].contains("    case 2:\n        g(0x24A, 0);\n        break;\n    case 9:\n        g(0x24A, 0);\n        break;\n    default:"), "{}", out[1]);
        // read later: the variable is still set
        assert!(made(&SOURCE.replace("g(v, 0);", "g(v, 0);\n    h(v);"))[0].contains("        v = 0x24A;\n        g(0x24A, 0);"));
    }

    #[test]
    fn the_call_goes_down_through_nested_arms_in_one_child() {
        let pick = "switch (s) {\n        case 2:\n            v = 1;\n            break;\n        default:\n            v = 3;\n            break;\n        }\n";
        let source = format!("void f(s32 s, s32 t) {{\n    s32 v;\n    if (t) {{\n        {pick}    }} else {{\n        {pick}    }}\n    g(v);\n}}\n");
        let deepest = made(&source).pop().unwrap();
        assert!(deepest.matches("g(1);").count() == 2 && deepest.matches("g(3);").count() == 2 && !deepest.contains("g(v)"), "{deepest}");
    }

    #[test]
    fn every_path_to_the_call_must_choose() {
        assert!(made(&SOURCE.replace("    default:\n        v = 0x198;\n        break;\n", "")).is_empty());
        assert!(made(&SOURCE.replace("v = 0x198;", "h();")).is_empty());
        assert!(made(&SOURCE.replace("        v = 0x24A;", "        if (s) break;\n        v = 0x24A;")).is_empty());
    }
}
