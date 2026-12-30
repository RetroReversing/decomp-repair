//! A parameter that is dead once it has been copied to a local, reused as the variable of a later value: the pseudo then
//! spans entry to the later uses, conflicts with what is live at the copy, and GCC 2.7.2 gives it the target's register.
//! (`dt = timeStep; ... force = limit / k; use(force)` -> `dt = timeStep; ... timeStep = limit / k; use(timeStep)`.)

use super::integer_repair_support::{edit, view, IDENT};
use super::parameter_copy_drop_repairs::{norm, parameters, TYPE};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "dead_parameter_reuse";
const LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dead_parameter_reuse",
    families: &["dead_parameter_reuse"],
    needs: &["source", "name"],
    order: 176,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn mentions(body: &[char], name: &str) -> Vec<(usize, usize)> {
    finditer(&re(&format!(r"(?<![\w.>])(?<!->){name}\b")), body, 0, body.len())
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    // Order of the text is order of execution only without a way back.
    if re_m(r"\b(?:goto|asm|__asm__|setjmp)\b|^\s*#").search(body, 0).is_some() {
        return vec![];
    }
    let base = part.opening + 1;
    let depth = |to: usize| body[..to].iter().fold(0i32, |d, &c| d + (c == '{') as i32 - (c == '}') as i32);
    let declaration = re_m(&format!(r"^[ \t]*({TYPE}(?:[ \t]*\*)*)[ \t]*\b({IDENT})[ \t]*;[ \t]*\n"));
    let locals = finditer(&declaration, body, 0, body.len());
    let mut out: Vec<(Text, Text)> = vec![];
    for (parameter, kind) in parameters(&part) {
        let p: String = parameter.iter().collect();
        let copy = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=\s*{p}\s*;"));
        let copies = finditer(&copy, body, 0, body.len());
        let [hit] = copies.as_slice() else { continue };
        let (from, to) = (hit[0].unwrap(), hit[1].unwrap());
        // The copy runs once on every path, and nothing reads or writes the parameter after it.
        if depth(from) != 0 || mentions(body, &p).iter().any(|m| m.0 >= to) || re(&format!(r"(?&)\s*{p}\b")).search(body, 0).is_some() {
            continue;
        }
        let taken = group(body, hit, 1);
        for local in &locals {
            let v: String = group(body, local, 2).iter().collect();
            let mut spelled = norm(group(body, local, 1));
            spelled.retain(|&c| c != ' ');
            let mut wanted = kind.clone();
            wanted.retain(|&c| c != ' ');
            if spelled != wanted || group(body, local, 2) == taken {
                continue;
            }
            let (declared_from, declared_to) = (local[0].unwrap(), local[1].unwrap());
            let uses: Vec<(usize, usize)> = mentions(body, &v).into_iter().filter(|m| m.0 < declared_from || m.0 >= declared_to).collect();
            let assigned = re(r"\s*=(?!=)");
            // Every use comes after the copy, the first of them an assignment, and its address is never taken.
            if uses.first().map_or(true, |&(s, e)| s < to || assigned.match_at(&body[e..], 0).is_none())
                || re(&format!(r"(?&)\s*{v}\b")).search(body, 0).is_some()
            {
                continue;
            }
            let mut edits: Vec<Edit> = vec![(base + declared_from, base + declared_to, vec![])];
            edits.extend(uses.iter().map(|&(s, e)| (base + s, base + e, parameter.clone())));
            edits.sort_by_key(|e| e.0);
            out.push((cs(FAMILY), edit(source, &edits)));
            if out.len() == LIMIT {
                return out;
            }
        }
    }
    computed_from(source, &part.opening, body, &parameters(&part), &locals, &mut out);
    out
}

