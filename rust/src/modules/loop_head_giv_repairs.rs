//! loop_head_giv_repairs.py: a pointer derived from the walking pointer, recomputed at the loop's tail, defined at the
//! loop's head instead.
use super::cs;
use super::integer_repair_support::view;
use super::line_scan::{apply, lines, loops};
use super::pattern_repairs::{group, re};

const FAMILY: &str = "loop_head_pointer_giv";

/// `variants(source, name)`: one child per `do { } while` loop whose tail recomputes a derived pointer.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = lines(&part, source);
    let derived_re = re(r"(?:([A-Za-z_]\w*) = ([A-Za-z_]\w*) \+ (?:0[xX][0-9A-Fa-f]+|\d+);\s*)\Z");
    let step_re = re(r"(?:([A-Za-z_]\w*) \+= (?:0[xX][0-9A-Fa-f]+|\d+);\s*)\Z");
    let mut out = vec![];
    for (d, opening, closing, _) in loops(&body) {
        if d == 0 || closing - opening < 3 {
            continue;
        }
        let (before, tail, step) = (&body[d - 1], &body[closing - 1], &body[closing - 2]);
        let Some(derived) = derived_re.match_at(tail.stripped(), 0) else { continue };
        let Some(walked) = step_re.match_at(step.stripped(), 0) else { continue };
        if before.stripped() != tail.stripped() || group(step.stripped(), &walked, 1) != group(tail.stripped(), &derived, 2) {
            continue;
        }
        let first = &body[opening + 1];
        let mut head: Vec<char> = first.indent().to_vec();
        head.extend_from_slice(tail.stripped());
        head.push('\n');
        let edits = [(before.start, before.end, vec![]), (body[opening].end, body[opening].end, head), (tail.start, tail.end, vec![])];
        out.push((cs(FAMILY), apply(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_head_giv_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
