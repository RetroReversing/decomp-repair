//! unused_parameter_insert.py: a parameter the function never reads, put back between the ones it does.
use super::integer_repair_support::{edit, view};
use super::csource::strip as strip_ws;
use super::pattern_repairs::{finditer, re, slice};
use super::escape;

type Text = Vec<char>;

const FAMILY: &str = "unused_parameter_insert";
const UNUSED: &str = "unused_parameter";
const LIMIT: usize = 12;

/// `_definition(clean, name, opening)`: the span between the parentheses of `name`'s definition.
fn definition(clean: &[char], name: &[char], opening: usize) -> Option<(usize, usize)> {
    let n: String = escape(name).iter().collect();
    let r = re(&format!(r"\b{n}\s*\("));
    let found = finditer(&r, clean, 0, opening).pop()?;
    let end = found[1].unwrap();
    let close = clean[..opening.min(clean.len())].iter().skip(end).rposition(|&c| c == ')')? + end;
    Some((end, close))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(&format!(r"\b{UNUSED}\b")).search(source, 0).is_some() {
        return vec![];
    }
    let Some((start, end)) = definition(&part.clean, name, part.opening) else { return vec![] };
    let parameters = slice(&part.clean, start, end);
    let stripped: String = strip_ws(parameters).iter().collect();
    let has_dots = parameters.windows(3).any(|w| w == ['.', '.', '.']);
    if parameters.contains(&'(') || has_dots || stripped.is_empty() || stripped == "void" {
        return vec![];
    }
    let (mut ends, mut at) = (vec![], start);
    for parameter in parameters.split(|&c| c == ',') {
        at += parameter.len();
        ends.push(at);
        at += 1;
    }
    let mut result = vec![];
    let mut context = source.to_vec();
    context.extend_from_slice(header);
    let f32_seen = re(r"\bf32\b").search(&context, 0).is_some();
    for place in ends.into_iter().rev() {
        for kind in ["f32", "s32"] {
            if kind == "f32" && !f32_seen {
                continue;
            }
            let ins: Text = format!(", {kind} {UNUSED}").chars().collect();
            result.push((FAMILY.to_string(), edit(source, &[(place, place, ins)])));
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unused_parameter_insert.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
