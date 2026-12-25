//! A scratch local that every arm of an `if`/`else if`/`else` chain sets, read after the chain, split from its
//! other assignment webs.
//!
//! `local_web_split` gives each assignment the reads its own block holds, so a read after a chain whose arms each
//! set the local belongs to no assignment, and it then leaves the whole local alone: one such chain anywhere in a
//! function kept every other web of the local joined (a float used for a position in one section, for a literal
//! call argument in another and for a chain's result in a third stayed one variable, and GCC put the literal
//! argument in the saved register the first web needed).
//!
//! The chain as a whole is an assignment: when every arm sets the local before anything in the chain reads it, the
//! value from before the chain is dead at its head. That is what this module tells `local_web_split`'s analysis, by
//! standing a marker assignment in front of the chain for the analysis only. The marker owns the reads after the
//! chain, the arms' assignments join it, and the webs before it end there. The marker never reaches a child.
use super::case_temporary_repairs::mentions;
use super::csource::{blank, find};
use super::local_web_split::{apply, identifiers, plans_of, Plan};
use super::pattern_repairs::{close, finditer, re, re_m, slice};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "arm_chain_web_split";
const MARKER: &str = "0x7E57C4A1";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 128,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn skip_space(clean: &[char], mut at: usize, end: usize) -> usize {
    while at < end && clean[at].is_whitespace() {
        at += 1;
    }
    at
}

fn word_at(clean: &[char], at: usize, end: usize, word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    at + w.len() <= end
        && clean[at..at + w.len()] == w[..]
        && clean.get(at + w.len()).map_or(true, |c| !(c.is_alphanumeric() || *c == '_'))
}

/// One chain: where its `if` starts, the spans of its conditions and of its arms (inside the braces), and its end.
struct Chain {
    start: usize,
    conditions: Vec<(usize, usize)>,
    arms: Vec<(usize, usize)>,
    end: usize,
}

/// The chain whose `if` keyword stands at `at`, when it ends in a plain `else { .. }` and every arm has braces.
fn chain_at(clean: &[char], at: usize, end: usize) -> Option<Chain> {
    let mut chain = Chain { start: at, conditions: vec![], arms: vec![], end: at };
    let mut k = at;
    loop {
        // k stands on `if`
        let open = skip_space(clean, k + 2, end);
        if clean.get(open) != Some(&'(') {
            return None;
        }
        let shut = close(clean, open, '(', ')')?;
        chain.conditions.push((open, shut));
        let brace = skip_space(clean, shut, end);
        if clean.get(brace) != Some(&'{') {
            return None;
        }
        let done = close(clean, brace, '{', '}')?;
        if done > end {
            return None;
        }
        chain.arms.push((brace + 1, done - 1));
        let next = skip_space(clean, done, end);
        if !word_at(clean, next, end, "else") {
            return None;
        }
        let after = skip_space(clean, next + 4, end);
        if word_at(clean, after, end, "if") {
            k = after;
            continue;
        }
        if clean.get(after) != Some(&'{') {
            return None;
        }
        let done = close(clean, after, '{', '}')?;
        if done > end {
            return None;
        }
        chain.arms.push((after + 1, done - 1));
        chain.end = done;
        return Some(chain);
    }
}

/// The locals an arm sets by a plain statement of its own (not in a block inside it) before it mentions them
/// otherwise, with a value that does not read them.
fn set_first(clean: &[char], arm: (usize, usize)) -> Vec<Text> {
    let assignment = re_m(r"^[ \t]*([A-Za-z_]\w*)[ \t]*=(?!=)([^;{}]*);");
    let mut out: Vec<Text> = vec![];
    for m in finditer(&assignment, clean, arm.0, arm.1) {
        let (at, stop) = (m[2].unwrap(), m[3].unwrap());
        let before = &clean[arm.0..at];
        let depth = before.iter().filter(|&&c| c == '{').count() as i64 - before.iter().filter(|&&c| c == '}').count() as i64;
        let name = clean[at..stop].to_vec();
        if depth != 0 || out.contains(&name) {
            continue;
        }
        let word = mentions(&name);
        let value = slice(clean, m[4].unwrap(), m[5].unwrap());
        if word.search(before, 0).is_none() && word.search(value, 0).is_none() {
            out.push(name);
        }
    }
    out
}

/// `(position, local)` for each chain that sets a local in every arm before reading it: where the marker goes.
fn chain_assignments(clean: &[char], opening: usize, end: usize) -> Vec<(usize, Text)> {
    let head = re_m(r"^[ \t]*(if)\b");
    let label = re_m(r"^[ \t]*(?!(?:case|default)\b)[A-Za-z_]\w*[ \t]*:(?!:)");
    let mut out = vec![];
    for m in finditer(&head, clean, opening + 1, end) {
        let (line, at) = (m[0].unwrap(), m[2].unwrap());
        // a statement of its own: not the body of an `else` or of a braceless `if`, `for` or `while`
        let before = clean[opening..line].iter().rev().find(|c| !c.is_whitespace());
        if !matches!(before, Some(';' | '{' | '}')) {
            continue;
        }
        let Some(chain) = chain_at(clean, at, end) else { continue };
        if label.search(slice(clean, chain.start, chain.end), 0).is_some() {
            continue;
        }
        let mut names = set_first(clean, chain.arms[0]);
        for &arm in &chain.arms[1..] {
            let here = set_first(clean, arm);
            names.retain(|n| here.contains(n));
        }
        for name in names {
            let word = mentions(&name);
            if chain.conditions.iter().all(|&(a, b)| word.search(slice(clean, a, b), 0).is_none()) {
                out.push((line, name));
            }
        }
    }
    out
}

