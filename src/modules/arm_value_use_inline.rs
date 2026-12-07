//! A value each arm of an `if`/`else` assigns and the very next statement reads once, written into that statement
//! in each arm instead: `if (c) { d = A; } else { d = B; } x = f(d);` becomes
//! `if (c) { x = f(A); } else { x = f(B); }`.
//!
//! m2c (and a first hand draft) keep the chosen value in a local and use it after the join. When the game wrote the
//! whole expression in each arm, GCC 2.7.2's cross-jumping merges the arms' common tail (the conversion and the
//! multiply), but the operand loads the expression needs stay in each arm, scheduled into the `j`'s delay slot and
//! repeated on the fall-through path. The local form loads them once, before the branch. Seen on a 839-instruction
//! N64 sprite display-list builder (KMC GCC 2.7.2 `-O2 -g`): `fx = -((w - off) * sx)` per arm, 450 -> 130.
//! `variants(source, name)` answers `(family, new_source)` pairs: each site alone, then all sites together.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, re};
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;
use crate::scan::py_isspace;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_value_use_inline",
    families: &["arm_value_use_inline"],
    needs: &["source", "name"],
    order: 501,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "arm_value_use_inline";
const LIMIT: usize = 8;

fn skip(t: &[char], mut at: usize) -> usize {
    while at < t.len() && py_isspace(t[at]) {
        at += 1;
    }
    at
}

fn word(name: &str) -> Regex {
    re(&format!(r"(?<![\w.])(?<!->){name}\b"))
}

/// `VAR = EXPR;` as the whole of an arm's text, or None.
fn single_assign(clean: &[char], source: &[char], span: (usize, usize)) -> Option<(String, Text)> {
    let text = &clean[span.0..span.1];
    if text.iter().any(|&c| c == '{' || c == '}' || c == '#') || text.iter().filter(|&&c| c == ';').count() != 1 {
        return None;
    }
    let m = re(r"\s*([A-Za-z_]\w*)\s*=(?!=)\s*([^;]+);\s*\Z").match_at(text, 0)?;
    let var: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
    let value = strip(&source[span.0 + m[4].unwrap()..span.0 + m[5].unwrap()]).to_vec();
    Some((var, value))
}

/// No assignment, increment or call: the expression can be evaluated in another place.
fn pure(value: &[char]) -> bool {
    let bad = re(r"(?<![=!<>])=(?!=)|\+\+|--|[A-Za-z_]\w*\s*\(");
    bad.search(value, 0).is_none()
}

fn simple(value: &[char]) -> bool {
    re(r"(?:[A-Za-z_]\w*(?:(?:->|\.)[A-Za-z_]\w*)*|-?(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)\Z").match_at(value, 0).is_some()
}

struct Site {
    start: usize,
    stop: usize,
    text: Text,
}

fn arm_text(source: &[char], span: (usize, usize), line: &[char]) -> Text {
    let old = &source[span.0..span.1];
    let pad: Text = re(r"\n([ \t]+)\S").search(old, 0).map_or_else(|| cs("        "), |m| old[m[2].unwrap()..m[3].unwrap()].to_vec());
    let closing: Text = match old.iter().rposition(|&c| c == '\n') {
        Some(p) => old[p..].to_vec(),
        None => cs(" "),
    };
    let mut r = vec!['\n'];
    r.extend(pad);
    r.extend_from_slice(line);
    r.extend(closing);
    r
}

