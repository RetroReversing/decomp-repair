//! independent_statement_swap.py: two neighbouring statements that cannot depend on each other, written in the other order.
//! Complete. Python raises (IndexError, ValueError) for a few `M2C_FIELD` spellings; those return `None` ("ni").
//! `left`, `assigned`, `cell`, `field_clash` and `independent` are `pub` (record_comma_order uses `independent`).
use super::integer_repair_support::{edit, view};
use super::loop_weight_set_repairs::strip;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, Edit};
use super::run_weight_scope::{block_statements, inner};
use super::rx;
use super::cs;
use crate::pyre::{Regex, DOTALL};
use std::collections::BTreeSet;

type Text = Vec<char>;
pub const FAMILY: &str = "independent_statement_swap";
pub const LIMIT: usize = 80;
const IDENT: &str = r"[A-Za-z_]\w*";

fn name_re() -> Regex {
    re(IDENT)
}
fn step_re() -> Regex {
    re(r"^(?P<x>[^=;+\-]*(?:->[^=;+\-]*)*?)\s*(?P<op>[+-])(?P=op)\s*;$")
}
fn call_re() -> Regex {
    re(&format!(r"(?<![\w.>])(?!(?:if|while|for|switch|return|sizeof)\b){IDENT}\s*\("))
}
fn neutral_re() -> Regex {
    re(r"\b(?:inline_fn\d*|__repair_\w+|M2C_FIELD)\b")
}
fn field_re() -> Regex {
    re(r"\bM2C_FIELD\(\s*([^,]+?)\s*,\s*([^,()]+?)\s*,\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))\s*\)")
}

fn names(t: &[char]) -> BTreeSet<Text> {
    name_re().find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `_left(text)`: the left side of the first assignment operator (stripped), or empty.
pub fn left(text: &[char]) -> Text {
    let r = rx(&[&cs(r"\s*(.*?)(?<![=!<>])(?:[-+*/%&|^]|<<|>>)?=(?!=)")], DOTALL);
    match r.match_at(text, 0) {
        Some(m) => strip(group(text, &m, 1)).to_vec(),
        None => vec![],
    }
}

/// `_assigned(text)`: ({local names assigned}, whether the statement writes through memory).
pub fn assigned(text: &[char]) -> (BTreeSet<Text>, bool) {
    let l = left(text);
    if re(&format!(r"{IDENT}\Z")).match_at(&l, 0).is_some() {
        let mut s = BTreeSet::new();
        s.insert(l);
        return (s, false);
    }
    (BTreeSet::new(), !l.is_empty())
}

fn width(spelled: &[char]) -> Option<usize> {
    let text: String = spelled.iter().collect();
    Some(match text.as_str() {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" | "float" => 4,
        "s64" | "u64" | "f64" | "double" => 8,
        _ => 8,
    })
}

/// `_cell(hit)`: (base, first byte, end) of one `M2C_FIELD`; `None` where Python raises.
pub fn cell(t: &[char], hit: &[Option<usize>]) -> Option<(Text, i128, i128)> {
    let spelled = strip(group(t, hit, 2));
    let w = if spelled.iter().filter(|&&c| c == '*').count() > 1 {
        4
    } else {
        let mut e = spelled.len();
        while e > 0 && (spelled[e - 1] == '*' || spelled[e - 1] == ' ') {
            e -= 1;
        }
        let word = spelled[..e].split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).last()?;
        width(word)?
    };
    let raw = group(t, hit, 3);
    let start = parse_int0(raw)?;
    let base: Text = group(t, hit, 1).iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
    Some((base, start, start + w as i128))
}

/// `int(text, 0)` for `-?(0x..|\d+)`; Python rejects a decimal with leading zeros (unless all zeros).
fn parse_int0(t: &[char]) -> Option<i128> {
    let (neg, rest) = match t.first() {
        Some('-') => (true, &t[1..]),
        _ => (false, t),
    };
    let v = if rest.len() > 2 && rest[0] == '0' && (rest[1] == 'x' || rest[1] == 'X') {
        super::pattern_repairs::py_int(&rest[2..], 16)?
    } else {
        if rest.len() > 1 && rest[0] == '0' && rest.iter().any(|&c| c != '0') {
            return None;
        }
        super::pattern_repairs::py_int(rest, 10)?
    };
    Some(if neg { -v } else { v })
}

