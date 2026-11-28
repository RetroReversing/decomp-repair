//! measured_kmc_boolean_loop_flag.py: try an explicit byte flag and two boolean tests in a linked-list loop.
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, escape};

const FAMILY: &str = "measured_boolean_loop_flag";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn starts_with(t: &[char], p: &str) -> bool {
    let p = cs(p);
    t.len() >= p.len() && t[..p.len()] == p[..]
}

/// `variants(source, name, header, rows)`; `rows` are `(marker, left, right)`. `None`: `normalized_integer_lines` hands a
/// non-ASCII hexadecimal digit to Python's `int` (keep the Python).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Vec<char>, Vec<char>, Vec<char>)]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let mut changed = vec![];
    for (marker, left, right) in rows {
        if marker.as_slice() != [' '] {
            let n = normalized_integer_lines(&[left.clone(), right.clone()])?;
            changed.push((n[0].clone(), n[1].clone()));
        }
    }
    let (l1, l2, l3) = (cs("sltu $v0, $zero, $s0"), cs("and $v0, $s2, $v0"), cs("andi $v0, $s2, 1"));
    if !changed.iter().any(|(l, r)| *l == l1 && starts_with(r, "beqz $s0, ")) {
        return Some(vec![]);
    }
    if !changed.iter().any(|(l, r)| *l == l2 && *r == l3) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    let body = part.body();
    let condition_re = re(&format!(
        r"\bwhile\s*\(\s*(?P<flag>{IDENT})\s*&\s*\(\s*(?P<cursor>{IDENT})\s*!=\s*NULL\s*\)\s*\)"
    ));
    let conditions = finditer(&condition_re, body, 0, body.len());
    if conditions.len() != 1 {
        return Some(vec![]);
    }
    let condition = &conditions[0];
    let (flag, cursor) = (group(body, condition, condition_re.names["flag"]), group(body, condition, condition_re.names["cursor"]));
    if flag == cursor {
        return Some(vec![]);
    }
    let word = esc(flag);
    let mut head = part.clean[..part.opening].to_vec();
    let mut both = cs("");
    both.extend_from_slice(header);
    both.push('\n');
    both.append(&mut head);
    if re(&format!(r"\b{word}\b")).search(&both, 0).is_some() {
        return Some(vec![]);
    }
    let mut defs = part.clean.clone();
    defs.push('\n');
    defs.extend_from_slice(header);
    if re_m(&format!(r"^\s*#\s*define\s+{word}\b")).search(&defs, 0).is_some() {
        return Some(vec![]);
    }
    let decls = finditer(&re(&format!(r"\bs32\s+{word}\s*;")), body, 0, body.len());
    let assigns = finditer(&re(&format!(r"\b{word}\s*=\s*([01])\s*;")), body, 0, body.len());
    let mut values: Vec<&[char]> = assigns.iter().map(|m| group(body, m, 1)).collect();
    values.sort();
    let mentions = finditer(&re(&format!(r"\b{word}\b")), body, 0, body.len()).len();
    if decls.len() != 1 || values != [&['0'][..], &['1'][..]] || mentions != 4 {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let d0 = span(&decls[0], 0).0;
    let (c0, c1) = span(condition, 0);
    let mut cond = cs("while ((");
    cond.extend_from_slice(cursor);
    cond.extend_from_slice(&cs(" != NULL) & ("));
    cond.extend_from_slice(flag);
    cond.extend_from_slice(&cs(" != 0))"));
    let fixed = edit(source, &[(start + d0, start + d0 + 3, cs("u8")), (start + c0, start + c1, cond)]);
    Some(vec![(cs(FAMILY), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_boolean_loop_flag.variants" => {
            let rows: Vec<_> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            })
        }
        _ => None,
    }
}
