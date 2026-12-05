//! Rust-only repair: a halfword argument read back from a value stored shifted left, as one unextended shift.
//!
//! m2c writes `v = (x - 10) << 16;` ... `f(p, (s16) (v >> 16), 0);` for a value a function keeps in the top half of a
//! word (a screen position kept across a loop and spilled). Through `f`'s `s16` prototype the argument is re-extended
//! (`sra; sll; sra`), loop.c hoists the recomputed `sll` out of the loop, combine folds the definition's own `sll`
//! into it, and the shift lands after the next preheader statement (one reordered row). Passed as `v >> 16` to an
//! unprototyped callee there is only the `sra` and the `sll` stays in place, but then `v` has two sets (the expander
//! reuses it for `x - 10`) and its allocation priority rises past the variable the target keeps in a saved register.
//! Computing `x - 10` into a block local of its own makes `v` single-set again. A 282-instruction N64 menu
//! routine (SN GCC 2.7.2 `-O1`) was exact with both together (60 -> 0); each alone was worse (845 and 60). Hypothesis,
//! from the cse/loop/combine dumps; the 2.7.2 source of SN's build is not published.
//!
//! Children, per matching pair: both edits as one child (they only pay off together), then the split definition
//! alone, then the unextended argument alone.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shifted_arg_spill_split",
    families: &["shifted_arg_spill_split"],
    needs: &["source", "name"],
    order: 40,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "shifted_arg_spill_split";
