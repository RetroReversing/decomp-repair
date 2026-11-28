//! init_placement_repairs.py: where a local's first value is set: `s32 i = 0;` at the top, or the assignment a few
//! statements later. Only plain leading statements are crossed (no control flow), never past a read of the variable.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, lstrip, re, rstrip, slice, slice_from};
use super::cs;

const FAMILY: &str = "initializer_placement";

type Text = Vec<char>;

/// `_python_statements(clean, position, end, limit)`: ends of the plain statements that follow `position`, up to the
/// first control statement.
fn statements(clean: &[char], mut position: usize, end: usize, limit: usize) -> Vec<usize> {
    let control = re(r"\s*(?:if|else|do|while|for|switch|case|default|goto|return|break|continue)\b|\s*\w+\s*:(?!:)");
    let mut stops = vec![];
    while stops.len() < limit {
        let head = lstrip(rstrip(slice(clean, position, end)));
        if control.match_at(clean, position).is_some() || matches!(head.first(), Some('{') | Some('}')) {
            break;
        }
        let (mut depth, mut stop) = (0i64, position);
        let mut done = false;
        while stop < end {
            let c = clean[stop];
            depth += "([{".contains(c) as i64 - ")]}".contains(c) as i64;
            stop += 1;
            if depth == 0 && clean[stop - 1] == ';' {
                done = true;
                break;
            }
        }
        if !done {
            break;
        }
        stops.push(stop);
        position = stop;
    }
    stops
}

/// `variants(source, name, limit=6)`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char], limit: usize) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    let Some(part) = view(source, name) else { return result };
    let clean = &part.clean;
    let base = part.opening + 1;
    let region = slice(clean, base, part.end);
    let pattern = re(r"(?m)^([ \t]*)((?:unsigned\s+)?(?:s|u)?(?:8|16|32|int|short|char)?\s*\w*?)\b(\w+)\s*=\s*(-?\w+)\s*;[ \t]*\n");
    let typed = re(r"[ \t]*((?:unsigned\s+)?[su]?(?:8|16|32)|int|short|char|unsigned\s+\w+)\s+(\w+)\s*=\s*(-?\w+)\s*;");
    let ident = re(r"[A-Za-z_]\w*\Z");
    for decl in pattern.find_all(region) {
        let text = slice(region, decl[0].unwrap(), decl[1].unwrap());
        let Some(typ) = typed.match_at(text, 0) else { continue };
        let before = slice(region, 0, decl[0].unwrap());
        if before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let (kind, variable, value) = (group(text, &typ, 1), group(text, &typ, 2), group(text, &typ, 3));
        let (start, end) = (base + decl[0].unwrap(), base + decl[1].unwrap());
        let value_str: String = value.iter().collect();
        if ident.match_at(value, 0).is_some() && {
            let lhs = slice(clean, start, end);
            let lhs = &lhs[..lhs.iter().position(|&c| c == '=').unwrap_or(lhs.len())];
            re(&format!(r"\b{value_str}\b")).search(lhs, 0).is_some()
        } {
            continue;
        }
        let indent = group(region, &decl, 1);
        let var_str: String = variable.iter().collect();
        let mention = re(&format!(r"\b{var_str}\b"));
        for stop in statements(clean, end, part.end, 8) {
            if mention.search(slice(clean, end, stop), 0).is_some() {
                break;
            }
            let mut replacement: Text = indent.to_vec();
            replacement.extend_from_slice(kind);
            replacement.push(' ');
            replacement.extend_from_slice(variable);
            replacement.extend(cs(";\n"));
            let mut moved = edit(source, &[(start, end, replacement.clone())]);
            let position = stop + replacement.len() + start - end;
            let mut add: Text = vec!['\n'];
            add.extend_from_slice(indent);
            add.extend_from_slice(variable);
            add.extend(cs(" = "));
            add.extend_from_slice(value);
            add.push(';');
            let tail = slice_from(&moved, position).to_vec();
            moved.truncate(position.min(moved.len()));
            moved.extend(add);
            moved.extend(tail);
            result.push((FAMILY.into(), moved));
            if result.len() >= limit {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "init_placement_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), int(a[2]) as usize);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
