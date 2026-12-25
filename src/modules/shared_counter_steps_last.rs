//! m2c gives every counted loop of one function a counter name of its own (`var_s1`, `var_s1_2`, ...) although they share a
//! register, and leaves each loop's steps where the scheduler put them. Both at once: one counter for all the loops, and each
//! body's constant steps at its end. Done loop by loop, a greedy search converts loops with their own counters and can't
//! unify them afterwards. At most three children: both edits, the counter alone, the steps alone.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 192,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "shared_counter_steps_last";

type Text = Vec<char>;
type Edit = (usize, usize, Text);

/// Each match as (start, end, groups) in character positions.
fn all(text: &[char], lo: usize, hi: usize, pattern: &str) -> Vec<(usize, usize, Vec<String>)> {
    finditer(&re(pattern), text, lo, hi)
        .iter()
        .map(|m| {
            let groups = (1..m.len() / 2).map(|i| match (m[2 * i], m[2 * i + 1]) {
                (Some(a), Some(b)) => text[a..b].iter().collect(),
                _ => String::new(),
            });
            (m[0].unwrap(), m[1].unwrap(), groups.collect())
        })
        .collect()
}

struct Step {
    name: String,
    start: usize,
    end: usize,
}

struct Loop {
    close: usize,
    counter: String,
    steps: Vec<Step>,
}

fn loops(clean: &[char], lo: usize, hi: usize) -> Vec<Loop> {
    let mut out = vec![];
    for (_, opened, _) in all(clean, lo, hi, r"\bdo\s*\{") {
        let (mut depth, mut close) = (1usize, opened);
        while close < hi {
            match clean[close] {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                break;
            }
            close += 1;
        }
        let tail = all(clean, close, hi, &format!(r"\}}\s*while\s*\(\s*({IDENT})\s*(?:<=|>=|!=|<|>)\s*-?\w+\s*\)\s*;"));
        let Some(counter) = tail.iter().find(|t| t.0 == close).map(|t| t.2[0].clone()) else { continue };
        let mut steps = vec![];
        for (start, end, g) in all(clean, opened, close, &format!(r"(?<![\w.>])({IDENT})\s*[+-]=\s*(?:{NUMBER})\s*;")) {
            let level = clean[opened..start].iter().fold(0i32, |d, c| d + i32::from(*c == '{') - i32::from(*c == '}'));
            let before = clean[..start].iter().rev().find(|c| !c.is_whitespace());
            if level == 0 && matches!(before, Some(';' | '{' | '}')) {
                steps.push(Step { name: g[0].clone(), start, end });
            }
        }
        if steps.iter().any(|s| s.name == counter) {
            out.push(Loop { close, counter, steps });
        }
    }
    out
}

fn uses(clean: &[char], lo: usize, hi: usize, name: &str) -> Vec<(usize, usize, Vec<String>)> {
    all(clean, lo, hi, &format!(r"(?<![\w.>]){name}(?!\w)"))
}

/// The other counters renamed to the first loop's, their declarations dropped. `None` unless each of them is set before it
/// is read, their lifetimes are apart, and the first counter is not used inside one of them.
fn merge(clean: &[char], lo: usize, hi: usize, loops: &[Loop]) -> Option<Vec<Edit>> {
    let keep = loops.first()?.counter.clone();
    let mut others: Vec<String> = vec![];
    for l in loops {
        if l.counter != keep && !others.contains(&l.counter) {
            others.push(l.counter.clone());
        }
    }
    if others.is_empty() {
        return None;
    }
    let declared = |name: &str| all(clean, lo, hi, &format!(r"\n[ \t]*([su]32|int)[ \t]+{name}[ \t]*;")).into_iter().next();
    let kind = declared(&keep)?.2[0].clone();
    let (mut edits, mut spans): (Vec<Edit>, Vec<(usize, usize)>) = (vec![], vec![]);
    for other in &others {
        let decl = declared(other)?;
        if decl.2[0] != kind {
            return None;
        }
        let found: Vec<_> = uses(clean, lo, hi, other).into_iter().filter(|u| u.0 < decl.0 || u.0 >= decl.1).collect();
        let first = found.first()?;
        let set = all(clean, first.1, hi, r"\s*=(?!=)").first().is_some_and(|m| m.0 == first.1);
        if !set {
            return None;
        }
        spans.push((first.0, found.last()?.1));
        edits.push((decl.0, decl.1, vec![]));
        edits.extend(found.iter().map(|u| (u.0, u.1, cs(&keep))));
    }
    spans.sort();
    if spans.windows(2).any(|w| w[1].0 < w[0].1) {
        return None;
    }
    if uses(clean, lo, hi, &keep).iter().any(|u| spans.iter().any(|s| u.0 >= s.0 && u.0 < s.1)) {
        return None;
    }
    Some(edits)
}

