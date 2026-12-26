//! store_run_post_increment.py: a run of stores `p[0] = ..; p[1] = ..;` rewritten with the first ones stepping the pointer
//! (`*p++ = a;`). `None` (Python raises): an index like `01` that `int(k, 0)` rejects, or one beyond 128 bits.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{grp, int0, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "store_run_post_increment";
const LIMIT: usize = 6;

fn strip(t: &[char]) -> &[char] { super::csource::strip(t) }

fn in_loop(clean: &[char], opening: usize, position: usize) -> bool {
    let do_ = re(r"\bdo\Z");
    let loop_ = re(r"\b(?:for|while)\s*\([^{}]*\)\Z");
    let mut stack: Vec<bool> = vec![];
    for i in opening + 1..position {
        if clean[i] == '{' {
            let head = super::pattern_repairs::rstrip(slice(clean, opening.max(i.saturating_sub(200)), i));
            stack.push(do_.search(head, 0).is_some() || loop_.search(head, 0).is_some());
        } else if clean[i] == '}' && !stack.is_empty() {
            stack.pop();
        }
    }
    stack.iter().any(|&b| b)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let store = re(&format!(
        r"(?:\*\s*({IDENT})|(?<![\w.>])({IDENT})\s*\[\s*(0x[0-9A-Fa-f]+|\d+)\s*\])\s*=(?!=)\s*([^;{{}}=]+);"
    ));
    let hits = finditer(&store, &clean, part.opening, part.end);
    let pointer_of = |h: &Vec<Option<usize>>| -> Text {
        grp(&clean, h, 2).or(grp(&clean, h, 1)).unwrap().to_vec()
    };
    let index_of = |h: &Vec<Option<usize>>| -> Option<Option<u128>> {
        match grp(&clean, h, 3) {
            Some(k) => match int0(k) { Ok(Some(v)) => Some(Some(v)), Ok(None) => None, Err(()) => None },
            None => Some(None),
        }
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut taken = 0usize;
    for first in 0..hits.len() {
        if first < taken { continue; }
        let pointer = pointer_of(&hits[first]);
        let mut run = vec![first];
        for k in first + 1..hits.len() {
            let hit = &hits[k];
            let index = index_of(hit)?.unwrap_or(0);
            let last = &hits[*run.last().unwrap()];
            if pointer_of(hit) != pointer || index != run.len() as u128 || !strip(slice(&clean, last[1].unwrap(), hit[0].unwrap())).is_empty() {
                break;
            }
            run.push(k);
        }
        if run.len() < 2 { continue; }
        if grp(&clean, &hits[run[0]], 3).is_some() && index_of(&hits[run[0]])?.unwrap_or(0) != 0 { continue; }
        taken = first + run.len();
        let p: String = escape(&pointer).iter().collect();
        let word = re(&format!(r"(?<![\w.>]){p}\b"));
        let r0 = hits[run[0]][0].unwrap();
        // (a pointer to a named type, or to `__typeof__(..)`, as the library's own rules declare one)
        if re(&format!(r"(?:\b{IDENT}|\b__typeof__\s*\([^;{{}}]*\))\s*\*\s*{p}\s*[;=]")).search(slice(&clean, part.opening, r0), 0).is_none() { continue; }
        if re(r"(?:\A|[;{}:])\s*\Z").search(slice(&clean, 0, r0), 0).is_none() { continue; }
        if run.iter().any(|&h| word.search(grp(&clean, &hits[h], 4).unwrap(), 0).is_some()) { continue; }
        let tail = slice(&clean, hits[*run.last().unwrap()][1].unwrap(), part.end);
        if word.search(tail, 0).is_some() || re(r"\bgoto\b").search(tail, 0).is_some() || in_loop(&clean, part.opening, r0) { continue; }
        let mut seen = vec![];
        for steps in [1usize, run.len() - 1] {
            if seen.contains(&steps) { continue; }
            seen.push(steps);
            let mut edits: Vec<Edit> = vec![];
            for (index, &h) in run.iter().enumerate() {
                let hit = &hits[h];
                let (hs, he) = span(hit, 0);
                let mut target: Text = if index < steps { cs("*") } else { vec![] };
                target.extend_from_slice(&pointer);
                if index < steps { target.extend(cs("++")); } else { target.extend(cs(&format!("[{}]", index - steps))); }
                let eq = clean[hs..].iter().position(|&c| c == '=').unwrap() + hs;
                let value = strip(slice(source, eq + 1, he - 1));
                let mut t = target;
                t.extend(cs(" = "));
                t.extend_from_slice(value);
                t.push(';');
                edits.push((hs, he, t));
            }
            out.push((cs(FAMILY), edit(source, &edits)));
        }
        if out.len() >= LIMIT { break; }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_run_post_increment.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_a_pointer_declared_by_name_or_by_typeof() {
        for kind in ["u8 ", "__typeof__(g->text[0]) "] {
            let source = format!("void f(int c) {{\n    {kind}*p;\n    p = find(c);\n    *p = c;\n    p[1] = 0;\n}}\n");
            let made: Vec<String> = variants(&cs(&source), &cs("f")).unwrap().iter().map(|(_, t)| t.iter().collect()).collect();
            assert!(made.contains(&source.replace("*p = c;\n    p[1] = 0;", "*p++ = c;\n    p[0] = 0;")), "{kind}: {made:?}");
        }
        assert!(variants(&cs("void f(int c) {\n    *p = c;\n    p[1] = 0;\n}\n"), &cs("f")).unwrap().is_empty());
    }
}
