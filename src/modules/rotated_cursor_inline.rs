//! rotated_cursor_inline.py: a cursor m2c rotated out of an index expression, written back as the expression where it is read.
use super::csource::{strip, sub};
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::wave5_l_util::*;
use super::cs;
use crate::pyre::Regex;

const FAMILY: &str = "rotated_cursor_inline";

type M = Vec<Option<usize>>;

fn assignments(body: &[char], name: &[char]) -> Vec<M> {
    let set = re(&format!(
        r"(?<![\w.>]){}\s*((?:[-+*/%&|^]|<<|>>)?=)(?!=)\s*([^;{{}}]*);",
        esc(name)
    ));
    finditer(&set, body, 0, body.len())
}

fn stepped(body: &[char], name: &[char]) -> Vec<M> {
    let n = esc(name);
    let r = re(&format!(r"(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"));
    finditer(&r, body, 0, body.len())
}

/// `_declared(clean, name)`: the type words of `name`'s one declaration, spaces removed.
fn declared(clean: &[char], name: &[char]) -> Option<Text> {
    let r = re(&format!(
        r"(?:^|[(,;{{])\s*((?:(?:const|struct|unsigned|signed)\s+)*{IDENT}(?:\s*\*)*)\s*(?<=[\s*]){}\s*(?=[;,)])",
        esc(name)
    ));
    let ws = re(r"\s+");
    let mut types: Vec<Text> = vec![];
    for m in finditer(&r, clean, 0, clean.len()) {
        let t = group(clean, &m, 1);
        if strip(t) != cs("return").as_slice() {
            types.push(sub(&ws, t, &[]));
        }
    }
    if types.len() == 1 { types.pop() } else { None }
}

fn has_start(ms: &[M], at: usize) -> bool {
    ms.iter().any(|m| m[0] == Some(at))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (body, base_at) = (part.body(), part.opening + 1);
    // The definition's own `(`, not the next one after the name's last mention: a parameter whose name holds the
    // function's (`func_1(s32 func_10)`) put the slice's start in the body, past its end, and panicked.
    let definition = re(&format!(r"\b{}\s*\(", esc(name)));
    let Some(open) = finditer(&definition, &part.clean, 0, part.opening).last().and_then(|m| m[1]) else { return vec![] };
    let signature: Text = part.clean[open - 1..part.opening].to_vec();
    let mut result: Vec<(String, Text)> = vec![];
    let first_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*({IDENT})\s*;"));
    for first in finditer(&first_re, body, 0, body.len()) {
        let (cursor, base) = (group(body, &first, 1), group(body, &first, 2));
        let sets = assignments(body, cursor);
        if sets.len() != 2 || !stepped(body, cursor).is_empty() || address_taken(body, cursor) {
            continue;
        }
        let Some(last) = sets.iter().find(|s| s[0] != first[0]) else { continue };
        let op = group(body, last, 1);
        let value = group(body, last, 2);
        let idx_re = re(&format!(r"{}\s*\+\s*({IDENT})\s*\Z", esc(base)));
        let Some(index) = (if op == ['='] { idx_re.match_at(value, 0) } else { None }) else { continue };
        if last[0].unwrap() < first[0].unwrap() {
            continue;
        }
        let counter = group(value, &index, 1);
        if counter == cursor
            || counter == base
            || !assignments(body, base).is_empty()
            || !stepped(body, base).is_empty()
            || address_taken(body, base)
        {
            continue;
        }
        let csets = assignments(body, counter);
        let plain: Vec<&M> = csets.iter().filter(|s| group(body, s, 1) == ['=']).collect();
        let mut steps: Vec<usize> = csets.iter().filter(|s| group(body, s, 1) == ['+', '=']).map(|s| s[0].unwrap()).collect();
        steps.extend(stepped(body, counter).iter().map(|s| s[0].unwrap()));
        steps.sort();
        let (fs, fe) = span(&first, 0);
        let (ls, _le) = span(last, 0);
        if plain.len() != 1
            || strip(group(body, plain[0], 2)) != ['0']
            || plain[0][0].unwrap() > fs
            || steps.is_empty()
            || steps[0] < fe
            || *steps.last().unwrap() > ls
            || address_taken(body, counter)
        {
            continue;
        }
        let mut locals_text = signature.clone();
        locals_text.push('{');
        locals_text.extend_from_slice(body);
        let kind = declared(&locals_text, cursor);
        if kind.is_none() || kind != declared(&locals_text, base) {
            continue;
        }
        let decl_re: Regex = re_m(&format!(
            r"^[ \t]*(?:(?:const|struct|unsigned|signed)\s+)*{IDENT}(?:[ \t]*\*)*[ \t]*(?<=[ \t*]){}[ \t]*;[ \t]*\n",
            esc(cursor)
        ));
        let declaration = decl_re.search(body, 0);
        let mut skip = vec![span(&first, 0), span(last, 0)];
        if let Some(d) = &declaration {
            skip.push(span(d, 0));
        }
        let read_re = re(&format!(r"(?<![\w.>]){}\b", esc(cursor)));
        let reads: Vec<M> = finditer(&read_re, body, 0, body.len())
            .into_iter()
            .filter(|m| !skip.iter().any(|&(a, b)| a <= m[0].unwrap() && m[0].unwrap() < b))
            .collect();
        if declaration.is_none() || reads.is_empty() || reads.iter().any(|m| m[0].unwrap() < fe || m[0].unwrap() > steps[0]) {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = skip.iter().map(|&(a, b)| (base_at + a, base_at + b, vec![])).collect();
        let mut text = cs("(");
        text.extend_from_slice(base);
        text.extend(cs(" + "));
        text.extend_from_slice(counter);
        text.push(')');
        for m in &reads {
            edits.push((base_at + m[0].unwrap(), base_at + m[1].unwrap(), text.clone()));
        }
        let child = edit(source, &edits);
        let item = (FAMILY.to_string(), child);
        if !result.contains(&item) {
            result.push(item);
        }
    }
    let _ = has_start;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rotated_cursor_inline.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parameter_holding_the_functions_name_does_not_panic() {
        let source: Text = cs("void func_1(s32 func_10) {\n    s32 n;\n    bar((n));\n}\n");
        assert!(variants(&source, &cs("func_1")).is_empty());
    }
}
