//! arm_index_offsets.py: a switch's arms that each read a different slot of one table, written back with the index.
//! `None` (keep the Python): a `case` value written as a decimal with a leading zero (`int(x, 0)` raises) or too long.
use super::csource::{blank, find, grp};
use super::{cs, escape, rx};
use crate::pyre::Regex;

const FAMILY: &str = "arm_index_offsets";
type S = Vec<char>;

fn switch_re() -> Regex { rx(&[&cs(r"\bswitch\s*\(\s*([A-Za-z_]\w*)\s*\)\s*\{")], 0) }
fn case_re() -> Regex { rx(&[&cs(r"\b(case\s+(0[xX][0-9a-fA-F]+|\d+)\s*:|default\s*:)")], 0) }
fn offset_re() -> Regex { rx(&[&cs(r"([A-Za-z_]\w*)\s*\)*\s*\+\s*(0[xX][0-9a-fA-F]{2,})\b")], 0) }
fn field_re() -> Regex {
    rx(&[&cs(r"M2C_FIELD\s*\(\s*([A-Za-z_]\w*)\s*,[^,()]*(?:\([^()]*\)[^,()]*)*,\s*(0[xX][0-9a-fA-F]{2,})\s*\)")], 0)
}

/// Python `int(text, 0)` for `0x..` or decimal digits; `None` where Python raises (leading zeros) or we overflow.
fn int0(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        if h.len() > 30 { return None; }
        return i128::from_str_radix(h, 16).ok();
    }
    if s.len() > 30 || !s.chars().all(|c| c.is_ascii_digit()) { return None; }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') { return None; }
    s.parse().ok()
}

fn block_end(clean: &[char], open_at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for at in open_at..clean.len() {
        if clean[at] == '{' { depth += 1; } else if clean[at] == '}' {
            depth -= 1;
            if depth == 0 { return Some(at); }
        }
    }
    None
}

fn finditer(re: &Regex, t: &[char], start: usize, end: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..end.min(t.len())];
    let (mut out, mut pos, mut adv) = (vec![], start, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        out.push(c);
    }
    out
}

/// `_arms(clean, start, end)`: `(case value or None for default, arm start, arm end)`; `Err` when a value does not parse.
fn arms(clean: &[char], start: usize, end: usize) -> Result<Vec<(Option<i128>, usize, usize)>, ()> {
    let case = case_re();
    let mut depth = 0i64;
    let mut marks: Vec<(Option<i128>, usize, usize)> = vec![];
    for at in start..end {
        let c = clean[at];
        if c == '{' { depth += 1; } else if c == '}' { depth -= 1; }
        else if depth == 0 && (c == 'c' || c == 'd') {
            if let Some(h) = case.match_at(clean, at) {
                if at == start || !(clean[at - 1].is_alphanumeric() || clean[at - 1] == '_') {
                    let value = match (h[4], h[5]) { (Some(a), Some(b)) => Some(int0(&clean[a..b]).ok_or(())?), _ => None };
                    marks.push((value, at, h[1].unwrap()));
                }
            }
        }
    }
    Ok((0..marks.len()).map(|i| (marks[i].0, marks[i].2, if i + 1 < marks.len() { marks[i + 1].1 } else { end })).collect())
}

/// `_terms`: `(base name, offset, literal start, literal end)` in order of position.
fn terms(clean: &[char], start: usize, end: usize) -> Vec<(S, i128, usize, usize)> {
    let mut found: Vec<(usize, S, i128, usize, usize)> = vec![];
    for re in [offset_re(), field_re()] {
        for h in finditer(&re, clean, start, end) {
            let (a, b) = (h[4].unwrap(), h[5].unwrap());
            found.push((a, grp(clean, &h, 1).unwrap().to_vec(), int0(&clean[a..b]).unwrap(), a, b));
        }
    }
    found.sort();
    found.into_iter().map(|f| (f.1, f.2, f.3, f.4)).collect()
}

