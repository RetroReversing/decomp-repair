//! loop_entry_reset_repairs.py: a loop counter that is 0 on every path into a second loop but assigned only inside a
//! conditional before it; `counter = 0;` is written just before the later loop's initialisers.
use super::cs;
use super::integer_repair_support::view;
use super::line_scan::{apply, lines, loops};
use super::pattern_repairs::{group, re};

const FAMILY: &str = "loop_entry_counter_reset";

/// `variants(source, name)`: one child per loop counter that matches the shape.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = lines(&part, source);
    let counter_re = re(r"while \(([A-Za-z_]\w*) <");
    let init = re(r"(?:[A-Za-z_]\w* = (?:-?(?:0[xX][0-9A-Fa-f]+|\d+)|[A-Za-z_]\w*);)\Z");
    let mut out = vec![];
    for (d, opening, closing, loop_while) in loops(&body) {
        let Some(hit) = counter_re.match_at(body[loop_while].stripped(), 0) else { continue };
        let c: String = group(body[loop_while].stripped(), &hit, 1).iter().collect();
        let step = re(&format!(r"(?:{c} (?:\+= 1|= {c} \+ 1);)\Z"));
        if !body[opening..closing].iter().any(|l| step.match_at(l.stripped(), 0).is_some()) {
            continue;
        }
        let mut first = d;
        while first > 0 && init.match_at(body[first - 1].stripped(), 0).is_some() {
            first -= 1;
        }
        let assigns = re(&format!(r"{c} =(?!=)"));
        if (first..d).any(|k| assigns.match_at(body[k].stripped(), 0).is_some()) {
            continue;
        }
        let zero = re(&format!(r"(?:{c} = 0;)\Z"));
        if !(0..first).any(|k| zero.match_at(body[k].stripped(), 0).is_some() && body[k].indent().len() > body[d].indent().len()) {
            continue;
        }
        let mut text: Vec<char> = body[d].indent().to_vec();
        text.extend(cs(&format!("{c} = 0;\n")));
        out.push((cs(FAMILY), apply(source, &[(body[first].start, body[first].start, text)])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_entry_reset_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