/// `_field_clash(first, second)`.
pub fn field_clash(first: &[char], second: &[char]) -> Option<bool> {
    let l = left(first);
    let fre = field_re();
    let Some(hit) = re(&format!(r"(?:{})\Z", fre_pattern())).match_at(&l, 0) else { return Some(false) };
    let (base, start, end) = cell(&l, &hit)?;
    for m in finditer(&fre, second, 0, second.len()) {
        let (other, begin, stop) = cell(second, &m)?;
        if other == base && start < stop && begin < end {
            return Some(true);
        }
    }
    Some(false)
}

fn fre_pattern() -> &'static str {
    r"\bM2C_FIELD\(\s*([^,]+?)\s*,\s*([^,()]+?)\s*,\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))\s*\)"
}

fn sub_step(text: &[char]) -> Text {
    let t = strip(text);
    match step_re().match_at(t, 0) {
        Some(m) if m[1] == Some(t.len()) => {
            let mut out = group(t, &m, 1).to_vec();
            out.push(' ');
            out.extend_from_slice(group(t, &m, 2));
            out.extend(cs("= 1;"));
            out
        }
        _ => t.to_vec(),
    }
}

fn has(t: &[char], c: char) -> bool {
    t.contains(&c)
}

fn memory_read(t: &[char]) -> bool {
    re(r"\*|->").search(t, 0).is_some()
}

fn member_re() -> Regex {
    re(&format!(r"(?<![\w.>])(?P<base>{IDENT})\s*->\s*(?P<path>{IDENT}(?:\.{IDENT}|\[(?:0[xX][0-9a-fA-F]+|\d+)\])*)(?![\w.\[(]|\s*->)"))
}

/// Whether a store to `base->path` cannot be what `other` reads or writes: every memory access of `other` is a member of the
/// same base on a path that parts from `path` (another member, or another constant element). Anything else may alias.
fn apart(stored: &[char], other: &[char]) -> bool {
    let members = member_re();
    let parts = |t: &[char]| -> Vec<Text> { re(r"[A-Za-z_]\w*|\d\w*").find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect() };
    let Some(store) = members.match_at(stored, 0) else { return false };
    if store[1] != Some(stored.len()) {
        return false;
    }
    let base = group(stored, &store, 1);
    let path = parts(group(stored, &store, 2));
    let mut rest = vec![];
    let mut at = 0;
    for m in finditer(&members, other, 0, other.len()) {
        if group(other, &m, 1) != base || parts(group(other, &m, 2)).iter().zip(&path).all(|(a, b)| a == b) {
            return false;
        }
        rest.extend_from_slice(&other[at..m[0].unwrap()]);
        rest.push('0');
        at = m[1].unwrap();
    }
    rest.extend_from_slice(&other[at..]);
    re(r"->|\[|(?:^|[=(,+\-*/%<>!&|^?:~]|\b(?:[su](?:8|16|32|64)|f32|f64|int|float)\s*\))\s*(?<![&|])[*&](?![&|=])").search(&rest, 0).is_none()
}

