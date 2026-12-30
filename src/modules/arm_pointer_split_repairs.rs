//! arm_pointer_split_repairs.py: a pointer assigned on each arm of an if/else and stored through once after the join, split per arm.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::sub;
use super::cs;

const FAMILY: &str = "arm_pointer_split";
type Text = Vec<char>;

fn tx(t: &[char]) -> String {
    t.iter().collect()
}

/// `_open_of(clean, closing)`: index of the `{` matching the `}` at `closing` (-1 when none, or `closing` is -1).
fn open_of(clean: &[char], closing: isize) -> isize {
    if closing < 0 {
        return -1;
    }
    let mut depth = 0;
    let mut i = closing;
    while i >= 0 {
        let c = clean[i as usize];
        if c == '}' {
            depth += 1;
        } else if c == '{' {
            depth -= 1;
            if depth == 0 {
                return i;
            }
        }
        i -= 1;
    }
    -1
}

fn rfind_ch(t: &[char], ch: char, end: usize) -> isize {
    (0..end.min(t.len())).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

fn rfind_else(t: &[char], end: usize) -> isize {
    let end = end.min(t.len());
    if end < 4 {
        return -1;
    }
    (0..=end - 4).rev().find(|&i| t[i..i + 4] == ['e', 'l', 's', 'e']).map_or(-1, |i| i as isize)
}

/// `_top_assignments(clean, lo, hi, name)`.
fn top_assignments(clean: &[char], lo: usize, hi: usize, name: &str) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut i = lo;
    let pattern = re(&format!(r"(?<![\w.>])({name}) = "));
    let word = re(r"[\w.>]");
    while i < hi {
        let ch = clean[i];
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
        } else if depth == 0 && pattern.match_at(clean, i).is_some() && (i == lo || word.match_at(&clean[i - 1..i], 0).is_none()) {
            if let Some(e) = (i..clean.len()).find(|&k| clean[k] == ';') {
                if e < hi {
                    out.push((i, e + 1));
                    i = e;
                }
            }
        }
        i += 1;
    }
    out
}

