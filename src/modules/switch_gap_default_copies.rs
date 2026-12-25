//! Rust-only repair: values a `switch` sends to `default:` through gaps in its cases, given their own copies of the
//! default arm.
//!
//! `case 1: ... case 3: ... default: BODY` over a table from 0 answers 0 and 2 with `BODY`. Written as arms of their own
//! (`case 0: BODY` before `case 1:`), the compiler merges the identical arms again after reload, but the loop around the
//! switch was bigger while loop.c ran, so the table's address is no longer hoisted: a 237-instruction N64 table
//! initialiser (KMC gcc 2.7.2 -O2), 670 -> 0. How many copies there are decides it, not only that there are some, so
//! each choice of one to three gap values is a child, the others named on `default:`.
//!
//! Only values from 0 to the highest case are gaps. The arm before an inserted copy must not fall into it.
use super::csource::blank;
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_gap_default_copies",
    families: &["switch_gap_default_copies"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "switch_gap_default_copies";
const LIMIT: usize = 16;
const MAX_GAPS: usize = 6;
const MAX_BODY: usize = 300;

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn word_at(t: &[char], i: usize, word: &str) -> bool {
    let n = word.len();
    i + n <= t.len()
        && t[i..i + n].iter().copied().eq(word.chars())
        && (i == 0 || !is_word(t[i - 1]))
        && (i + n == t.len() || !is_word(t[i + n]))
}

fn parse_value(t: &str) -> Option<i64> {
    let t = t.trim().trim_end_matches(['u', 'U']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else if t.len() > 1 && t.starts_with('0') {
        None
    } else {
        t.parse().ok()
    }
}

/// A case or default label of the switch itself: where it starts, where its colon ends, its value (`None`: default).
struct Label {
    at: usize,
    end: usize,
    value: Option<i64>,
}

/// The labels at the top level of the braces `open..close`; `None` where one is not a plain number.
fn labels(clean: &[char], open: usize, close: usize) -> Option<Vec<Label>> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut i = open + 1;
    while i < close {
        match clean[i] {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ if depth == 0 && (word_at(clean, i, "case") || word_at(clean, i, "default")) => {
                let colon = (i..close).find(|&j| clean[j] == ':')?;
                let value = if clean[i] == 'c' {
                    Some(parse_value(&clean[i + 4..colon].iter().collect::<String>())?)
                } else {
                    None
                };
                out.push(Label { at: i, end: colon + 1, value });
                i = colon;
            }
            _ => {}
        }
        i += 1;
    }
    Some(out)
}

fn matching(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in clean.iter().enumerate().skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Whether the statements `text` end by leaving: their last one is a `break`, `return`, `goto` or `continue`.
fn leaves(text: &[char]) -> bool {
    let all: String = text.iter().collect();
    let Some(all) = all.trim_end().strip_suffix(';') else { return false };
    let last = all.rsplit([';', '{', '}', ':']).next().unwrap_or("").trim();
    ["break", "continue", "goto", "return"]
        .iter()
        .any(|w| last.strip_prefix(w).is_some_and(|rest| !rest.starts_with(is_word)))
}

/// The sets of gap values (as indices) given arms of their own: two first, then three, one, and all of them.
fn choices(count: usize) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = vec![];
    let masks = 1u32..(1 << count);
    for size in [2, 3, 1, count] {
        for mask in masks.clone().filter(|m| m.count_ones() as usize == size) {
            let pick: Vec<usize> = (0..count).filter(|i| mask & (1 << i) != 0).collect();
            if !out.contains(&pick) {
                out.push(pick);
            }
        }
    }
    out
}

/// The switch at `open..close` rewritten once for each choice of gap values.
fn rewrites(source: &[char], clean: &[char], open: usize, close: usize) -> Option<Vec<Text>> {
    let found = labels(clean, open, close)?;
    let last = found.last()?;
    if last.value.is_some() || found.iter().filter(|l| l.value.is_none()).count() != 1 {
        return None;
    }
    let values: Vec<i64> = found.iter().filter_map(|l| l.value).collect();
    let high = *values.iter().max()?;
    if values.len() < 4 || values.iter().any(|&v| v < 0) || high > 256 {
        return None;
    }
    let gaps: Vec<i64> = (0..=high).filter(|v| !values.contains(v)).collect();
    if gaps.is_empty() || gaps.len() > MAX_GAPS {
        return None;
    }
    let mut body: String = source[last.end..close].iter().collect::<String>().trim().to_string();
    let masked: Text = blank(&body.chars().collect::<Text>());
    if body.is_empty() || body.len() > MAX_BODY || masked.contains(&'{') || masked.contains(&':') {
        return None;
    }
    if !leaves(&masked) {
        if !body.ends_with(';') {
            return None;
        }
        body.push_str(" break;");
    }

    // Each arm's label group: where it starts and the lowest value on it.
    let mut groups: Vec<(usize, Option<i64>, usize)> = vec![];
    for label in &found {
        match groups.last_mut() {
            Some(group) if clean[group.2..label.at].iter().all(|c| c.is_whitespace()) => {
                group.1 = group.1.min(label.value).or(group.1).or(label.value);
                group.2 = label.end;
            }
            _ => groups.push((label.at, label.value, label.end)),
        }
    }
    let default_at = groups.last()?.0;
    let line = source[..default_at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let indent: String = source[line..default_at].iter().take_while(|&&c| c == ' ' || c == '\t').collect();

    // Where a copy for `value` may go: before the first arm past it that nothing falls into.
    let place = |value: i64| -> Option<usize> {
        let free = |n: usize| n == 0 || leaves(&clean[groups[n - 1].2..groups[n].0]);
        let n = groups.iter().position(|g| g.1.is_none_or(|low| low > value))?;
        (n..groups.len()).find(|&n| free(n)).map(|n| groups[n].0)
    };

    let mut out = vec![];
    for pick in choices(gaps.len()).into_iter().take(LIMIT) {
        let mut inserts: Vec<(usize, String)> = vec![];
        for &i in &pick {
            inserts.push((place(gaps[i])?, format!("case {}: {}\n{}", gaps[i], body, indent)));
        }
        let shared: String = (0..gaps.len()).filter(|i| !pick.contains(i)).map(|i| format!("case {}: ", gaps[i])).collect();
        if !shared.is_empty() {
            inserts.push((default_at, shared));
        }
        inserts.sort_by_key(|i| i.0);
        let mut text: Text = vec![];
        let mut from = 0;
        for (at, piece) in inserts {
            text.extend_from_slice(&source[from..at]);
            text.extend(piece.chars());
            from = at;
        }
        text.extend_from_slice(&source[from..]);
        out.push(text);
    }
    Some(out)
}

/// `variants(source, name)`: the first switch of the function that has gaps.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let name: String = name.iter().collect();
    let clean = blank(source);
    let Some(start) = (0..clean.len()).find(|&i| word_at(&clean, i, &name)) else { return vec![] };
    let body_len = part.body().len();
    for i in start..clean.len() {
        if !word_at(&clean, i, "switch") {
            continue;
        }
        let Some(open) = (i..clean.len()).find(|&j| clean[j] == '{') else { break };
        let Some(close) = matching(&clean, open) else { break };
        if close - open > body_len {
            continue;
        }
        if let Some(out) = rewrites(source, &clean, open, close) {
            return out.into_iter().map(|t| (FAMILY.to_string(), t)).collect();
        }
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_gap_default_copies.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "void f(int k) {\n    int a;\n    switch (k) {\n    case 1: a = 4; break;\n    case 3: a = 5; break;\n    case 4: a = 6; break;\n    case 5: a = 7; break;\n    default: a = 9; break;\n    }\n    g(a);\n}\n";

    #[test]
    fn copies_and_shared_labels() {
        let out = run(SRC);
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("case 0: a = 9; break;\n    case 1:"), "{}", out[0]);
        assert!(out[0].contains("case 2: a = 9; break;\n    case 3:"), "{}", out[0]);
        assert!(out[1].contains("case 2: default: a = 9;"), "{}", out[1]);
    }

    #[test]
    fn no_gaps_no_children() {
        assert!(run("void f(int k) { switch (k) { case 0: h(); break; case 1: h(); break; case 2: break; case 3: break; default: g(); break; } }").is_empty());
    }
}
