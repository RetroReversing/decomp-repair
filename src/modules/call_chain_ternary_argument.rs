//! Rust-only repair: an `if`/`else if`/`else` chain whose every arm is the same call, differing in one argument
//! only, written as that one call with a `?:` argument (`f(c1 ? a : c2 ? b : d);`), one chain at a time and every
//! chain at once.
//!
//! A 2042-instruction N64 race-state handler (KMC GCC 2.7.2, `-O1 -mfp32`) picks a sound effect with one `jal` whose
//! `$a0` is set in three places: `beql $v1,$v0,L; li $a0,0x11` (likely slot), `bne ..., L; li $a0,0x10`, then
//! `li $a0,5` falling into `L: jal`. Written as three calls in an `if`/`else if`/`else` the arms keep a `jal` each and
//! jump around one another (two extra instructions); `func(mode == 5 ? 0x11 : laps == n ? 5 : 0x10);` gives the
//! target's single call: 515 -> 115 there. `ternary_call_arms` writes the opposite direction only (a `?:` argument
//! split into arms), and no family merged the arms. Hypothesis, not read from the compiler: at `-O1` jump.c does not
//! cross-jump the arms' identical calls, so only the source's single call gives the shared `jal`.
//!
//! Children: every chain alone, then every chain together. Other arguments must be the same text in every arm and
//! free of calls and assignments (the merged call evaluates them after the conditions, as the arms did).
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_chain_ternary_argument",
    families: &["call_chain_ternary_argument"],
    needs: &["source", "name"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_chain_ternary_argument";
const LIMIT: usize = 12;
const KEYWORDS: &[&str] = &["if", "while", "for", "switch", "return", "sizeof", "do", "else", "case", "goto"];

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn skip_ws(c: &[char], mut i: usize, end: usize) -> usize {
    while i < end && c[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The index of the bracket closing `c[open]`, within `end`.
fn close(c: &[char], open: usize, end: usize) -> Option<usize> {
    let (l, r) = match c[open] {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        '[' => ('[', ']'),
        _ => return None,
    };
    let mut depth = 0i32;
    for i in open..end {
        if c[i] == l {
            depth += 1;
        } else if c[i] == r {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn word_at(c: &[char], i: usize, end: usize, word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    i + w.len() <= end
        && c[i..i + w.len()] == w[..]
        && (i == 0 || !(c[i - 1].is_alphanumeric() || c[i - 1] == '_'))
        && (i + w.len() == end || !(c[i + w.len()].is_alphanumeric() || c[i + w.len()] == '_'))
}

/// A call statement `callee(args);`: (callee, the argument texts).
fn call_statement(src: &[char], c: &[char], lo: usize, hi: usize) -> Option<(String, Vec<String>)> {
    let i = skip_ws(c, lo, hi);
    let mut j = i;
    while j < hi && (c[j].is_alphanumeric() || c[j] == '_') {
        j += 1;
    }
    if j == i || c[i].is_ascii_digit() {
        return None;
    }
    let callee = s(&src[i..j]);
    if KEYWORDS.contains(&callee.as_str()) {
        return None;
    }
    let open = skip_ws(c, j, hi);
    if open >= hi || c[open] != '(' {
        return None;
    }
    let shut = close(c, open, hi)?;
    let semi = skip_ws(c, shut + 1, hi);
    if semi >= hi || c[semi] != ';' || skip_ws(c, semi + 1, hi) != hi {
        return None;
    }
    let mut args = vec![];
    let (mut depth, mut at) = (0i32, open + 1);
    for k in open + 1..shut {
        match c[k] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                args.push(s(&src[at..k]).trim().to_string());
                at = k + 1;
            }
            _ => {}
        }
    }
    let last = s(&src[at..shut]).trim().to_string();
    if !(args.is_empty() && last.is_empty()) {
        args.push(last);
    }
    Some((callee, args))
}

/// One arm after `if (..)` or `else`: (the statement's span, the end of the arm).
fn arm(c: &[char], at: usize, end: usize) -> Option<(usize, usize, usize)> {
    let i = skip_ws(c, at, end);
    if i >= end {
        return None;
    }
    if c[i] == '{' {
        let shut = close(c, i, end)?;
        // exactly one statement inside
        let body: Vec<char> = c[i + 1..shut].to_vec();
        if body.iter().filter(|&&ch| ch == ';').count() != 1 || body.contains(&'{') {
            return None;
        }
        return Some((i + 1, shut, shut + 1));
    }
    let semi = (i..end).find(|&k| c[k] == ';' || c[k] == '{' || c[k] == '}')?;
    if c[semi] != ';' {
        return None;
    }
    Some((i, semi + 1, semi + 1))
}

/// Text without whitespace, for comparing arguments.
fn squash(t: &str) -> String {
    t.chars().filter(|c| !c.is_whitespace()).collect()
}

/// An expression with no call, assignment or increment: safe to evaluate after the conditions.
fn plain(t: &str) -> bool {
    let c: Vec<char> = t.chars().collect();
    for (k, &ch) in c.iter().enumerate() {
        if ch == '(' && k > 0 && (c[k - 1].is_alphanumeric() || c[k - 1] == '_') {
            return false;
        }
        if ch == '=' {
            let prev = if k > 0 { c[k - 1] } else { ' ' };
            let next = c.get(k + 1).copied().unwrap_or(' ');
            if next != '=' && !"=!<>".contains(prev) {
                return false;
            }
        }
    }
    !t.contains("++") && !t.contains("--")
}

/// Parenthesised when it would not stay one operand of `?:`.
fn operand(t: &str) -> String {
    let needs = t.contains('?') || t.contains(',') || {
        let c: Vec<char> = t.chars().collect();
        (0..c.len()).any(|k| {
            c[k] == '=' && c.get(k + 1) != Some(&'=') && (k == 0 || !"=!<>".contains(c[k - 1]))
        })
    };
    if needs {
        format!("({t})")
    } else {
        t.to_string()
    }
}

/// One chain: (start of `if`, end of the last arm, the merged statement without indentation).
fn chain(src: &[char], c: &[char], start: usize, end: usize) -> Option<(usize, usize, String)> {
    let mut conds: Vec<String> = vec![];
    let mut calls: Vec<(String, Vec<String>)> = vec![];
    let mut i = start;
    loop {
        // `if (cond) arm`
        if !word_at(c, i, end, "if") {
            return None;
        }
        let open = skip_ws(c, i + 2, end);
        if open >= end || c[open] != '(' {
            return None;
        }
        let shut = close(c, open, end)?;
        conds.push(s(&src[open + 1..shut]).trim().to_string());
        let (lo, hi, after) = arm(c, shut + 1, end)?;
        calls.push(call_statement(src, c, lo, hi)?);
        let next = skip_ws(c, after, end);
        if !word_at(c, next, end, "else") {
            return None; // no final `else`: not every path calls
        }
        let body = skip_ws(c, next + 4, end);
        if word_at(c, body, end, "if") {
            i = body;
            continue;
        }
        let (lo, hi, after) = arm(c, next + 4, end)?;
        calls.push(call_statement(src, c, lo, hi)?);
        let (callee, first) = &calls[0];
        if calls.iter().any(|(name, args)| name != callee || args.len() != first.len()) {
            return None;
        }
        let differing: Vec<usize> = (0..first.len())
            .filter(|&k| calls.iter().any(|(_, args)| squash(&args[k]) != squash(&first[k])))
            .collect();
        if differing.len() != 1 {
            return None;
        }
        let at = differing[0];
        if (0..first.len()).any(|k| k != at && !plain(&first[k])) {
            return None;
        }
        let mut value = operand(&calls.last().unwrap().1[at]);
        for k in (0..conds.len()).rev() {
            value = format!("{} ? {} : {}", operand(&conds[k]), operand(&calls[k].1[at]), value);
        }
        let mut args: Vec<String> = first.clone();
        args[at] = value;
        return Some((start, after, format!("{callee}({});", args.join(", "))));
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let c = &part.clean;
    let mut found: Vec<(usize, usize, String)> = vec![];
    let mut i = part.opening + 1;
    while i < part.end {
        // an `if` that starts a statement and is not the `if` of an `else if`
        let starts = word_at(c, i, part.end, "if") && {
            let mut k = i;
            while k > part.opening && c[k - 1].is_whitespace() {
                k -= 1;
            }
            let prev = c[k - 1];
            let after_else = k >= 4 && word_at(c, k - 4, part.end, "else");
            (prev == ';' || prev == '{' || prev == '}' || prev == ':') && !after_else
        };
        if starts {
            if let Some(site) = chain(source, c, i, part.end) {
                i = site.1;
                found.push(site);
                continue;
            }
        }
        i += 1;
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Text, out: &mut Vec<(Text, Text)>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };
    let replacement = |site: &(usize, usize, String)| (site.0, site.1, cs(&site.2));
    for site in found.iter().take(LIMIT) {
        push(edit(source, &[replacement(site)]), &mut out);
    }
    if found.len() > 1 {
        let all: Vec<_> = found.iter().map(replacement).collect();
        push(edit(source, &all), &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_chain_ternary_argument.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    #[test]
    fn three_arm_chain_becomes_one_call() {
        let src = "void f(u16 pad) {\n    if (cars[pad].mode == 5) {\n        play(0x11);\n    } else if (board.laps == count) {\n        play(5);\n    } else {\n        play(0x10);\n    }\n    done();\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    play(cars[pad].mode == 5 ? 0x11 : board.laps == count ? 5 : 0x10);\n    done();"), "{}", out[0]);
    }

    #[test]
    fn two_arms_without_braces_keep_the_other_arguments() {
        let src = "void f(int a) {\n    if (a)\n        g(p, 1, q);\n    else\n        g(p, 2, q);\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    g(p, a ? 1 : 2, q);\n}"), "{}", out[0]);
    }

    #[test]
    fn each_chain_alone_then_together() {
        let src = "void f(int a, int b) {\n    if (a) { g(1); } else { g(2); }\n    if (b) { h(x, 3); } else { h(x, 4); }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 3);
        assert!(out[2].contains("g(a ? 1 : 2);") && out[2].contains("h(x, b ? 3 : 4);"), "{}", out[2]);
    }

    #[test]
    fn leaves_chains_that_are_not_one_call() {
        // no final else, different callees, two differing arguments, a call among the shared arguments
        let src = "void f(int a) {\n    if (a) { g(1); }\n    if (a) { g(1); } else { h(2); }\n    if (a) { g(1, 2); } else { g(3, 4); }\n    if (a) { g(k(), 1); } else { g(k(), 2); }\n    if (a) { g(1); x = 2; } else { g(2); }\n}\n";
        assert!(run(src).is_empty());
    }

    #[test]
    fn parenthesises_conditions_with_assignments() {
        let src = "void f(int a) {\n    if (a = b) { g(1); } else { g(c ? 2 : 3); }\n}\n";
        let out = run(src);
        assert!(out[0].contains("g((a = b) ? 1 : (c ? 2 : 3));"), "{}", out[0]);
    }
}
