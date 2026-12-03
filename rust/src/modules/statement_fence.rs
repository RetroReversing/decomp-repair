//! statement_fence.py: one-shot `do { ... } while (0);` fences round straight-line statements.
//! Public: [`variants`]`(source, name)`, [`LIMIT`], [`STORES`]. Complete. `None` (`ni`) where the Python raises or
//! never ends (`statement_across_call._statements` on a malformed `do {} while`).
use super::csource::{strip, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice, slice_from, Edit};
use super::statement_across_call::{blocks, has_call, statements};
use super::{cs, escape};

type Text = Vec<char>;
type Out = Vec<(String, Text)>;

const FAMILY_RUN: &str = "fence_initialiser_run";
const FAMILY_DEEP: &str = "fence_statement_deep";
const FAMILY_BEFORE_CALL: &str = "fence_store_before_call";
pub const LIMIT: usize = 8;
pub const STORES: usize = 4;

fn lvalue() -> String {
    r"(?:\*\s*)?@I(?:\s*(?:->|\.)\s*@I|\s*\[[^\];{}]*\])*".replace("@I", IDENT)
}
fn constant() -> crate::pyre::Regex {
    re(&format!(r"(?:{}\s*=(?!=)\s*-?\s*(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d*)?[fFuU]*)\s*;)\Z", lvalue()))
}
fn arithmetic() -> crate::pyre::Regex {
    re(&format!(r"(?:{}\s*=(?!=)\s*[^;{{}}=]*[-+*/<>&|][^;{{}}=]*;)\Z", lvalue()))
}
fn store() -> crate::pyre::Regex {
    let p = r"(?:(?:M2C_FIELD\s*\([^()]*\)|\*\s*\([^;{}=]*|@I(?:\s*(?:->|\.)\s*@I|\s*\[[^\];{}]*\])+)\s*=(?!=)\s*@I\s*;)\Z".replace("@I", IDENT);
    re(&p)
}

fn fence(text: &[char], depth: usize) -> Text {
    let mut inner = text.to_vec();
    for _ in 0..depth {
        let mut next = cs("do { ");
        next.extend_from_slice(&inner);
        next.extend(cs(" } while (0);"));
        inner = next;
    }
    inner
}

/// `_in_fence(clean, start, part_opening)`.
fn in_fence(clean: &[char], start: usize, opening: usize) -> bool {
    let mut depth = 0i64;
    let mut at = start;
    let seg = slice(clean, opening, start);
    for &c in seg.iter().rev() {
        at -= 1;
        depth += match c {
            '}' => 1,
            '{' => -1,
            _ => 0,
        };
        if depth < 0 {
            if re(r"\bdo\s*\Z").search(rstrip(slice(clean, opening, at)), 0).is_none() {
                return false;
            }
            let mut level = 0i64;
            for close in at..clean.len() {
                level += match clean[close] {
                    '{' => 1,
                    '}' => -1,
                    _ => 0,
                };
                if level == 0 {
                    return re(r"\s*while\s*\(\s*0\s*\)").match_at(slice_from(clean, close + 1), 0).is_some();
                }
            }
            return false;
        }
    }
    false
}

fn indent_before(source: &[char], start: usize) -> Text {
    let from = source[..start.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    source[from..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()
}

fn replace_all(t: &[char], needle: &[char], with: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(needle) {
            out.extend_from_slice(with);
            i += needle.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Out> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(region, 0).is_some() || re_m(r"^\s*#").search(region, 0).is_some() {
        return Some(vec![]);
    }
    let constant_re = constant();
    let arith_re = arithmetic();
    let store_re = store();
    let (mut runs, mut deep, mut stores): (Vec<(usize, usize)>, Vec<(usize, usize)>, Vec<(usize, usize)>) = (vec![], vec![], vec![]);
    let value_re = re(r"\bD_\w+|\bM2C_FIELD\b|->|\*\s*\(");
    for (lo, hi) in blocks(clean, part.opening + 1, part.end) {
        let everything = statements(clean, lo, hi)?;
        // _store_before_call
        for pair in everything.windows(2) {
            let ((start, end, c1), (after, stop, c2)) = (pair[0], pair[1]);
            if c1 || c2 {
                continue;
            }
            if store_re.match_at(strip(slice(clean, start, end)), 0).is_some() && has_call(clean, after, stop) && !in_fence(clean, start, part.opening) {
                stores.push((start, end));
            }
        }
        let mut index = 0;
        while index < everything.len() {
            let (start, end, compound) = everything[index];
            let text = strip(slice(clean, start, end));
            if !compound && constant_re.match_at(text, 0).is_some() && !in_fence(clean, start, part.opening) {
                let mut last = index;
                while last + 1 < everything.len()
                    && last - index < 2
                    && !everything[last + 1].2
                    && constant_re.match_at(strip(slice(clean, everything[last + 1].0, everything[last + 1].1)), 0).is_some()
                {
                    last += 1;
                }
                if last > index {
                    runs.push((start, everything[last].1));
                }
                index = last + 1;
                continue;
            }
            index += 1;
        }
        for &(start, end, compound) in &everything {
            if compound {
                continue;
            }
            let text = strip(slice(clean, start, end));
            if in_fence(clean, start, part.opening) || has_call(clean, start, end) {
                continue;
            }
            if arith_re.match_at(text, 0).is_some() && constant_re.match_at(text, 0).is_none() {
                let eq = text.iter().position(|&c| c == '=').unwrap();
                let (lhs, rhs) = (strip(&text[..eq]), &text[eq + 1..]);
                if value_re.search(rhs, 0).is_some() {
                    let pat: String = format!(r"(?<![\w.>]){}\b", escape(lhs).iter().collect::<String>());
                    let rest = slice(clean, end, part.end);
                    if finditer(&re(&pat), rest, 0, rest.len()).len() >= 2 {
                        deep.push((start, end));
                    }
                }
            }
        }
    }
    let mut out: Out = vec![];
    for &(start, end) in runs.iter().take(2) {
        let indent = indent_before(source, start);
        let mut needle = vec!['\n'];
        needle.extend_from_slice(&indent);
        let body = replace_all(strip(slice(source, start, end)), &needle, &[' ']);
        let squeezed = sub(&re(r"\s+"), &body, &[' ']);
        out.push((FAMILY_RUN.to_string(), edit(source, &[(start, end, fence(&squeezed, 1))] as &[Edit])));
    }
    for &(start, end) in deep.iter().take(2) {
        for depth in [4usize, 2] {
            out.push((FAMILY_DEEP.to_string(), edit(source, &[(start, end, fence(strip(slice(source, start, end)), depth))] as &[Edit])));
        }
    }
    out.truncate(LIMIT);
    for &(start, end) in stores.iter().take(STORES) {
        out.push((FAMILY_BEFORE_CALL.to_string(), edit(source, &[(start, end, fence(strip(slice(source, start, end)), 1))] as &[Edit])));
    }
    let mut seen: Out = vec![];
    for item in out {
        if item.1 != source && !seen.contains(&item) {
            seen.push(item);
        }
    }
    Some(seen)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "statement_fence.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
