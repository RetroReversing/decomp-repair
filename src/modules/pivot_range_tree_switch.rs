//! pivot_range_tree_switch: m2c's compare tree for a small dense `switch` whose pivot case is tested first, written
//! back as the `switch`, with m2c's lost return values filled in from the function's own constant returns.
//!
//! GCC lowers `switch (v) { case 0: case 1: A; case 2: B; case 3: C; } D` (too few cases for a jump table) to a
//! balanced compare tree: `v == 2` first, then `v < 3`, then `v == 3` / `v >= 0`. m2c reads that tree back as
//!
//! ```c
//! if ((t = *p) != 2) {
//!     if (t >= 3) {
//!         if (t == 3) { C }
//!     }
//!     if (t >= 0) { A }
//!     D
//! }
//! B
//! ```
//!
//! and no spelling of that `if` nest gives the target's tree back (GCC builds the switch's tree from the case set,
//! not from the source's tests: an SN 2.8.1 predicate scored 685 as the nest and 0 as the switch). m2c also loses the
//! value of a return reached through a `beq` delay slot (`return;` in an `s32` function) and sometimes returns a
//! pointer parameter where the target's `$v0` is a constant; those are offered as each of the function's own
//! literal returns, combined with the switch, because neither change pays off alone (the switch with m2c's returns
//! still scored 340).
use super::csource::{blank, find};
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pivot_range_tree_switch",
    families: &["pivot_range_tree_switch"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pivot_range_tree_switch";
/// Largest case range the rewrite spells out (a tree over more values is a jump table, not this shape).
const RANGE: i64 = 16;
/// At most this many suspect returns are filled in (constants ^ suspects children).
const SUSPECTS: usize = 3;
const CHILDREN: usize = 16;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ws(c: &[char], mut i: usize) -> usize {
    while i < c.len() && c[i].is_whitespace() {
        i += 1;
    }
    i
}

/// After whitespace, the literal `s`; the index after it.
fn lit(c: &[char], i: usize, s: &str) -> Option<usize> {
    let i = ws(c, i);
    let s: Vec<char> = s.chars().collect();
    if c.len() >= i + s.len() && c[i..i + s.len()] == s[..] {
        let end = i + s.len();
        if s.last().is_some_and(|&l| is_ident(l)) && end < c.len() && is_ident(c[end]) {
            return None;
        }
        Some(end)
    } else {
        None
    }
}

fn ident(c: &[char], i: usize) -> Option<(String, usize)> {
    let i = ws(c, i);
    let mut j = i;
    while j < c.len() && is_ident(c[j]) {
        j += 1;
    }
    if j == i || c[i].is_ascii_digit() {
        return None;
    }
    Some((c[i..j].iter().collect(), j))
}

fn int(c: &[char], i: usize) -> Option<(i64, usize)> {
    let mut j = ws(c, i);
    let neg = j < c.len() && c[j] == '-';
    if neg {
        j += 1;
    }
    let s = j;
    while j < c.len() && c[j].is_ascii_digit() {
        j += 1;
    }
    if j == s || (j < c.len() && is_ident(c[j])) || j - s > 9 {
        return None;
    }
    let v: i64 = c[s..j].iter().collect::<String>().parse().ok()?;
    Some((if neg { -v } else { v }, j))
}

/// Index of the bracket closing the one at `open`.
fn close(c: &[char], open: usize) -> Option<usize> {
    let (o, x) = (c[open], if c[open] == '(' { ')' } else { '}' });
    let mut depth = 0;
    for (k, &ch) in c.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == x {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// `if (V OP N) {`: (N, index of the `{`).
fn guard(c: &[char], i: usize, var: &str, op: &str) -> Option<(i64, usize)> {
    let i = lit(c, i, "if")?;
    let i = lit(c, i, "(")?;
    let (v, i) = ident(c, i)?;
    if v != var {
        return None;
    }
    let i = lit(c, i, op)?;
    let (n, i) = int(c, i)?;
    let i = lit(c, i, ")")?;
    let i = ws(c, i);
    (i < c.len() && c[i] == '{').then_some((n, i))
}

fn ends_in_return(c: &[char]) -> bool {
    let t: Vec<char> = c.iter().copied().collect::<String>().trim_end().chars().collect();
    if t.last() != Some(&';') {
        return false;
    }
    let mut depth = 0i32;
    let mut k = t.len() - 1;
    while k > 0 {
        k -= 1;
        match t[k] {
            ')' => depth += 1,
            '(' => depth -= 1,
            ';' | '{' | '}' if depth == 0 => {
                k += 1;
                break;
            }
            _ => {}
        }
    }
    let s = ws(&t, k);
    lit(&t, s, "return").is_some()
}

fn has_word(c: &[char], w: &str) -> bool {
    let w: Vec<char> = w.chars().collect();
    (0..c.len()).any(|k| {
        c.len() >= k + w.len()
            && c[k..k + w.len()] == w[..]
            && (k == 0 || !is_ident(c[k - 1]))
            && (k + w.len() == c.len() || !is_ident(c[k + w.len()]))
    })
}

/// An arm body re-indented under `pad`.
fn body(source: &[char], pad: &str) -> Vec<String> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let cut = lines.iter().map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
    lines.iter().map(|l| format!("{pad}{}", &l[cut..])).collect()
}

/// One tree whose outer `if` starts at `at`: (replace from, replace to, text).
fn tree(source: &[char], clean: &[char], at: usize, opening: usize, fend: usize) -> Option<(usize, usize, String)> {
    // `if ((V = SEL) != K) {` or `if (V != K) {`
    let mut i = lit(clean, at, "if")?;
    i = ws(clean, i);
    if clean.get(i) != Some(&'(') {
        return None;
    }
    let cond_end = close(clean, i)?;
    let j = ws(clean, i + 1);
    let (var, sel, after) = if clean.get(j) == Some(&'(') {
        let inner_end = close(clean, j)?;
        let (v, k) = ident(clean, j + 1)?;
        let k = ws(clean, k);
        if clean.get(k) != Some(&'=') || clean.get(k + 1) == Some(&'=') {
            return None;
        }
        let sel: String = source[k + 1..inner_end].iter().collect::<String>().trim().to_string();
        (v, Some(sel), inner_end + 1)
    } else {
        let (v, k) = ident(clean, j)?;
        (v, None, k)
    };
    let k = lit(clean, after, "!=")?;
    let (pivot, k) = int(clean, k)?;
    if ws(clean, k) != cond_end {
        return None;
    }
    let ob = ws(clean, cond_end + 1);
    if clean.get(ob) != Some(&'{') {
        return None;
    }
    let oe = close(clean, ob)?;
    if lit(clean, oe + 1, "else").is_some() {
        return None;
    }
    // The block the tree sits in: its tail after the tree is the pivot's arm.
    let mut encl = None;
    for o in opening..at {
        if clean[o] == '{' {
            if let Some(e) = close(clean, o) {
                if e > oe && e <= fend {
                    encl = Some(e);
                }
            }
        }
    }
    let encl = encl?;
    let pivot_arm = &source[oe + 1..encl];
    if !ends_in_return(&clean[oe + 1..encl]) {
        return None;
    }
    // Inside: optional `if (V >= K+1) { if (V == C) { .. } ... }`, then `if (V >= L) { .. }`, then the default.
    let mut p = ob + 1;
    let mut upper: Vec<(i64, usize, usize)> = vec![];
    if let Some((h, hb)) = guard(clean, p, &var, ">=") {
        if h != pivot + 1 {
            return None;
        }
        let he = close(clean, hb)?;
        let mut q = hb + 1;
        while ws(clean, q) < he {
            let (c, cb) = guard(clean, q, &var, "==")?;
            let ce = close(clean, cb)?;
            if c < h || c - pivot > RANGE || !ends_in_return(&clean[cb + 1..ce]) || lit(clean, ce + 1, "else").is_some() {
                return None;
            }
            upper.push((c, cb + 1, ce));
            q = ce + 1;
        }
        if upper.is_empty() {
            return None;
        }
        p = he + 1;
    }
    let (low, lb) = guard(clean, p, &var, ">=")?;
    let le = close(clean, lb)?;
    if !(0..pivot).contains(&low) || pivot - low > RANGE || !ends_in_return(&clean[lb + 1..le]) {
        return None;
    }
    if lit(clean, le + 1, "else").is_some() || !ends_in_return(&clean[le + 1..oe]) {
        return None;
    }
    let default = &source[le + 1..oe];
    let arms: Vec<&[char]> =
        [&clean[lb + 1..le], &clean[oe + 1..encl]].into_iter().chain(upper.iter().map(|u| &clean[u.1..u.2])).collect();
    if arms.iter().any(|a| has_word(a, "break") || has_word(a, "case") || has_word(a, "default")) {
        return None;
    }
    // Replace from the start of the `if` line to the last character before the enclosing `}`.
    let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |n| n + 1);
    let pad: String = source[line..at].iter().collect();
    if !pad.trim().is_empty() {
        return None;
    }
    let stop = (oe + 1..encl).rev().find(|&k| !source[k].is_whitespace())? + 1;
    let named = arms.iter().any(|a| has_word(a, &var)) || has_word(&clean[le + 1..oe], &var);
    let mut out = vec![];
    let subject = match (&sel, named) {
        (Some(s), true) => {
            out.push(format!("{pad}{var} = {s};"));
            var.clone()
        }
        (Some(s), false) => s.clone(),
        (None, _) => var.clone(),
    };
    out.push(format!("{pad}switch ({subject}) {{"));
    let case_pad = format!("{pad}    ");
    let arm_pad = format!("{pad}        ");
    for value in low..pivot {
        out.push(format!("{case_pad}case {value}:"));
    }
    out.extend(body(&source[lb + 1..le], &arm_pad));
    out.push(format!("{case_pad}case {pivot}:"));
    out.extend(body(pivot_arm, &arm_pad));
    for (c, s, e) in &upper {
        out.push(format!("{case_pad}case {c}:"));
        out.extend(body(&source[*s..*e], &arm_pad));
    }
    out.push(format!("{pad}}}"));
    out.extend(body(default, &pad));
    Some((line, stop, out.join("\n")))
}

/// `return;` in a non-void function, and `return P;` of a pointer parameter in a function returning an integer:
/// the positions (start, end) of the statements, and the literal values the function returns elsewhere.
fn suspects(text: &[char], name: &[char]) -> (Vec<(usize, usize)>, Vec<i64>) {
    let Some(sp) = find(text, name) else { return (vec![], vec![]) };
    let clean = blank(text);
    let Some(ob) = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|k| k + sp.0) else {
        return (vec![], vec![]);
    };
    let head: String = clean[sp.0..ob].iter().collect();
    let nm: String = name.iter().collect();
    let Some(np) = head.find(&format!("{nm}(")) else { return (vec![], vec![]) };
    let ret = head[..np].trim();
    if ret.split_whitespace().any(|w| w == "void") || ret.contains('*') || ret.contains("f32") || ret.contains("f64") {
        return (vec![], vec![]);
    }
    let params = &head[np + nm.len() + 1..head.rfind(')').unwrap_or(head.len())];
    let pointers: Vec<String> = params
        .split(',')
        .filter(|p| p.contains('*'))
        .filter_map(|p| p.trim().rsplit(|c: char| !is_ident(c)).next().map(str::to_string))
        .filter(|p| !p.is_empty())
        .collect();
    let end = close(&clean, ob).unwrap_or(clean.len());
    let (mut found, mut values) = (vec![], vec![]);
    let mut k = ob;
    while k < end {
        if (k == 0 || !is_ident(clean[k - 1])) && lit(&clean, k, "return").is_some_and(|e| e == k + 6) {
            let e = k + 6;
            let semi = (e..end).find(|&q| clean[q] == ';');
            if let Some(semi) = semi {
                let expr: String = clean[e..semi].iter().collect::<String>().trim().to_string();
                if expr.is_empty() || pointers.contains(&expr) {
                    found.push((k, semi + 1));
                } else if let Ok(v) = expr.parse::<i64>() {
                    if !values.contains(&v) {
                        values.push(v);
                    }
                }
                k = semi;
            }
        }
        k += 1;
    }
    values.sort();
    (found, values)
}