fn progressions(arms: &[(i128, Vec<(S, i128, usize, usize)>)]) -> Vec<(usize, i128, i128)> {
    let count = arms[0].1.len();
    if count == 0 || arms.iter().any(|a| a.1.len() != count) { return vec![]; }
    let mut out = vec![];
    for position in 0..count {
        if arms.iter().any(|a| a.1[position].0 != arms[0].1[position].0) { continue; }
        let ((v0, t0), (v1, t1)) = ((arms[0].0, &arms[0].1), (arms[1].0, &arms[1].1));
        let rise = t1[position].1 - t0[position].1;
        let run = v1 - v0;
        if run == 0 || rise % run != 0 || rise / run <= 0 { continue; }
        let step = rise / run;
        let base = t0[position].1 - step * v0;
        if base < 0 || arms.iter().any(|a| a.1[position].1 != base + step * a.0) { continue; }
        out.push((position, base, step));
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(S, S)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let mut edits: Vec<(usize, usize, S)> = vec![];
    let mut labelled: Vec<Vec<(usize, usize, S)>> = vec![];
    for hit in finditer(&switch_re(), &clean, span.0, span.1) {
        let var = grp(&clean, &hit, 1).unwrap().to_vec();
        let open_at = hit[1].unwrap() - 1;
        let Some(close) = block_end(&clean, open_at) else { continue };
        if close > span.1 { continue; }
        let v = escape(&var);
        let assigned = rx(&[&cs(r"(?<![\w.])"), &v, &cs(r"\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*"), &v, &cs(r"\b|\b"), &v, &cs(r"\s*(?:\+\+|--)")], 0);
        if assigned.search(&clean[open_at..close], 0).is_some() { continue; }
        let list = arms(&clean, open_at + 1, close).ok()?;
        labelled.extend(label_subscripts(&clean, &list, &var));
        let arms_t: Vec<(i128, Vec<(S, i128, usize, usize)>)> =
            list.iter().filter_map(|&(v, a, b)| v.map(|v| (v, terms(&clean, a, b)))).collect();
        let mut vals: Vec<i128> = arms_t.iter().map(|a| a.0).collect();
        vals.sort();
        vals.dedup();
        if arms_t.len() < 3 || vals.len() != arms_t.len() { continue; }
        let varstr: String = var.iter().collect();
        for (position, base, step) in progressions(&arms_t) {
            for (_, ts) in &arms_t {
                let (a, b) = (ts[position].2, ts[position].3);
                let text = if base == 0 { format!("({varstr} * {step})") } else { format!("(0x{:X} + {varstr} * {step})", base) };
                edits.push((a, b, cs(&text)));
            }
        }
    }
    let mut children = vec![];
    if !edits.is_empty() {
        children.push((cs(FAMILY), applied(source, edits)));
    }
    // the arms' own label in a typed subscript, every arm at once and then each alone
    if !labelled.is_empty() {
        children.push((cs(FAMILY), applied(source, labelled.concat())));
        if labelled.len() > 1 {
            children.extend(labelled.into_iter().take(ARMS_ALONE).map(|arm| (cs(FAMILY), applied(source, arm))));
        }
    }
    Some(children)
}

const ARMS_ALONE: usize = 6; // arms offered one at a time besides all of them

fn applied(source: &[char], mut edits: Vec<(usize, usize, S)>) -> S {
    edits.sort();
    edits.dedup();
    let mut out = source.to_vec();
    for (a, b, text) in edits.into_iter().rev() {
        let mut n = out[..a].to_vec();
        n.extend(text);
        n.extend_from_slice(&out[b..]);
        out = n;
    }
    out
}

/// Per arm `case K:`, the typed subscripts `[K]` written `[v]` with the switch variable. GCC's cse records the jump's
/// `v == K` in the arm and folds `v * size` to the constant itself, and loop.c then reduces the whole row-and-element
/// offset per arm; written as the literal, the constant goes into the symbol's address and one giv is left. An N64
/// game's per-wheel update (KMC GCC 2.7.2, `switch (j)` over four records of a row): 8596 -> 5230, and later 0.
fn label_subscripts(clean: &[char], list: &[(Option<i128>, usize, usize)], var: &[char]) -> Vec<Vec<(usize, usize, S)>> {
    let subscript = rx(&[&cs(r"(?<=[\w\]\)])\s*\[\s*(0[xX][0-9a-fA-F]+|\d+)\s*\]")], 0);
    let mut out = vec![];
    for &(value, a, b) in list {
        let Some(value) = value else { continue };
        let arm: Vec<(usize, usize, S)> = finditer(&subscript, clean, a, b)
            .iter()
            .filter(|h| int0(&clean[h[2].unwrap()..h[3].unwrap()]) == Some(value))
            .map(|h| (h[2].unwrap(), h[3].unwrap(), var.to_vec()))
            .collect();
        if !arm.is_empty() {
            out.push(arm);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_index_offsets.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_arms_label_subscript_with_the_switch_variable() {
        let src = "void f(void) {\n    s32 i;\n    s32 j;\n    for (j = 0; j < 2; j++) {\n        switch (j) {\n        case 0:\n            A[i][0].z = 1;\n            B[0] = 2;\n            break;\n        case 1:\n            A[i][1].z = 3;\n            A[i][0].z = 4;\n            break;\n        }\n    }\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f")).unwrap().iter().map(|(_, t)| t.iter().collect()).collect();
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[0].contains("A[i][j].z = 1;\n            B[j] = 2;") && out[0].contains("A[i][j].z = 3;\n            A[i][0].z = 4;"), "{}", out[0]);
        assert!(out[1].contains("A[i][j].z = 1;") && out[1].contains("A[i][1].z = 3;"), "{}", out[1]);
        assert!(out[2].contains("A[i][0].z = 1;") && out[2].contains("A[i][j].z = 3;"), "{}", out[2]);
        assert!(variants(&cs(&src.replace("case 1:\n", "case 1:\n            j = 0;\n")), &cs("f")).unwrap().is_empty());
    }
}