/// A local whose value is computed last from the parameter, which nothing reads again: the parameter takes it, as
/// `r = (s32) n - q * 10;` written `n = (s32) n - q * 10;`. Only for a local differing from the parameter in signedness
/// (`s32`/`u32`; the same type is the copy families' work), its reads cast back to its own type, so each sees the value it did.
fn computed_from(
    source: &[char],
    opening: &usize,
    body: &[char],
    parameters: &[(Text, Text)],
    locals: &[Vec<Option<usize>>],
    out: &mut Vec<(Text, Text)>,
) {
    // text order must be the order of execution
    if re(r"\b(?:for|while|do|goto)\b").search(body, 0).is_some() {
        return;
    }
    let base = opening + 1;
    let word = |t: &[char]| {
        let t: String = t.iter().filter(|&&c| c != ' ').collect();
        match t.as_str() {
            "s32" | "int" => Some(true),
            "u32" | "unsigned" | "unsignedint" => Some(false),
            _ => None,
        }
    };
    for (parameter, kind) in parameters {
        let p: String = parameter.iter().collect();
        if re(&format!(r"(?&)\s*{p}\b")).search(body, 0).is_some() {
            continue;
        }
        let read = mentions(body, &p);
        for local in locals {
            let v: String = group(body, local, 2).iter().collect();
            let spelled = norm(group(body, local, 1));
            let cast = match (word(&spelled), word(kind)) {
                (Some(a), Some(b)) if a != b => Some(if a { "s32" } else { "u32" }),
                _ => None,
            };
            let Some(cast) = cast else { continue };
            if group(body, local, 2) == parameter.as_slice() {
                continue;
            }
            let (declared_from, declared_to) = (local[0].unwrap(), local[1].unwrap());
            let uses: Vec<(usize, usize)> = mentions(body, &v).into_iter().filter(|m| m.0 < declared_from || m.0 >= declared_to).collect();
            let Some(&(first, named)) = uses.first() else { continue };
            let set = re(r"\s*=(?!=)[^;{}]*;");
            let Some(statement) = set.match_at(&body[named..], 0) else { continue };
            let end = named + statement[1].unwrap();
            // the statement computes from the parameter, and nothing reads the parameter after it
            if !body[..first].starts_statement()
                || !read.iter().any(|m| m.0 > first && m.0 < end)
                || read.iter().any(|m| m.0 >= end)
                || re(&format!(r"(?&)\s*{v}\b")).search(body, 0).is_some()
            {
                continue;
            }
            let written = re(r"\s*=(?!=)");
            let compound = re(r"\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)=)");
            let stepped = |s: usize, e: usize| {
                compound.match_at(&body[e..], 0).is_some() || body[..s].iter().rev().collect::<String>().trim_start().starts_with("++")
                    || body[..s].iter().rev().collect::<String>().trim_start().starts_with("--")
            };
            if uses.iter().any(|&(s, e)| stepped(s, e)) {
                continue;
            }
            let mut edits: Vec<Edit> = vec![(base + declared_from, base + declared_to, vec![])];
            for &(s, e) in &uses {
                let text = if written.match_at(&body[e..], 0).is_none() { cs(&format!("(({cast}) {p})")) } else { parameter.clone() };
                edits.push((base + s, base + e, text));
            }
            edits.sort_by_key(|e| e.0);
            let child = (cs(FAMILY), edit(source, &edits));
            if !out.contains(&child) {
                out.push(child);
            }
            if out.len() >= LIMIT {
                return;
            }
        }
    }
}

/// Whether a statement starts where this text ends.
trait StatementStart {
    fn starts_statement(&self) -> bool;
}
impl StatementStart for [char] {
    fn starts_statement(&self) -> bool {
        self.iter().rev().find(|c| !c.is_whitespace()).map_or(true, |&c| matches!(c, ';' | '{' | '}'))
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_parameter_reuse.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_later_value_takes_the_copied_parameters_place() {
        let source = cs("void f(f32 step, f32 limit) {\n    f32 dt;\n    f32 force;\n\n    dt = step;\n    G = dt * limit;\n    force = limit / dt;\n    H = force + 1.0f;\n}\n");
        let found = variants(&source, &cs("f"));
        let text: String = found[0].1.iter().collect();
        assert_eq!(found.len(), 1);
        assert!(text.contains("step = limit / dt;") && text.contains("H = step + 1.0f;") && !text.contains("force"), "{text}");
    }

    #[test]
    fn a_value_computed_from_a_dead_parameter_of_the_other_signedness_takes_it() {
        let source = cs("void f(u32 n) {\n    s32 r;\n\n    r = (s32) n - 10;\n    if ((u32) r < 4U) {\n        H = T[r];\n    }\n}\n");
        let found = variants(&source, &cs("f"));
        let text: String = found[0].1.iter().collect();
        assert_eq!(found.len(), 1);
        assert!(text.contains("n = (s32) n - 10;") && text.contains("(u32) ((s32) n) < 4U") && text.contains("T[((s32) n)]") && !text.contains(" r;"), "{text}");
        let later = cs("void f(u32 n) {\n    s32 r;\n\n    r = (s32) n - 10;\n    H = r + n;\n}\n");
        assert!(variants(&later, &cs("f")).is_empty());
    }

    #[test]
    fn a_parameter_read_after_its_copy_is_left_alone() {
        let source = cs("void f(f32 step) {\n    f32 dt;\n    f32 force;\n\n    dt = step;\n    force = dt;\n    H = force + step;\n}\n");
        assert!(variants(&source, &cs("f")).is_empty());
    }
}