/// `independent(first, second)`: whether two simple statements may trade places; `None` where Python raises.
pub fn independent(first: &[char], second: &[char]) -> Option<bool> {
    let first = sub_step(first);
    let second = sub_step(second);
    for text in [&first, &second] {
        let stripped = {
            let mut out = vec![];
            let mut at = 0;
            for m in neutral_re().find_all(text) {
                out.extend_from_slice(&text[at..m[0].unwrap()]);
                at = m[1].unwrap();
            }
            out.extend_from_slice(&text[at..]);
            out
        };
        if call_re().search(&stripped, 0).is_some() || text.last() != Some(&';') || !has(text, '=') {
            return Some(false);
        }
    }
    let (written_a, memory_a) = assigned(&first);
    let (written_b, memory_b) = assigned(&second);
    let (names_a, names_b) = (names(&first), names(&second));
    if written_a.iter().any(|w| names_b.contains(w)) || written_b.iter().any(|w| names_a.contains(w)) {
        return Some(false);
    }
    if memory_a && memory_b && left(&first) == left(&second) {
        return Some(false);
    }
    if field_clash(&first, &second)? || field_clash(&second, &first)? {
        return Some(false);
    }
    let (la, lb) = (left(&first).len(), left(&second).len());
    let right_a: &[char] = if la <= first.len() { &first[la..] } else { &[] };
    let right_b: &[char] = if lb <= second.len() { &second[lb..] } else { &[] };
    let (left_a, left_b) = (left(&first), left(&second));
    if memory_a && !memory_b && memory_read(right_b) && !apart(&left_a, right_b) {
        return Some(false);
    }
    if memory_b && !memory_a && memory_read(right_a) && !apart(&left_b, right_a) {
        return Some(false);
    }
    if memory_a && memory_b && !(apart(&left_a, &second) && apart(&left_b, &first)) {
        let bases_a = names(&left(&first));
        let bases_b = names(&left(&second));
        if memory_read(right_a) && names(right_a).iter().any(|n| bases_b.contains(n)) {
            return Some(false);
        }
        if memory_read(right_b) && names(right_b).iter().any(|n| bases_a.contains(n)) {
            return Some(false);
        }
    }
    Some(true)
}

/// `variants(source, name)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm__|volatile|setjmp|longjmp)\b").search(slice(&part.clean, 0, part.end), 0).is_some()
        || re_m(r"^\s*#").search(slice(&part.clean, part.opening, part.end), 0).is_some()
    {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let control = re(r"\b(?:break|continue|goto|case|default|asm|__asm__|volatile|setjmp|longjmp)\b");
    let label = re(&format!(r"(?<![\w:?])(?:{IDENT})\s*:(?!:)"));
    let mut pairs: BTreeSet<(usize, usize, usize, usize)> = BTreeSet::new();
    for (start, end) in inner(clean, part.opening + 1, part.end - 1) {
        let listed = block_statements(clean, start, end);
        for w in listed.windows(2) {
            let ((a, b, ca), (c, d, cb)) = (w[0], w[1]);
            if ca || cb || !strip(slice(clean, b, c)).is_empty() {
                continue;
            }
            let mut text = slice(clean, a, b).to_vec();
            text.extend_from_slice(slice(clean, c, d));
            if control.search(&text, 0).is_some() || label.search(&text, 0).is_some() {
                continue;
            }
            if independent(slice(clean, a, b), slice(clean, c, d))? {
                pairs.insert((a, b, c, d));
            }
        }
    }
    let mut result = vec![];
    for (a, b, c, d) in pairs.into_iter().take(LIMIT) {
        let mut swapped = slice(source, c, d).to_vec();
        swapped.extend_from_slice(slice(source, b, c));
        swapped.extend_from_slice(slice(source, a, b));
        let e: Vec<Edit> = vec![(a, d, swapped)];
        result.push((cs(FAMILY), edit(source, &e)));
    }
    let _ = rstrip;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{b, list, s, text, tuple};
    if a.len() != 2 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "independent_statement_swap.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        "independent_statement_swap.independent" => Some(match independent(&text(a[0]), &text(a[1])) {
            Some(v) => b(v),
            None => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_members_of_one_record_do_not_alias() {
        let yes = |a: &str, b: &str| independent(&cs(a), &cs(b)) == Some(true);
        assert!(yes("car->pos.z = car->v58.z + car->v64.z;", "avg = (car->v70.z + car->v7C.z) * 0.5f;"));
        assert!(yes("car->pos.z = car->v58.z;", "car->vel.z = car->v70.z;"));
        assert!(yes("car->a[0] = 1;", "x = car->a[1];"));
        assert!(!yes("car->pos.z = 1;", "x = car->pos.z;"));
        assert!(!yes("car->pos = v;", "x = car->pos.z;"));
        assert!(!yes("car->pos.z = 1;", "x = other->v70.z;"));
        assert!(!yes("car->pos.z = 1;", "x = car->v70.z + *p;"));
        assert!(!yes("car->pos.z = 1;", "x = car->v70.z + (f32) *p;"));
    }
}
