//! row_pointer_inline.py: a pointer local set once to a row of a two-dimensional table, read only as `p[k]`: the reads
//! written as `TABLE[i][k]`.
use super::csource::{blank, find, find_char, strip, sub};
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::wave5_l_util::*;
use super::cs;

const FAMILY: &str = "row_pointer_inline";

/// `_declaration(body, var)`: the span of a declaration line that declares only `var` as a plain pointer, or `None`.
fn declaration(body: &[char], var: &[char]) -> Option<(usize, usize)> {
    let v: String = var.iter().collect();
    let r = re_m(&format!(r"^[ \t]*(?:const\s+)?[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*\s*\*\s*{v}[ \t]*;[ \t]*\n"));
    r.search(body, 0).map(|m| span(&m, 0))
}

/// `_written(text, name)`: whether `text` assigns, steps or takes the address of `name`.
fn written(text: &[char], name: &[char]) -> bool {
    let n: String = name.iter().collect();
    re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/|&^%]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)|(?&)\s*{n}\b"
    ))
    .search(text, 0)
    .is_some()
}

/// A block's own element pointer made by arithmetic, `T *p = (T *) &R.a[0] + i;`, read and written only as `p[K]`,
/// written as `((T *) &R.a[0] + i)[K]`: no spelling of the pointer gave a corner-smoothing pass its `addu` order (10 -> 0).
fn block_elements(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<(String, Text)> {
    let made = re_m(r"^[ \t]*([A-Za-z_]\w*)\s*\*\s*([A-Za-z_]\w*)\s*=\s*(\(\s*\1\s*\*\s*\)[^;\n]*?\+\s*[A-Za-z_]\w*)\s*;[ \t]*\n");
    let ident = re(r"(?<![\w.>])[A-Za-z_]\w*");
    let bracket = re(r"\s*\[");
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for hit in finditer(&made, clean, opening + 1, end) {
        let (hs, he) = span(&hit, 0);
        let var: String = group(clean, &hit, 2).iter().collect();
        let value = group(clean, &hit, 3).to_vec();
        let mut depth = 0i64;
        let stop = (he..end).find(|&k| {
            match clean[k] {
                '{' => depth += 1,
                '}' if depth == 0 => return true,
                '}' => depth -= 1,
                _ => {}
            }
            false
        });
        let Some(stop) = stop else { continue };
        let rest = &clean[he..stop];
        let uses = finditer(&re(&format!(r"(?<![\w.>]){var}\b")), rest, 0, rest.len());
        if uses.is_empty() || uses.iter().any(|u| bracket.match_at(&rest[u[1].unwrap()..], 0).is_none()) {
            continue;
        }
        if finditer(&ident, &value, 0, value.len()).iter().any(|m| written(rest, group(&value, m, 0))) {
            continue;
        }
        let mut spelled = vec!['('];
        spelled.extend_from_slice(&value);
        spelled.push(')');
        edits.push((hs, he, vec![]));
        edits.extend(uses.iter().map(|u| (he + u[0].unwrap(), he + u[1].unwrap(), spelled.clone())));
    }
    if edits.is_empty() {
        return vec![];
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut child = source.to_vec();
    for (a, b, new) in edits {
        child.splice(a..b, new);
    }
    vec![(FAMILY.to_string(), child)]
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let o = find_char(&clean, '{', sp.0);
    if o < 0 || o as usize >= sp.1 {
        return vec![];
    }
    let opening = o as usize;
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let (body, clean_body) = (&source[opening..end], &clean[opening..end]);
    let assign = re_m(
        r"^[ \t]*(?:(?:const\s+)?[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*\s*\*\s*)?([A-Za-z_]\w*)[ \t]*=[ \t]*([A-Za-z_]\w*)[ \t]*\[([^\[\];{}\n]+)\][ \t]*;[ \t]*\n",
    );
    let bad_index = re(r"\w\s*\(|\+\+|--|[^=!<>]=[^=]");
    let call = re(r"\b(?!if\b|while\b|for\b|switch\b|return\b|sizeof\b)[A-Za-z_]\w*\s*\(");
    let ident = re(r"[A-Za-z_]\w*");
    let mut found: Vec<(String, Text)> = vec![];
    for hit in finditer(&assign, clean_body, 0, clean_body.len()) {
        let (var, table) = (group(clean_body, &hit, 1), group(clean_body, &hit, 2));
        let index = strip(group(clean_body, &hit, 3));
        let (hs, he) = span(&hit, 0);
        if var == table || bad_index.search(index, 0).is_some() {
            continue;
        }
        let rest = &clean_body[he..];
        let v: String = var.iter().collect();
        let read_re = re(&format!(r"(?<![\w.>]){v}\b"));
        let reads = finditer(&read_re, rest, 0, rest.len());
        if reads.is_empty() || written(rest, var) {
            continue;
        }
        let bracket = re(r"\s*\[");
        if reads.iter().any(|r| bracket.match_at(&rest[r[1].unwrap()..], 0).is_none()) {
            continue;
        }
        let last = reads.last().unwrap()[1].unwrap();
        let between = &rest[..last];
        let mut names: Vec<Text> = finditer(&ident, index, 0, index.len()).iter().map(|m| group(index, m, 0).to_vec()).collect();
        names.push(table.to_vec());
        if call.search(between, 0).is_some() || names.iter().any(|n| written(between, n)) {
            continue;
        }
        let before = sub(&re_m(&format!(r"^[^\n]*\*\s*{v}\s*;[^\n]*\n")), &clean_body[..hs], &[]);
        if re(&format!(r"(?<![\w.>]){v}\b(?!\s*;)")).search(&before, 0).is_some() {
            continue;
        }
        let mut row = table.to_vec();
        row.push('[');
        row.extend_from_slice(index);
        row.push(']');
        let tail = sub(&re(&format!(r"(?<![\w.>]){v}(?=\s*\[)")), &body[he..], &row);
        let mut head = body[..hs].to_vec();
        if body[hs..he].iter().skip_while(|&&c| crate::scan::py_isspace(c)).copied().take(var.len()).collect::<Vec<_>>() == var {
            if let Some((a, b)) = declaration(&head, var) {
                head.drain(a..b);
            }
        }
        let mut candidate = source[..opening].to_vec();
        candidate.extend(head);
        candidate.extend(tail);
        candidate.extend_from_slice(&source[end..]);
        if candidate != source && found.iter().all(|(_, t)| *t != candidate) {
            found.push((FAMILY.to_string(), candidate));
        }
    }
    found.extend(block_elements(source, &clean, opening, end));
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "row_pointer_inline.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocks_element_pointer_is_written_inline() {
        let source = "void f(void) {\n    Rec r;\n    for (i = 0; i < 3; i++) {\n        f32 *p = (f32 *) &r.a[0] + i;\n        p[0] += p[3];\n    }\n}\n";
        let got: String = variants(&cs(source), &cs("f")).pop().unwrap().1.iter().collect();
        assert_eq!(got, "void f(void) {\n    Rec r;\n    for (i = 0; i < 3; i++) {\n        ((f32 *) &r.a[0] + i)[0] += ((f32 *) &r.a[0] + i)[3];\n    }\n}\n");
    }
}
