//! inverted_guard_ladder.py: m2c's nested `!=` ladder, written as the equality chain it came from, all levels at once.
//! Public: [`variants`]`(source, name)`. Complete for every argument.
use super::arm_pointer_update_inline;
use super::csource::{blank, find, strip};
use super::goto_structure_repairs::{self, Arena, Part, St};
use super::pattern_repairs::{close, group, lstrip, re, slice};
use super::{cs, wave21a_util::encode};

type Text = Vec<char>;

pub const FAMILY: &str = "inverted_guard_ladder";

fn test(cond: &[char]) -> Option<(Text, Text, Text)> {
    let m = re(r"\s*([A-Za-z_]\w*)\s*([!=])=\s*(-?(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)\s*\Z").match_at(cond, 0)?;
    Some((group(cond, &m, 1).to_vec(), group(cond, &m, 2).to_vec(), group(cond, &m, 3).to_vec()))
}

/// `_only_if(part)`: the one `if` a block holds.
fn only_if(a: &Arena, part: &Part) -> Option<usize> {
    let l = &a.lists[part.list];
    (l.len() == 1 && a.sts[l[0]].kind == "if").then(|| l[0])
}

fn arm(source: &[char], part: &Part) -> Text {
    let text = strip(slice(source, part.open, part.close));
    if part.block {
        text.to_vec()
    } else {
        let mut o = cs("{ ");
        o.extend_from_slice(text);
        o.extend_from_slice(&cs(" }"));
        o
    }
}

fn column(source: &[char], at: usize) -> usize {
    let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let seg = &source[line..at];
    seg.len() - lstrip_spaces(seg).len()
}

fn lstrip_spaces(t: &[char]) -> &[char] {
    let n = t.iter().take_while(|&&c| c == ' ').count();
    &t[n..]
}

fn cond_of(source: &[char], s: &St) -> Text {
    let (a, b) = s.cond.unwrap();
    slice(source, a, b).to_vec()
}

/// `_ladder(source, stmt)`: the chain text and the number of levels turned around.
fn ladder(source: &[char], a: &Arena, id: usize) -> Option<(Text, usize)> {
    let stmt = &a.sts[id];
    let cond = cond_of(source, stmt);
    let (x, op, k) = test(&cond)?;
    let then = stmt.then.as_ref().unwrap();
    let inner = only_if(a, then);
    if op == ['!'] {
        if let (Some(other), Some(inner)) = (stmt.other.as_ref(), inner) {
            if let Some(rest) = ladder(source, a, inner) {
                let (ix, _, _) = test(&cond_of(source, &a.sts[inner])).unwrap();
                if ix == x {
                    let mut first = cs("if (");
                    first.extend_from_slice(&x);
                    first.extend_from_slice(&cs(" == "));
                    first.extend_from_slice(&k);
                    first.extend_from_slice(&cs(") "));
                    first.extend_from_slice(&arm(source, other));
                    let extra = column(source, a.sts[inner].start) as isize - column(source, stmt.start) as isize;
                    let n = extra.max(0) as usize;
                    let mut turned: Text = vec![];
                    let t = &rest.0;
                    let mut i = 0;
                    while i < t.len() {
                        turned.push(t[i]);
                        if t[i] == '\n' && t[i + 1..].len() >= n && t[i + 1..i + 1 + n].iter().all(|&c| c == ' ') {
                            i += n;
                        }
                        i += 1;
                    }
                    first.extend_from_slice(&cs(" else "));
                    first.extend_from_slice(&turned);
                    return Some((first, rest.1 + 1));
                }
            }
        }
    }
    Some((strip(slice(source, stmt.start, stmt.end)).to_vec(), 0))
}

pub fn flatten(source: &[char], name: &[char]) -> Option<Text> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}')?;
    let mut a = Arena { sts: vec![], lists: vec![] };
    let root = a.parse(&clean, opening + 1, end - 1).ok()?;
    let ids = a.lists[root].clone();
    for (id, _) in a.walked(&ids) {
        if a.sts[id].kind != "if" {
            continue;
        }
        if let Some((text, n)) = ladder(source, &a, id) {
            if n > 0 {
                let s = &a.sts[id];
                let mut o = source[..s.start].to_vec();
                o.extend_from_slice(&text);
                o.extend_from_slice(&source[s.end..]);
                return Some(o);
            }
        }
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let mut starts: Vec<Text> = vec![];
    if re(r"\bgoto\b").search(source, 0).is_some() {
        starts.extend(
            goto_structure_repairs::variants(source, name)
                .into_iter()
                .filter(|(f, _)| *f == cs("goto_shared_tail"))
                .map(|(_, t)| t)
                .take(2),
        );
    }
    starts.push(source.to_vec());
    for start in starts {
        let Some(flat) = flatten(&start, name) else { continue };
        let mut children: Vec<Text> = arm_pointer_update_inline::variants(&flat, name).into_iter().map(|(_, t)| t).collect();
        children.push(flat);
        return children.into_iter().map(|t| (FAMILY, t)).collect();
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "inverted_guard_ladder.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(encode(&variants(&text(a[0]), &text(a[1]))))
        }
        _ => None,
    }
}