/// The source with a marker assignment in front of each such chain, and the locals that got one.
fn marked(source: &[char], name: &[char]) -> Option<(Text, Vec<Text>)> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0)?;
    let end = close(&clean, opening, '{', '}')?;
    if slice(&clean, opening, end).windows(MARKER.len()).any(|w| w.iter().collect::<String>() == MARKER) {
        return None;
    }
    let mut places = chain_assignments(&clean, opening, end);
    if places.is_empty() {
        return None;
    }
    places.sort();
    let mut names: Vec<Text> = vec![];
    let mut out = source.to_vec();
    for (line, local) in places.into_iter().rev() {
        let indent: String = source[line..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
        let text: Text = format!("{indent}{} = {MARKER};\n", local.iter().collect::<String>()).chars().collect();
        out.splice(line..line, text);
        if !names.contains(&local) {
            names.push(local);
        }
    }
    Some((out, names))
}

/// The child without its marker lines; `None` when a marker stands anywhere but on a line of its own.
fn unmarked(child: &[char]) -> Option<Text> {
    let line = re_m(&format!(r"^[ \t]*[A-Za-z_]\w*[ \t]*=[ \t]*{MARKER};[ \t]*\n"));
    let out = super::csource::sub(&line, child, &[]);
    let left: String = out.iter().collect();
    (!left.contains(MARKER)).then_some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((with_markers, names)) = marked(source, name) else { return vec![] };
    let plans: Vec<Plan> = plans_of(&with_markers, name, false).1.into_iter().filter(|p| names.contains(&p.var)).collect();
    // what local_web_split makes of the source as it stands is its own child, not this family's
    let plain: Vec<Text> = {
        let old = plans_of(source, name, false).1;
        let mut texts: Vec<Text> = old.iter().map(|p| apply(source, &[p], false, &mut identifiers(source))).collect();
        if !old.is_empty() {
            let all: Vec<&Plan> = old.iter().collect();
            texts.push(apply(source, &all, false, &mut identifiers(source)));
        }
        texts
    };
    let mut result: Vec<(Text, Text)> = vec![];
    let mut emit = |chosen: &[&Plan], result: &mut Vec<(Text, Text)>| {
        let child = apply(&with_markers, chosen, false, &mut identifiers(&with_markers));
        let Some(child) = unmarked(&child) else { return };
        if child != source && !plain.contains(&child) && !result.iter().any(|(_, c)| *c == child) && result.len() < LIMIT {
            result.push((cs(FAMILY), child));
        }
    };
    for plan in &plans {
        emit(&[plan], &mut result);
    }
    if plans.len() > 1 {
        let all: Vec<&Plan> = plans.iter().collect();
        emit(&all, &mut result);
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "arm_chain_web_split.variants" {
        return None;
    }
    Some(list(&variants(&text(args[0]), &text(args[1])), |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(f32 x, s32 n) {\n    f32 v;\n\n    v = x + 1.0f;\n    if (n < 2) {\n        draw(v, 1.0f);\n    }\n    if (n & 4) {\n        v = 330.0f;\n        if (n < 10) {\n            v = 315.0f;\n        }\n        draw(v, 2.0f);\n    }\n    if (n & 8) {\n        if (n < 3) {\n            v = n * 7.0f;\n        } else if (n >= 5) {\n            v = n * 9.0f;\n        } else {\n            v = 255.0f;\n        }\n        step();\n        if (v < -200.0f) {\n            stop();\n        }\n    }\n}\n";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn splits_the_webs_around_a_chain_that_sets_the_local_in_every_arm() {
        // local_web_split alone refuses the local: the read after the chain is in no assignment's block
        assert!(super::super::local_web_split::variants(&cs(SOURCE), &cs("f")).is_empty());
        let got = children(SOURCE);
        assert_eq!(got.len(), 1, "{got:#?}");
        let child = &got[0];
        assert!(child.contains("    f32 v_1;\n    f32 v_2;\n    f32 v_3;\n"), "{child}");
        assert!(child.contains("v_1 = x + 1.0f;") && child.contains("draw(v_1, 1.0f);"), "{child}");
        assert!(child.contains("v_2 = 330.0f;") && child.contains("v_2 = 315.0f;") && child.contains("draw(v_2, 2.0f);"), "{child}");
        assert!(child.contains("v_3 = n * 7.0f;") && child.contains("v_3 = n * 9.0f;") && child.contains("v_3 = 255.0f;") && child.contains("if (v_3 < -200.0f)"), "{child}");
        assert!(!child.contains(MARKER), "{child}");
    }

    #[test]
    fn declines_a_chain_that_reads_the_old_value_or_leaves_an_arm_unset() {
        // no final else: the value from before the chain reaches the read after it
        let open = SOURCE.replace("        } else {\n            v = 255.0f;\n        }\n", "        }\n");
        assert!(children(&open).is_empty(), "{:#?}", children(&open));
        // a condition of the chain reads the local
        let tested = SOURCE.replace("} else if (n >= 5) {", "} else if (v >= 5.0f) {");
        assert!(children(&tested).is_empty(), "{:#?}", children(&tested));
        // an arm reads the local before it sets it
        let read = SOURCE.replace("            v = n * 9.0f;\n", "            use(v);\n            v = n * 9.0f;\n");
        assert!(children(&read).is_empty(), "{:#?}", children(&read));
        // an arm sets it only under a condition of its own
        let nested = SOURCE.replace("            v = 255.0f;\n", "            if (n) {\n                v = 255.0f;\n            }\n");
        assert!(children(&nested).is_empty(), "{:#?}", children(&nested));
        // no chain at all: local_web_split's own work, not this family's
        let none = "void f(s32 n) {\n    s32 v;\n\n    v = n;\n    use(v);\n    v = n + 1;\n    use(v);\n}\n";
        assert!(children(none).is_empty());
    }
}