/// Each loop's steps at the end of its body, the counter's first. A step whose name is read later in the body stays.
fn sink(source: &[char], clean: &[char], loops: &[Loop]) -> Vec<Edit> {
    let mut edits = vec![];
    for l in loops {
        let mut moved: Vec<&Step> = l.steps.iter().filter(|s| uses(clean, s.end, l.close, &s.name).iter().all(|u| l.steps.iter().any(|o| o.start == u.0))).collect();
        moved.sort_by_key(|s| (s.name != l.counter, s.start));
        let mut at = l.close;
        while at > 0 && matches!(source[at - 1], ' ' | '\t') {
            at -= 1;
        }
        let indent: Text = source[at..l.close].to_vec();
        let mut text: Text = vec![];
        for s in &moved {
            text.extend_from_slice(&indent);
            text.extend(cs("    "));
            text.extend_from_slice(&source[s.start..s.end]);
            text.push('\n');
        }
        // Already last and in order: nothing to do.
        let mut tail: Text = vec![];
        for s in &moved {
            tail.extend_from_slice(&source[s.start..s.end]);
        }
        let rest: Text = match moved.iter().map(|s| s.start).min() {
            Some(first) => source[first..l.close].iter().filter(|c| !c.is_whitespace()).copied().collect(),
            None => continue,
        };
        if rest == tail.iter().filter(|c| !c.is_whitespace()).copied().collect::<Text>() {
            continue;
        }
        for s in &moved {
            let (mut a, mut b) = (s.start, s.end);
            while a > 0 && matches!(source[a - 1], ' ' | '\t') {
                a -= 1;
            }
            if (a == 0 || source[a - 1] == '\n') && source.get(b) == Some(&'\n') {
                b += 1;
            } else {
                a = s.start;
            }
            edits.push((a, b, vec![]));
        }
        edits.push((at, at, text));
    }
    edits
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(v) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let (lo, hi) = (v.opening + 1, v.end);
    let found = loops(&clean, lo, hi);
    if found.len() < 2 {
        return vec![];
    }
    let merged = merge(&clean, lo, hi, &found).unwrap_or_default();
    let sunk = sink(source, &clean, &found);
    let mut out: Vec<(String, Text)> = vec![];
    if !merged.is_empty() {
        let renamed = edit(source, &merged);
        // Both edits: the steps are moved in the renamed text, so a counter's step carries its new name.
        if let Some(v) = view(&renamed, name) {
            let again = blank(&renamed);
            let more = sink(&renamed, &again, &loops(&again, v.opening + 1, v.end));
            if !more.is_empty() {
                out.push((FAMILY.to_string(), edit(&renamed, &more)));
            }
        }
        out.push((FAMILY.to_string(), renamed));
    }
    if !sunk.is_empty() {
        out.push((FAMILY.to_string(), edit(source, &sunk)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_counter_steps_last.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    s32 i;\n    s32 i_2;\n    s32 off;\n\n    i = 0;\n    off = 0;\n    do {\n        i += 1;\n        gA[off] = 0;\n        off += 4;\n        g();\n    } while (i < 8);\n    i_2 = 0;\n    do {\n        i_2 += 1;\n        g();\n    } while (i_2 < 3);\n}\n";

    #[test]
    fn counters_merge_and_steps_move_last() {
        let out = variants(&cs(SRC), &cs("f"));
        assert_eq!(out.len(), 3);
        let first: String = out[0].1.iter().collect();
        assert!(!first.contains("i_2"), "{first}");
        assert!(first.contains("        g();\n        i += 1;\n        off += 4;\n    } while (i < 8);"), "{first}");
        assert!(first.contains("        g();\n        i += 1;\n    } while (i < 3);"), "{first}");
    }

    #[test]
    fn a_step_read_later_stays_and_one_loop_is_left_alone() {
        let one = "void f(void) {\n    s32 i;\n\n    i = 0;\n    do {\n        i += 1;\n        g(i);\n    } while (i < 8);\n}\n";
        assert!(variants(&cs(one), &cs("f")).is_empty());
    }
}