fn has_word(t: &[char], pat: &str) -> bool {
    re(pat).search(t, 0).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body = slice(&clean, opening, end);
    let mut pointers: Vec<(String, String)> = vec![];
    let prx = re_m(r"^[ \t]*((?:struct\s+)?[A-Za-z_]\w*(?:\s+volatile)?\s*\*+)\s*(\w+);");
    let kind_rx = re(r"\s*(\*+)$");
    for m in prx.find_all(body) {
        let ty = strip(&body[m[2].unwrap()..m[3].unwrap()]).to_vec();
        let nm = tx(&body[m[4].unwrap()..m[5].unwrap()]);
        let kind = match kind_rx.search(&ty, 0) {
            Some(k) => {
                let mut o = ty[..k[0].unwrap()].to_vec();
                o.push(' ');
                o.extend_from_slice(&ty[k[2].unwrap()..k[3].unwrap()]);
                o
            }
            None => ty,
        };
        let kind = tx(&kind);
        match pointers.iter_mut().find(|(n, _)| *n == nm) {
            Some(e) => e.1 = kind,
            None => pointers.push((nm, kind)),
        }
    }
    let mut scalars: Vec<String> = vec![];
    for m in re_m(r"^[ \t]*([A-Za-z_]\w*)\s+(\w+);").find_all(body) {
        scalars.push(tx(&body[m[4].unwrap()..m[5].unwrap()]));
    }
    let store_rx = re_m(r"(?<=\})[ \t]*\n([ \t]*)([^=;{}\n]+?) = (\w+);[ \t]*$");
    for store in finditer(&store_rx, &clean, 0, end) {
        let (s0, s1) = (store[0].unwrap(), store[1].unwrap());
        if s0 < opening {
            continue;
        }
        let lhs = clean[store[4].unwrap()..store[5].unwrap()].to_vec();
        let value = tx(&clean[store[6].unwrap()..store[7].unwrap()]);
        let used: Vec<&String> = pointers.iter().map(|(p, _)| p).filter(|p| has_word(&lhs, &format!(r"\b{p}\b"))).collect();
        if used.len() != 1 || !scalars.contains(&value) {
            continue;
        }
        let pointer = used[0].clone();
        if has_word(slice(&clean, s1, end), &format!(r"\b(?:{pointer}|{value})\b")) {
            continue;
        }
        let at = s0;
        let arm_b_close = rfind_ch(&clean, '}', at);
        let arm_b_open = open_of(&clean, arm_b_close);
        if arm_b_open < 0 || !has_word(&clean[..arm_b_open as usize], r"\belse\s*$") {
            continue;
        }
        let else_at = rfind_else(&clean, arm_b_open as usize);
        let arm_a_close = if else_at < 0 {
            // Python's rfind('}', 0, -1) then reads up to the last char
            rfind_ch(&clean, '}', clean.len().saturating_sub(1))
        } else {
            rfind_ch(&clean, '}', else_at as usize)
        };
        let arm_a_open = open_of(&clean, arm_a_close);
        if arm_a_open < 0 || !has_word(&clean[..arm_a_open as usize], r"\)\s*$") {
            continue;
        }
        let arms = [(arm_a_open as usize + 1, arm_a_close as usize), (arm_b_open as usize + 1, arm_b_close as usize)];
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut ok = true;
        for (number, &(lo, hi)) in arms.iter().enumerate() {
            let number = number + 1;
            let writes = top_assignments(&clean, lo, hi, &value);
            if writes.is_empty() || !has_word(&clean[lo..hi], &format!(r"(?<![\w.>]){pointer} = ")) {
                ok = false;
                break;
            }
            let last = *writes.last().unwrap();
            // the store goes to the arm's end, past nothing but the pointer's own assignment
            let tail = re(&format!(r"(?:\s*{pointer}\s*=(?!=)[^;{{}}]*;)*\s*\Z"));
            if has_word(&clean[last.1..hi], &format!(r"\b{value}\b")) || has_word(&clean[last.0..last.1], &format!(r"\b{pointer}\b")) || tail.match_at(&clean[..hi], last.1).is_none() {
                ok = false;
                break;
            }
            let local = format!("{pointer}_arm{number}");
            let word = re(&format!(r"\b{pointer}\b"));
            let renamed = sub(&word, &cs(&local), &lhs, 0);
            let seg = &source[last.0..last.1];
            let sep = cs(" = ");
            let Some(p) = (0..seg.len().saturating_sub(2)).find(|&k| seg[k..k + 3] == sep[..]) else { return vec![] };
            let mut rhs = seg[p + 3..].to_vec();
            while rhs.last() == Some(&';') {
                rhs.pop();
            }
            let arm_text = &source[lo..hi];
            let mut store = renamed;
            store.extend(cs(" = "));
            store.extend(rhs);
            store.push(';');
            let mut t = arm_text[..last.0 - lo].to_vec();
            if clean[last.1..hi].iter().all(|c| c.is_whitespace()) {
                t.extend(store);
                t.extend_from_slice(&arm_text[last.1 - lo..]);
            } else {
                let rest = &arm_text[last.1 - lo..];
                let kept = rest.len() - rest.iter().rev().take_while(|c| c.is_whitespace()).count();
                let indent: Text = source[..lo + last.0 - lo].iter().rev().take_while(|c| matches!(c, ' ' | '\t')).copied().collect();
                t.extend_from_slice(&rest[..kept]);
                t.push('\n');
                t.extend(indent);
                t.extend(store);
                t.extend_from_slice(&rest[kept..]);
            }
            edits.push((lo, hi, sub(&word, &cs(&local), &t, 0)));
        }
        if !ok {
            continue;
        }
        let mut out = source[..s0].to_vec();
        out.extend_from_slice(&source[s1..]);
        edits.sort();
        for (lo, hi, text) in edits.iter().rev() {
            let mut n = out[..*lo].to_vec();
            n.extend_from_slice(text);
            n.extend_from_slice(slice_from(&out, *hi));
            out = n;
        }
        let decl = re_m(&format!(r"^[^\n]*\*\s*{pointer};[^\n]*$"));
        let Some(d) = decl.search(&out[opening..], 0) else { continue };
        let at_decl = opening + d[1].unwrap();
        let kind = &pointers.iter().find(|(p, _)| *p == pointer).unwrap().1;
        let mut ins = String::new();
        for n in 1..=2 {
            ins.push_str(&format!("\n  {kind}{pointer}_arm{n};"));
        }
        let mut n = out[..at_decl].to_vec();
        n.extend(cs(&ins));
        n.extend_from_slice(&out[at_decl..]);
        return vec![(cs(FAMILY), n)];
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_pointer_split_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn the_store_follows_the_pointer_it_goes_through() {
        let src = "void f(s32 a) {\n    s32 v;\n    s32 *p;\n\n    if (a) {\n        v = 1;\n        p = &D;\n    } else {\n        v = 2;\n        p = &E;\n    }\n    *p = v;\n}\n";
        let out: String = variants(&cs(src), &cs("f"))[0].1.iter().collect();
        assert!(out.find("p_arm1 = &D;").unwrap() < out.find("*p_arm1 = 1;").unwrap(), "{out}");
        assert!(out.find("p_arm2 = &E;").unwrap() < out.find("*p_arm2 = 2;").unwrap(), "{out}");
        assert!(variants(&cs(&src.replace("p = &D;\n", "p = &D;\n        g();\n")), &cs("f")).is_empty());
    }
}