fn sites(source: &[char], clean: &[char], start: usize, end: usize) -> Vec<Site> {
    let mut out = vec![];
    let keyword = re(r"\s*else\s*\{");
    let statement = re(r"([^;{}#]+);");
    let control = re(r"(?<![\w.])(?:if|else|for|while|do|switch|case|default|goto|return|break|continue)\b|(?<!\?):(?!:)");
    for hit in finditer(&re(r"(?<![\w.])if\s*\("), clean, start, end) {
        let Some(after) = close(clean, hit[1].unwrap() - 1, '(', ')') else { continue };
        let first = skip(clean, after);
        if clean.get(first) != Some(&'{') {
            continue;
        }
        let Some(first_end) = close(clean, first, '{', '}') else { continue };
        let Some(k) = keyword.match_at(clean, first_end) else { continue };
        let second = k[1].unwrap() - 1;
        let Some(second_end) = close(clean, second, '{', '}') else { continue };
        let (a, b) = ((first + 1, first_end - 1), (second + 1, second_end - 1));
        let (Some((var, left)), Some((other, right))) = (single_assign(clean, source, a), single_assign(clean, source, b)) else { continue };
        if var != other || !pure(&left) || !pure(&right) {
            continue;
        }
        // The statement right after the join: `LHS = RHS;` reading VAR once and not writing it.
        let next = skip(clean, second_end);
        if clean.get(next).is_some_and(|&c| c == '}') {
            continue;
        }
        let Some(sm) = statement.match_at(clean, next) else { continue };
        let stop = sm[1].unwrap();
        let use_clean = &clean[next..stop];
        if control.search(use_clean, 0).is_some() {
            continue;
        }
        let w = word(&var);
        if w.find_all(use_clean).len() != 1 {
            continue;
        }
        let Some(um) = re(r"\s*([A-Za-z_][\w.>\-\[\]]*)\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)").match_at(use_clean, 0) else { continue };
        let lhs: String = use_clean[um[2].unwrap()..um[3].unwrap()].iter().collect();
        if lhs == var || re(&format!(r"(?<![\w.]){var}\s*(?:\+\+|--)|(?:\+\+|--)\s*{var}\b")).search(use_clean, 0).is_some() {
            continue;
        }
        // VAR must be dead after the use: its next mention (if any) is a plain assignment.
        let rest = &clean[stop..end];
        if let Some(later) = w.search(rest, 0) {
            if re(r"\s*=(?!=)").match_at(rest, later[1].unwrap()).is_none() {
                continue;
            }
        }
        let use_text = strip(&source[next..stop]).to_vec();
        let mut lines = vec![];
        for value in [&left, &right] {
            let mut put: Text = vec![];
            if simple(value) {
                put.extend_from_slice(value);
            } else {
                put.push('(');
                put.extend_from_slice(value);
                put.push(')');
            }
            let m = w.search(&use_text, 0);
            let Some(m) = m else { break };
            let mut line = use_text[..m[0].unwrap()].to_vec();
            line.extend(put);
            line.extend_from_slice(&use_text[m[1].unwrap()..]);
            lines.push(line);
        }
        if lines.len() != 2 {
            continue;
        }
        let mut text = source[hit[0].unwrap()..a.0].to_vec();
        text.extend(arm_text(source, a, &lines[0]));
        text.extend_from_slice(&source[a.1..b.0]);
        text.extend(arm_text(source, b, &lines[1]));
        text.extend_from_slice(&source[b.1..second_end]);
        out.push(Site { start: hit[0].unwrap(), stop, text });
    }
    out
}

fn apply(source: &[char], edits: &[&Site]) -> Text {
    let mut e: Vec<&&Site> = edits.iter().collect();
    e.sort_by_key(|s| std::cmp::Reverse(s.start));
    let mut out = source.to_vec();
    for s in e {
        let mut n = out[..s.start].to_vec();
        n.extend_from_slice(&s.text);
        n.extend_from_slice(&out[s.stop..]);
        out = n;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let all = sites(source, &clean, opening, end);
    let mut apart: Vec<&Site> = vec![];
    for site in &all {
        if apart.last().is_none_or(|last| site.start >= last.stop) {
            apart.push(site);
        }
    }
    let mut result: Vec<Text> = vec![];
    for site in &apart {
        result.push(apply(source, &[site]));
    }
    if apart.len() > 1 {
        result.push(apply(source, &apart));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for t in result {
        if t != source && !out.iter().any(|(_, o)| *o == t) {
            out.push((cs(FAMILY), t));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_value_use_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(T *t, O *o) {\n    s32 d;\n    f32 fx;\n    f32 fy;\n    if (o->flags & 8) {\n        d = t->w - t->x;\n    } else {\n        d = t->x;\n    }\n    fx = -(d * o->sx);\n    if (o->flags & 0x10) {\n        d = t->h - t->y;\n    } else {\n        d = t->y;\n    }\n    fy = d * o->sy;\n    g(fx, fy);\n}\n";

    #[test]
    fn writes_the_use_into_each_arm() {
        let v = variants(&cs(SRC), &cs("f"));
        assert_eq!(v.len(), 3);
        let both: String = v[2].1.iter().collect();
        assert!(both.contains("        fx = -((t->w - t->x) * o->sx);\n    } else {\n        fx = -(t->x * o->sx);\n    }\n    if"));
        assert!(both.contains("        fy = (t->h - t->y) * o->sy;\n    } else {\n        fy = t->y * o->sy;\n    }\n    g(fx, fy);"));
        let first: String = v[0].1.iter().collect();
        assert!(first.contains("fx = -(t->x * o->sx);") && first.contains("fy = d * o->sy;"));
    }

    #[test]
    fn leaves_a_value_read_later() {
        let src = "void f(T *t) {\n    s32 d;\n    if (t->a) {\n        d = t->w;\n    } else {\n        d = t->x;\n    }\n    t->y = d + 1;\n    t->z = d;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_calls_in_place() {
        let src = "void f(T *t) {\n    s32 d;\n    if (t->a) {\n        d = g();\n    } else {\n        d = t->x;\n    }\n    t->y = d + 1;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