type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip_ws(t: &[char], mut i: usize, end: usize) -> usize {
    while i < end && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// An identifier starting at `i`, and where it ends.
fn ident(t: &[char], i: usize, end: usize) -> Option<(String, usize)> {
    if i >= end || !ident_char(t[i]) || t[i].is_ascii_digit() || (i > 0 && ident_char(t[i - 1])) {
        return None;
    }
    let mut j = i;
    while j < end && ident_char(t[j]) {
        j += 1;
    }
    Some((t[i..j].iter().collect(), j))
}

/// The index of the bracket closing the one at `open`.
fn closing(t: &[char], open: usize, end: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (k, &c) in t.iter().enumerate().take(end).skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// A small shift count (decimal or hex) at `i`, and where it ends.
fn count(t: &[char], i: usize, end: usize) -> Option<(u32, usize)> {
    let mut j = i;
    while j < end && t[j].is_ascii_alphanumeric() {
        j += 1;
    }
    let word: String = t[i..j].iter().collect();
    let n = match word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => word.parse().ok()?,
    };
    (n > 0 && n < 32).then_some((n, j))
}

/// `V = (E) << K;` statements: (statement start, statement end past `;`, V, E, K, indentation).
fn definitions(t: &[char], top: usize, end: usize) -> Vec<(usize, usize, String, String, u32, String)> {
    let mut out = vec![];
    let mut i = top;
    while i < end {
        let c = t[i];
        if c == ';' || c == '{' || c == '}' {
            let start = skip_ws(t, i + 1, end);
            let indent: String = t[i + 1..start].iter().rev().take_while(|&&c| c == ' ' || c == '\t').collect();
            let parsed = (|| {
                let (v, j) = ident(t, start, end)?;
                let j = skip_ws(t, j, end);
                (t.get(j) == Some(&'=') && t.get(j + 1) != Some(&'=')).then_some(())?;
                let open = skip_ws(t, j + 1, end);
                (t.get(open) == Some(&'(')).then_some(())?;
                let close = closing(t, open, end)?;
                let k = skip_ws(t, close + 1, end);
                (t.get(k) == Some(&'<') && t.get(k + 1) == Some(&'<')).then_some(())?;
                let (n, k) = count(t, skip_ws(t, k + 2, end), end)?;
                let k = skip_ws(t, k, end);
                (t.get(k) == Some(&';')).then_some(())?;
                let inner: String = t[open + 1..close].iter().collect();
                Some((start, k + 1, v, inner.trim().to_string(), n))
            })();
            if let Some((s, e, v, inner, n)) = parsed {
                out.push((s, e, v, inner, n, indent));
            }
        }
        i += 1;
    }
    out
}

/// `(s16) (V >> K)` used as an argument of a bare call statement `F(...);`: (cast start, cast end, callee start,
/// callee end).
fn uses(t: &[char], top: usize, end: usize, v: &str, n: u32) -> Vec<(usize, usize, usize, usize)> {
    let mut out = vec![];
    let cast: Vec<char> = "(s16)".chars().collect();
    let mut i = top;
    while i + cast.len() < end {
        if t[i..i + cast.len()] == cast[..] {
            let parsed = (|| {
                let open = skip_ws(t, i + cast.len(), end);
                (t.get(open) == Some(&'(')).then_some(())?;
                let close = closing(t, open, end)?;
                let a = skip_ws(t, open + 1, end);
                let (name, j) = ident(t, a, end)?;
                (name == v).then_some(())?;
                let j = skip_ws(t, j, end);
                (t.get(j) == Some(&'>') && t.get(j + 1) == Some(&'>')).then_some(())?;
                let (k, j) = count(t, skip_ws(t, j + 2, end), end)?;
                (k == n && skip_ws(t, j, close) == close).then_some(())?;
                // The call around it: the nearest unclosed `(` before the cast, preceded by a callee name that opens
                // its statement, and closed by `);`.
                let mut depth = 0i64;
                let mut p = i;
                let call_open = loop {
                    if p == top {
                        return None;
                    }
                    p -= 1;
                    match t[p] {
                        ')' => depth += 1,
                        '(' if depth == 0 => break p,
                        '(' => depth -= 1,
                        ';' | '{' | '}' => return None,
                        _ => {}
                    }
                };
                let mut q = call_open;
                while q > top && t[q - 1].is_whitespace() {
                    q -= 1;
                }
                let mut s = q;
                while s > top && ident_char(t[s - 1]) {
                    s -= 1;
                }
                (s < q && !t[s].is_ascii_digit()).then_some(())?;
                let word: String = t[s..q].iter().collect();
                (!["if", "while", "for", "switch", "return", "sizeof"].contains(&word.as_str())).then_some(())?;
                let mut b = s;
                while b > top && t[b - 1].is_whitespace() {
                    b -= 1;
                }
                (b == top || matches!(t[b - 1], ';' | '{' | '}' | ')')).then_some(())?;
                let after = closing(t, call_open, end)?;
                (t.get(skip_ws(t, after + 1, end)) == Some(&';')).then_some(())?;
                Some((i, close + 1, s, q))
            })();
            if let Some(u) = parsed {
                out.push(u);
            }
        }
        i += 1;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    let text: String = t.iter().collect();
    let words: std::collections::HashSet<&str> = text.split(|c: char| !ident_char(c)).collect();
    let Some(local) = (0..64).map(|n| format!("shifted{n}_")).find(|w| !words.contains(w.as_str())) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |text: Text| {
        if text != source && !out.iter().any(|(_, seen)| *seen == text) {
            out.push((cs(FAMILY), text));
        }
    };
    for (start, stop, v, inner, n, indent) in definitions(t, top, end) {
        let found: Vec<_> = uses(t, stop, end, &v, n).into_iter().collect();
        if found.is_empty() {
            continue;
        }
        let split: Edit = (start, stop, cs(&format!("{{\n{indent}    s32 {local} = {inner};\n{indent}    {v} = {local} << {n};\n{indent}}}")));
        let mut plain: Vec<Edit> = vec![];
        for &(a, b, s, q) in &found {
            let callee: String = t[s..q].iter().collect();
            plain.push((s, q, cs(&format!("((s32 (*)()) {callee})"))));
            plain.push((a, b, cs(&format!("{v} >> {n}"))));
        }
        let mut both = plain.clone();
        both.push(split.clone());
        push(edit(source, &both));
        push(edit(source, &[split]));
        push(edit(source, &plain));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shifted_arg_spill_split.variants" => {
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
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "void f(s32 x) {\n    s32 v;\n    s32 i;\n    v = (x - 0xA) << 0x10;\n    for (i = 0; i < 6; i++) {\n        g(p, (s16) (v >> 0x10), 0);\n    }\n}\n";

    #[test]
    fn both_edits_come_first_as_one_child() {
        let out = run(SRC);
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(
            out[0],
            "void f(s32 x) {\n    s32 v;\n    s32 i;\n    {\n        s32 shifted0_ = x - 0xA;\n        v = shifted0_ << 16;\n    }\n    for (i = 0; i < 6; i++) {\n        ((s32 (*)()) g)(p, v >> 16, 0);\n    }\n}\n"
        );
        assert!(out[1].contains("v = shifted0_ << 16;") && out[1].contains("g(p, (s16) (v >> 0x10), 0);"));
        assert!(out[2].contains("v = (x - 0xA) << 0x10;") && out[2].contains("((s32 (*)()) g)(p, v >> 16, 0);"));
    }

    #[test]
    fn another_count_or_a_used_result_is_left_alone() {
        assert!(run("void f(s32 x) {\n    s32 v;\n    v = (x - 1) << 16;\n    g(p, (s16) (v >> 8), 0);\n}\n").is_empty());
        assert!(run("void f(s32 x) {\n    s32 v;\n    s32 r;\n    v = (x - 1) << 16;\n    r = g(p, (s16) (v >> 16), 0);\n}\n").is_empty());
    }
}
