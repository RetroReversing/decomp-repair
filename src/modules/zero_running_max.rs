//! zero_running_max.py: rewrite `EXPR > 0U` against a running maximum still holding zero, and sink unrelated `= 0;` lines.
//! Returns `None`/`"ni"` when Python raises `TypeError` (when `close` returns `None` on an unclosed `if (` or `{` block).
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "zero_running_max";
const IDENT: &str = r"[A-Za-z_]\w*";

fn re_if() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bif\s*\("))
}

fn re_zero() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r">\s*0[uU]\b"))
}

fn re_brace() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\{"))
}

fn re_cast_u() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"^\(\s*(?:u32|unsigned(?:\s+int)?)\s*\)\s*"))
}

fn re_cast_s() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"^\(\s*(?:u32|s32|unsigned(?:\s+int)?|int)\s*\)\s*"))
}

fn re_stored() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*([^;=]+);")))
}

fn re_any_zero() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(&format!(r"^[ \t]*({IDENT}) = 0;[ \t]*\n")))
}

fn re_goto() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bgoto\s+(\w+)"))
}

fn space(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn strip_cast<'a>(r: &Regex, t: &'a [char]) -> &'a [char] {
    if let Some(m) = r.match_at(t, 0) {
        &t[m[1].unwrap()..]
    } else {
        t
    }
}

fn left_operand(clean: &[char], start: usize, operator: usize) -> Option<usize> {
    let mut depth: i64 = 0;
    let mut at = operator;
    while at > start {
        at -= 1;
        if clean[at] == ')' {
            depth += 1;
        } else if clean[at] == '(' {
            if depth == 0 {
                return Some(at + 1);
            }
            depth -= 1;
        } else if depth == 0 && at > 0 && ((clean[at - 1] == '&' && clean[at] == '&') || (clean[at - 1] == '|' && clean[at] == '|')) {
            return Some(at + 1);
        }
    }
    None
}

fn sinks(clean: &[char], low: usize, maxima: &[(Text, usize)]) -> Vec<Edit> {
    let mut edits: Vec<Edit> = vec![];
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    let eq_zero = cs("=0");
    let _ = eq_zero;
    for (local, test) in maxima {
        let local_esc: String = escape(local).iter().collect();
        let own = re_m(&format!(r"^([ \t]*){local_esc} = 0;[ \t]*\n")).find_all(&clean[..*test]);
        let Some(here) = own.last() else { continue };
        let here_start = here[0].unwrap();
        if here_start < low {
            continue;
        }
        let indent = group(clean, here, 1);
        for other in re_any_zero().find_all(&clean[..here_start]).into_iter().rev() {
            let other_start = other[0].unwrap();
            let other_end = other[1].unwrap();
            if other_start < low || taken.contains(&other_start) {
                break;
            }
            let name = group(clean, &other, 1);
            let between = &clean[other_end..here_start];
            let name_esc: String = escape(name).iter().collect();
            if strip(between).is_empty()
                || re(&format!(r"(?<![\w.>]){name_esc}(?!\w)")).search(between, 0).is_some()
            {
                continue;
            }
            let missing_label = re_goto().find_all(between).into_iter().any(|gm| {
                let lbl: String = escape(group(between, &gm, 1)).iter().collect();
                re_m(&format!(r"^\s*{lbl}\s*:")).search(between, 0).is_none()
            });
            if missing_label {
                continue;
            }
            taken.insert(other_start);
            edits.push((other_start, other_end, vec![]));
            let mut ins = indent.to_vec();
            ins.extend_from_slice(name);
            ins.extend(" = 0;\n".chars());
            edits.push((here_start, here_start, ins));
            break;
        }
    }
    edits
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let low = part.opening;
    let high = part.end;
    let mut edits: Vec<Edit> = vec![];
    let mut maxima: Vec<(Text, usize)> = vec![];
    let eq_zero = cs("=0");
    for test in finditer(re_if(), clean, low, high) {
        let opened = test[1].unwrap() - 1;
        let closed = close(clean, opened, '(', ')')?;
        let brace = if closed + 1 <= clean.len() {
            re_brace().match_at(clean, closed + 1)
        } else {
            None
        };
        let Some(brace) = brace else { continue };
        let block_open = brace[1].unwrap() - 1;
        let block_close = close(clean, block_open, '{', '}')?;
        let block = slice(clean, block_open, block_close + 1);
        for zero in finditer(re_zero(), clean, opened, closed) {
            let Some(begin) = left_operand(clean, opened, zero[0].unwrap()) else { continue };
            let compared = strip(&clean[begin..zero[0].unwrap()]);
            let value = strip_cast(re_cast_u(), compared);
            let value_sp = space(value);
            for stored in re_stored().find_all(block) {
                let local = group(block, &stored, 1);
                let right = strip_cast(re_cast_s(), group(block, &stored, 2));
                if space(right) != value_sp {
                    continue;
                }
                let local_esc: String = escape(local).iter().collect();
                let before_re = re(&format!(
                    r"(?<![\w.>]){local_esc}\s*([-+*/|&^]?=(?!=)\s*[^;]*|\+\+|--);"
                ));
                let before = before_re.find_all(&clean[low..test[0].unwrap()]);
                if let Some(last_b) = before.last() {
                    if space(group(&clean[low..test[0].unwrap()], last_b, 1)) == eq_zero {
                        let local_s: String = local.iter().collect();
                        edits.push((zero[0].unwrap(), zero[1].unwrap(), cs(&format!("> (u32) {local_s}"))));
                        maxima.push((local.to_vec(), test[0].unwrap()));
                        break;
                    }
                }
            }
        }
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    let fam = cs(FAMILY);
    let mut out = vec![(fam.clone(), edit(source, &edits))];
    let sunk = sinks(clean, low, &maxima);
    if !sunk.is_empty() {
        let mut combined = edits;
        combined.extend(sunk);
        out.insert(0, (fam, edit(source, &combined)));
    }
    Some(out)
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_running_max.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            Some(
                variants(&text(a[0]), &text(a[1]))
                    .map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            )
        }
        _ => None,
    }
}
