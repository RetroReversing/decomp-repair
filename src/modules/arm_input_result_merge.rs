//! arm_input_result_merge.py: a block's own input local that only feeds an `if`/`else` whose arms both assign one result,
//! written as that result. Complete for every argument (the C kernel and the Python loops agree, so the Python loops are ported).
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{re, re_m, slice};
use super::wave3_m_util::{finditer, fullmatch, grp, strip, sub};
use super::{cs, escape};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "arm_input_result_merge";
const LIMIT: usize = 6;
const SUBSETS: usize = 4;
const INT: &str = r"(?:unsigned\s+char|signed\s+char|unsigned\s+short|unsigned\s+int|unsigned\s+long|unsigned|short|char|int|long|u8|s8|u16|s16|u32|s32)";
const WIDE: [&str; 7] = ["u32", "s32", "int", "long", "unsigned", "unsigned int", "unsigned long"];

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `re.sub(r'\s+', ' ', text)`.
fn squeeze(t: &[char]) -> String {
    let mut out = String::new();
    let mut in_space = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

fn skip_space(t: &[char], mut i: usize) -> usize {
    while i < t.len() && crate::scan::py_isspace(t[i]) {
        i += 1;
    }
    i
}

/// `_python_close(text, i, open_, close)`: the index of the matching closer, `None` for `-1`.
fn close_at(t: &[char], i: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0i64;
    for j in i..t.len() {
        if t[j] == open {
            depth += 1;
        } else if t[j] == close {
            depth -= 1;
            if depth == 0 {
                return Some(j);
            }
        }
    }
    None
}

/// `_arm(clean, i)`: `(end after the brace, v)`.
fn arm(clean: &[char], i: usize) -> Option<(usize, Text)> {
    if i >= clean.len() || clean[i] != '{' {
        return None;
    }
    let end = close_at(clean, i, '{', '}')?;
    let inner = slice(clean, i + 1, end);
    let stmt = fullmatch(&[&cs(&format!(r"\s*({IDENT})\s*=(?!=)([^;{{}}]*);\s*"))], 0, inner)?;
    Some((end + 1, grp(inner, &stmt, 1).unwrap().to_vec()))
}

/// `_python_block_end(clean, i, hi)`.
fn block_end(clean: &[char], i: usize, hi: usize) -> usize {
    let mut depth = 0i64;
    for j in i..hi.min(clean.len()) {
        if clean[j] == '{' {
            depth += 1;
        } else if clean[j] == '}' {
            if depth == 0 {
                return j;
            }
            depth -= 1;
        }
    }
    hi
}

/// `_declared_type(body, name)`.
fn declared_type(body: &[char], name: &[char]) -> Option<String> {
    let found = re_m(&format!(r"^[ \t]*(?:register\s+)?({INT})[ \t]+{}[ \t]*[;=]", e(name))).search(body, 0)?;
    Some(squeeze(grp(body, &found, 1).unwrap()))
}

struct Site {
    found: Caps,
    t: Text,
    v: Text,
    paren: usize,
    stop: usize,
}

/// `_sites(source, name)`.
fn sites(source: &[char], name: &[char]) -> Vec<Site> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, lo, hi) = (&part.clean, part.opening + 1, part.end - 1);
    let body = slice(clean, lo, hi);
    let mut out = vec![];
    let head = re_m(&format!(r"^([ \t]*)(?:(?:register\s+)?({INT})[ \t]+)?({IDENT})[ \t]*=(?!=)[ \t]*([^;{{}}\n]+);[ \t]*\n"));
    for found in finditer(&head, clean, lo, hi) {
        let t = grp(clean, &found, 3).unwrap();
        let kind = match grp(clean, &found, 2) {
            Some(k) => Some(squeeze(k)),
            None => declared_type(body, t),
        };
        let Some(kind) = kind else { continue };
        let i = skip_space(clean, found[1].unwrap());
        let Some(cond) = re(r"if\s*\(").match_at(clean, i) else { continue };
        let paren = cond[1].unwrap() - 1;
        let Some(pend) = close_at(clean, paren, '(', ')') else { continue };
        let Some(then) = arm(clean, skip_space(clean, pend + 1)) else { continue };
        let j = skip_space(clean, then.0);
        if !clean[j.min(clean.len())..].starts_with(&cs("else")) {
            continue;
        }
        let Some(other) = arm(clean, skip_space(clean, j + 4)) else { continue };
        if other.1 != then.1 {
            continue;
        }
        let (v, stop) = (then.1, other.0);
        if v == t {
            continue;
        }
        let expr = grp(clean, &found, 4).unwrap();
        if re(&format!(r"\b(?:{}|{})\b", e(t), e(&v))).search(expr, 0).is_some() {
            continue;
        }
        let Some(vkind) = declared_type(body, &v) else { continue };
        if !WIDE.contains(&vkind.as_str()) {
            continue;
        }
        let k = escape(&cs(&kind)).iter().collect::<String>();
        let typed = re(&format!(r"\s*(?:\*\s*\(\s*\(\s*{k}\s*\*\s*\)|\(\s*{k}\s*\))")).match_at(expr, 0).is_some();
        if !(typed || WIDE.contains(&kind.as_str())) {
            continue; // `t` would truncate a value `v` keeps whole
        }
        let limit = if grp(clean, &found, 2).is_some() { block_end(clean, stop, hi) } else { hi };
        let word = re(&format!(r"\b{}\b", e(t)));
        if word.search(slice(clean, stop, limit), 0).is_some() {
            continue;
        }
        if word.search(slice(clean, paren, stop), 0).is_none() {
            continue;
        }
        out.push(Site { found, t: t.to_vec(), v, paren, stop });
    }
    out
}

/// `_apply(source, sites)`.
fn apply(source: &[char], picked: &[&Site]) -> Text {
    let mut out = source.to_vec();
    let mut order: Vec<&&Site> = picked.iter().collect();
    order.sort_by_key(|s| std::cmp::Reverse(s.found[0].unwrap()));
    for s in order {
        let arms = sub(&re(&format!(r"\b{}\b", e(&s.t))), &s.v, slice(&out, s.paren, s.stop), 0);
        let (es, ee) = (s.found[8].unwrap(), s.found[9].unwrap());
        let mut line = grp(&out, &s.found, 1).unwrap().to_vec();
        line.extend_from_slice(&s.v);
        line.extend_from_slice(&cs(" = "));
        line.extend_from_slice(strip(slice(&out, es, ee)));
        line.extend_from_slice(&cs(";\n"));
        let mut next = slice(&out, 0, s.found[0].unwrap()).to_vec();
        next.extend_from_slice(&line);
        next.extend_from_slice(slice(&out, s.found[1].unwrap(), s.paren));
        next.extend_from_slice(&arms);
        next.extend_from_slice(slice(&out, s.stop, out.len()));
        out = next;
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let found = sites(source, name);
    let picks: Vec<Vec<&Site>> = if found.len() > 1 && found.len() <= SUBSETS {
        // every combination, the singles first
        let mut p: Vec<Vec<&Site>> = (1..(1usize << found.len())).map(|mask| found.iter().enumerate().filter(|(k, _)| mask >> k & 1 == 1).map(|(_, s)| s).collect()).collect();
        p.sort_by_key(|v| v.len());
        p
    } else {
        let mut p: Vec<Vec<&Site>> = found.iter().take(LIMIT).map(|s| vec![s]).collect();
        if found.len() > 1 {
            p.push(found.iter().collect());
        }
        p
    };
    picks.iter().map(|p| (FAMILY.to_string(), apply(source, p))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let _ = st;
    match name {
        "arm_input_result_merge.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
