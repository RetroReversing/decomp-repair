//! threshold_ladder_log2: the power-of-two size ladders of a texture tile's mask fields (`gDPSetTile`'s `maskt`/`masks`,
//! the size rounded up to a power of two and its log taken: `< 3` gives 1, `< 5` gives 2, ... `< 0x401` gives 10) as a
//! search or m2c leaves them, a `?:` chain of whole words (`h < 3 ? 0x07004000 : h < 5 ? 0x07008000 : ...`) or a ladder of
//! nested `if (w >= 3) { v = b | 0x20; if (w >= 5) { ...` written back as one log chain shifted into the word:
//! `0x07000000 | (LOG2(h) << 14) | (LOG2(w) << 4)`. GCC 2.7.2's `fold` distributes the `|` over the chain's constant
//! arms, so every arm gets its own `ori` in a branch slot as the target has it, and the two ladders that feed one word
//! must be one expression for the second ladder's value to land in the target's register. On a 552-instruction sprite
//! builder (SN GCC 2.7.2 `-O1`) the merged expression took 290 to 150; the second ladder alone made it worse (1815).

use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "threshold_ladder_log2",
    families: &["threshold_ladder_log2"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "threshold_ladder_log2";
const NUM: &str = r"(0x[0-9A-Fa-f]+|\d+)";
const ID: &str = r"([A-Za-z_]\w*)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn num(t: &str) -> Option<u64> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

/// A regex match that starts exactly at `pos` (after optional whitespace).
fn at(rx: &str, t: &[char], pos: usize) -> Option<Vec<Option<usize>>> {
    let r = re(&format!(r"\s*{rx}"));
    let m = finditer(&r, t, pos, t.len()).into_iter().next()?;
    (m[0] == Some(pos)).then_some(m)
}

/// Values for log 1..=n+1 of thresholds 3, 5, 9, ... checked; `(high bits, shift)` when every value is `H | (k << s)`.
fn log_shape(thresholds: &[u64], values: &[u64]) -> Option<(u64, u32)> {
    if thresholds.len() < 3 || values.len() != thresholds.len() + 1 {
        return None;
    }
    for (i, &t) in thresholds.iter().enumerate() {
        if t != (1u64 << (i + 1)) + 1 {
            return None;
        }
    }
    let x = values[0] ^ values[1];
    if x == 0 || x >> x.trailing_zeros() != 3 {
        return None;
    }
    let s = x.trailing_zeros();
    let field = ((values.len() as u64 + 1).next_power_of_two() - 1) << s;
    let high = values[0] & !field;
    for (k, &v) in values.iter().enumerate() {
        if v != high | ((k as u64 + 1) << s) {
            return None;
        }
    }
    Some((high, s))
}

struct Chain {
    start: usize,
    end: usize,
    var: String,
    operand: String,
    high: u64,
    shift: u32,
    n: usize,
}

/// `{ s32 D = E; V = D < 3 ? C : ... : ({ s32 S = -(D >= T) & Chi; S | Clo; }); }` or `V = D < 3 ? C : ... : C;`.
fn chains(t: &[char]) -> Vec<Chain> {
    let mut out = vec![];
    let head = re(&format!(r"{ID}\s*=\s*{ID}\s*<\s*3\s*\?"));
    for m in finditer(&head, t, 0, t.len()) {
        let var = st(group(t, &m, 1));
        let d = st(group(t, &m, 2));
        let (mut pos, mut thresholds, mut values) = (span(&m, 2).0, vec![], vec![]);
        loop {
            if let Some(c) = at(&format!(r"{d}\s*<\s*{NUM}\s*\?\s*{NUM}\s*:"), t, pos) {
                thresholds.push(num(&st(group(t, &c, 1))).unwrap_or(0));
                values.push(num(&st(group(t, &c, 2))).unwrap_or(0));
                pos = c[1].unwrap();
                continue;
            }
            break;
        }
        let tail_suffix = format!(
            r"\(\{{\s*s32\s+{ID}\s*=\s*-\s*\(\s*{d}\s*>=\s*{NUM}\s*\)\s*&\s*{NUM}\s*;\s*([A-Za-z_]\w*)\s*\|\s*{NUM}\s*;\s*\}}\)\s*;"
        );
        let end;
        if let Some(c) = at(&tail_suffix, t, pos) {
            if st(group(t, &c, 1)) != st(group(t, &c, 4)) {
                continue;
            }
            thresholds.push(num(&st(group(t, &c, 2))).unwrap_or(0));
            values.push(num(&st(group(t, &c, 5))).unwrap_or(0));
            values.push(num(&st(group(t, &c, 3))).unwrap_or(0));
            end = c[1].unwrap();
        } else if let Some(c) = at(&format!(r"{NUM}\s*;"), t, pos) {
            values.push(num(&st(group(t, &c, 1))).unwrap_or(0));
            end = c[1].unwrap();
        } else {
            continue;
        }
        let Some((high, shift)) = log_shape(&thresholds, &values) else { continue };
        let mut start = m[0].unwrap();
        let mut end = end;
        let mut operand = d.clone();
        // A block that only names the operand: `{ s32 D = E; <chain> }` becomes the statement alone.
        let before = st(&t[..start]);
        let decl = re(&format!(r"\{{\s*(?:s32|int|s16|short)\s+{d}\s*=\s*([^;]+);\s*$"));
        let bc = cs(&before);
        if let Some(b) = finditer(&decl, &bc, 0, bc.len()).into_iter().next() {
            if let Some(close) = at(r"\}", t, end) {
                operand = st(group(&bc, &b, 1)).trim().to_string();
                start = b[0].unwrap();
                end = close[1].unwrap();
            }
        }
        out.push(Chain { start, end, var, operand, high, shift, n: thresholds.len() });
    }
    out
}

struct Ladder {
    start: usize,
    end: usize,
    var: String,
    base: String,
    operand: String,
    high: u64,
    shift: u32,
    n: usize,
}

/// `V = B | K1; if (W >= 3) { V = B | K2; if (W >= 5) { ... V = B | Kn; } ... }`.
fn ladders(t: &[char]) -> Vec<Ladder> {
    let mut out = vec![];
    let head = re(&format!(r"{ID}\s*=\s*{ID}\s*\|\s*{NUM}\s*;\s*if\s*\(\s*{ID}\s*>=\s*3\s*\)"));
    for m in finditer(&head, t, 0, t.len()) {
        let var = st(group(t, &m, 1));
        let base = st(group(t, &m, 2));
        let w = st(group(t, &m, 4));
        let mut values = vec![num(&st(group(t, &m, 3))).unwrap_or(0)];
        let mut thresholds = vec![];
        let mut p = m[1].unwrap();
        thresholds.push(3);
        let mut depth = 0;
        loop {
            let Some(c) = at(&format!(r"\{{\s*{var}\s*=\s*{base}\s*\|\s*{NUM}\s*;"), t, p) else { break };
            values.push(num(&st(group(t, &c, 1))).unwrap_or(0));
            depth += 1;
            p = c[1].unwrap();
            if let Some(c) = at(&format!(r"if\s*\(\s*{w}\s*>=\s*{NUM}\s*\)"), t, p) {
                thresholds.push(num(&st(group(t, &c, 1))).unwrap_or(0));
                p = c[1].unwrap();
                continue;
            }
            break;
        }
        if depth != thresholds.len() {
            continue;
        }
        let mut ok = true;
        for _ in 0..depth {
            match at(r"\}", t, p) {
                Some(c) => p = c[1].unwrap(),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        let Some((high, shift)) = log_shape(&thresholds, &values) else { continue };
        out.push(Ladder { start: m[0].unwrap(), end: p, var, base, operand: w, high, shift, n: thresholds.len() });
    }
    out
}

fn log_macro(n: usize) -> (String, String) {
    let name = format!("LADDER_LOG2_{}", n + 1);
    let mut body = String::new();
    for i in 0..n {
        body.push_str(&format!("(x) < {} ? {} : ", (1u64 << (i + 1)) + 1, i + 1));
    }
    (name.clone(), format!("#define {name}(x) ({body}{})\n", n + 1))
}

fn term(name: &str, operand: &str, shift: u32) -> String {
    if shift == 0 {
        format!("{name}({operand})")
    } else {
        format!("({name}({operand}) << {shift})")
    }
}

fn hex(v: u64) -> String {
    format!("0x{v:08X}")
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let cs_ = chains(source);
    let ls = ladders(source);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut macros: Vec<String> = vec![];
    let mut edits: Vec<(usize, usize, String)> = vec![];
    let mut merged: Vec<(usize, usize, String)> = vec![];
    for l in &ls {
        let (lname, lmac) = log_macro(l.n);
        if !macros.contains(&lmac) {
            macros.push(lmac);
        }
        let lt = term(&lname, &l.operand, l.shift);
        let mut lhs_high = String::new();
        if l.high != 0 {
            lhs_high = format!(" | {}", hex(l.high));
        }
        // A chain that computes this ladder's base just before it, read nowhere else: one expression.
        let word = re(&format!(r"\b{}\b", l.base));
        let mentions = finditer(&word, source, 0, source.len()).len();
        let feeding = cs_.iter().find(|c| {
            c.var == l.base && c.end <= l.start && st(&source[c.end..l.start]).trim().is_empty()
        });
        if let Some(c) = feeding {
            let (cname, cmac) = log_macro(c.n);
            if !macros.contains(&cmac) {
                macros.push(cmac);
            }
            // The base is written once (the chain) and read once per ladder arm, plus any declaration.
            let decl = re(&format!(r"(?:s32|u32|int)\s+{}\s*;", l.base));
            let declared = finditer(&decl, source, 0, source.len()).len();
            if mentions == 1 + (l.n + 1) + declared {
                let mut e = String::new();
                if c.high != 0 {
                    e.push_str(&hex(c.high));
                    e.push_str(" | ");
                }
                e.push_str(&format!("{} | {}{}", term(&cname, &c.operand, c.shift), lt, lhs_high));
                merged.push((c.start, l.end, format!("{} = {};", l.var, e)));
            }
        }
        edits.push((l.start, l.end, format!("{} = {} | {}{};", l.var, l.base, lt, lhs_high)));
    }
    for c in &cs_ {
        let (cname, cmac) = log_macro(c.n);
        if !macros.contains(&cmac) {
            macros.push(cmac);
        }
        let high = if c.high != 0 { format!("{} | ", hex(c.high)) } else { String::new() };
        edits.push((c.start, c.end, format!("{} = {}{};", c.var, high, term(&cname, &c.operand, c.shift))));
    }
    if edits.is_empty() {
        return out;
    }
    let prelude: String = macros.concat();
    let apply = |mut chosen: Vec<(usize, usize, String)>| -> Vec<char> {
        chosen.sort_by(|x, y| y.0.cmp(&x.0));
        let mut text = source.to_vec();
        for (a, b, new) in chosen {
            text.splice(a..b, new.chars());
        }
        let mut full = cs(&prelude);
        full.extend(text);
        full
    };
    if !merged.is_empty() {
        out.push((cs(FAMILY), apply(merged.clone())));
    }
    let mut each_ladder = vec![];
    for e in &edits {
        if !merged.iter().any(|m| m.0 <= e.0 && e.1 <= m.1) {
            each_ladder.push(e.clone());
        }
    }
    if !merged.is_empty() && !each_ladder.is_empty() {
        let mut both = merged.clone();
        both.extend(each_ladder);
        out.push((cs(FAMILY), apply(both)));
    }
    for e in &edits {
        out.push((cs(FAMILY), apply(vec![e.clone()])));
    }
    out.truncate(6);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "threshold_ladder_log2.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s16 w, s16 h, s32 *p) {\n    s32 hi;\n    s32 v;\n    {\n        s32 d = h;\n        hi = d < 3 ? 0x07004000 : d < 5 ? 0x07008000 : d < 9 ? 0x0700C000 :\n            ({ s32 suffix = -(d >= 0x11) & 0x07014000; suffix | 0x07010000; });\n    }\n    v = hi | 0x10;\n    if (w >= 3) {\n        v = hi | 0x20;\n        if (w >= 5) {\n            v = hi | 0x30;\n            if (w >= 9) {\n                v = hi | 0x40;\n            }\n        }\n    }\n    p[1] = v;\n}\n";

    #[test]
    fn merges_the_two_mask_ladders_into_one_log_expression() {
        let res = variants(&cs(SRC), &cs("f"));
        assert!(!res.is_empty());
        let t: String = res[0].1.iter().collect();
        assert!(t.starts_with("#define LADDER_LOG2_4(x) ((x) < 3 ? 1 : (x) < 5 ? 2 : (x) < 9 ? 3 : 4)\n"), "{t}");
        assert!(t.contains("v = 0x07000000 | (LADDER_LOG2_5(h) << 14) | (LADDER_LOG2_4(w) << 4);"), "{t}");
        assert!(!t.contains("if (w >= 3)"), "{t}");
    }

    #[test]
    fn leaves_a_ladder_whose_thresholds_are_not_powers_of_two() {
        let src = "void f(s16 w, s32 *p) {\n    s32 v;\n    v = b | 0x10;\n    if (w >= 3) {\n        v = b | 0x20;\n        if (w >= 6) {\n            v = b | 0x30;\n            if (w >= 9) {\n                v = b | 0x40;\n            }\n        }\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