fn fill(text: &[char], name: &[char]) -> Vec<Vec<char>> {
    let (found, values) = suspects(text, name);
    if found.is_empty() || found.len() > SUSPECTS || values.is_empty() || values.len() > 3 {
        return vec![];
    }
    let mut out = vec![];
    let total = values.len().pow(found.len() as u32);
    for combo in 0..total {
        let mut t = text.to_vec();
        let mut n = combo;
        let mut picks = vec![];
        for _ in &found {
            picks.push(values[n % values.len()]);
            n /= values.len();
        }
        for ((s, e), v) in found.iter().zip(picks).rev() {
            let mut next = t[..*s].to_vec();
            next.extend(format!("return {v};").chars());
            next.extend_from_slice(&t[*e..]);
            t = next;
        }
        out.push(t);
    }
    out
}

/// `variants(source, name)`: the switch, then the switch with each choice of the lost return values.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0) else {
        return vec![];
    };
    let Some(fend) = close(&clean, opening) else { return vec![] };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let family: Vec<char> = FAMILY.chars().collect();
    for at in opening + 1..fend {
        if clean[at] != 'i' || is_ident(clean[at - 1]) {
            continue;
        }
        let Some((s, e, new)) = tree(source, &clean, at, opening, fend) else { continue };
        let mut text = source[..s].to_vec();
        text.extend(new.chars());
        text.extend_from_slice(&source[e..]);
        let filled = fill(&text, name);
        out.push((family.clone(), text));
        for t in filled {
            if out.len() >= CHILDREN {
                break;
            }
            out.push((family.clone(), t));
        }
        break;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pivot_range_tree_switch.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::variants;

    const DRAFT: &str = "extern s32 D_8008E9E0;

s32 func_80016EF0(s32 arg0, s32 *arg1, s32 *arg2) {
    s32 temp_v1;

    if (arg0 != 0) {
        if ((temp_v1 = *arg1) != 2) {
            if (temp_v1 >= 3) {
                if (temp_v1 == 3) {
                    return;
                }

            }
            if (temp_v1 >= 0) {
                *arg2 = D_8008E9E0;
                *arg1 = 2;
                return 1;
            }
            return 0;
        }
        if ((u32) (D_8008E9E0 - *arg2) >= 0xFBU) {
            *arg1 = 3;
        }
        return *arg1 == 3;
    }
    *arg1 = 0;
    return arg1;
}
";

    fn run(src: &str) -> Vec<String> {
        let s: Vec<char> = src.chars().collect();
        let n: Vec<char> = "func_80016EF0".chars().collect();
        variants(&s, &n).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn pivot_tree_becomes_switch_with_lost_returns_filled() {
        let out = run(DRAFT);
        assert!(out.len() > 1);
        assert!(out[0].contains("switch (*arg1) {\n            case 0:\n            case 1:\n                *arg2 = D_8008E9E0;"));
        assert!(out[0].contains("            case 2:\n                if ((u32) (D_8008E9E0 - *arg2) >= 0xFBU) {"));
        assert!(out[0].contains("            case 3:\n                return;\n        }\n        return 0;\n    }"));
        // The combined child the judge found exact: case 3 returns 1, the `arg0 == 0` exit returns 0.
        let exact = out.iter().find(|t| t.contains("case 3:\n                return 1;") && t.contains("*arg1 = 0;\n    return 0;"));
        assert!(exact.is_some(), "{out:#?}");
        assert!(out.iter().all(|t| !t.contains("temp_v1 >= 0")));
    }

    #[test]
    fn no_tree_no_children() {
        assert!(run("s32 func_80016EF0(s32 a) {\n    if (a != 2) {\n        return 0;\n    }\n    return 1;\n}\n").is_empty());
    }

    #[test]
    fn arm_with_break_is_left_alone() {
        let src = DRAFT.replace("*arg1 = 2;\n", "*arg1 = 2;\n                while (1) { break; }\n");
        assert!(run(&src).is_empty());
    }
}
