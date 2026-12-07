//! cast_compare_operand_stage: a float cast that is a whole side of an `if`'s comparison (`if (x <= (f32) (a - b))`)
//! staged in a local of the cast's type (`d = a - b; if (x <= d)`).
//!
//! Both compute the same value (the assignment converts as the cast does), but IDO 7.1 numbers the staged value
//! before the compare's other operand, which changes which float registers the two get. On a C++ N64 game's
//! 33-instruction timer check (`-O2 -mips2 -G 0`, an `f64` timer minus an `f32` field, compared against another `f32`
//! field) the cast spelling put the field in $f16 and the difference in $f10 where the target has $f10 and $f2 (five
//! register rows, 25); `f32 d; d = timer() - p->last; if (p->limit <= d)` matched (25 -> 0). `compare_operand_stage`
//! stages only an uncast `a - b` against a plain local, so it never fired here.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "cast_compare_operand_stage";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const CASTS: &[(&str, &str)] = &[("(f32)", "f32"), ("(float)", "f32"), ("(f64)", "f64"), ("(double)", "f64")];

/// Byte index of the `)` matching the `(` at `open`.
fn close_of(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The one top-level comparison of a condition: (start, end) of its operator.
fn comparison(cond: &str) -> Option<(usize, usize)> {
    let b = cond.as_bytes();
    let mut depth = 0i32;
    let mut found = None;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'&' | b'|' | b'?' if depth == 0 => {
                if c != b'&' || b.get(i + 1) == Some(&b'&') {
                    return None;
                }
            }
            _ => {}
        }
        if depth == 0 {
            let two = &cond[i..(i + 2).min(cond.len())];
            let op = if ["<=", ">=", "==", "!="].contains(&two) {
                2
            } else if (c == b'<' || c == b'>')
                && b.get(i + 1) != Some(&c)
                && (i == 0 || (b[i - 1] != c && b[i - 1] != b'-'))
            {
                1
            } else {
                0
            };
            if op > 0 {
                if found.is_some() {
                    return None;
                }
                found = Some((i, i + op));
                i += op;
                continue;
            }
        }
        i += 1;
    }
    found
}

/// `(type, expression)` when `side` is one float cast over all of it.
fn cast_side(side: &str) -> Option<(&'static str, String)> {
    let t = side.trim();
    let (cast, ty) = CASTS.iter().find(|(c, _)| t.starts_with(c))?;
    let rest = t[cast.len()..].trim_start();
    if rest.starts_with('(') {
        let end = close_of(rest, 0)?;
        if end + 1 != rest.len() {
            return None;
        }
        let inner = rest[1..end].trim();
        return (!inner.is_empty()).then(|| (*ty, inner.to_string()));
    }
    // a name or a call over the rest
    let head_end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
    if head_end == 0 {
        return None;
    }
    if head_end == rest.len() {
        return Some((*ty, rest.to_string()));
    }
    if rest[head_end..].starts_with('(') && close_of(rest, head_end)? + 1 == rest.len() {
        return Some((*ty, rest.to_string()));
    }
    None
}

/// `(family, child)`: each `if` whose comparison has a float cast for a whole side, that side staged in a new local
/// assigned on the line before the `if`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some(head) = text.find(&format!("{name}(")) else { return vec![] };
    let Some(open) = text[head..].find('{').map(|p| p + head) else { return vec![] };
    let Some(body_end) = close_brace(&text, open) else { return vec![] };
    // the declaration block: insert after its last line
    let mut insert = text[open..].find('\n').map_or(open + 1, |p| open + p + 1);
    let mut indent = String::from("    ");
    let mut at = insert;
    while at < body_end {
        let end = text[at..].find('\n').map_or(text.len(), |p| at + p + 1);
        let t = text[at..end].trim();
        if t.is_empty() {
            at = end;
            continue;
        }
        let decl = t.ends_with(';') && !t.contains('(') && !t.contains('=') && t.split_whitespace().count() >= 2;
        if !decl {
            break;
        }
        indent = text[at..end].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        insert = end;
        at = end;
    }
    let mut local = String::from("cmp_operand");
    let mut n = 1;
    while text.contains(&local) {
        n += 1;
        local = format!("cmp_operand{n}");
    }
    let mut out = vec![];
    let mut from = insert;
    while let Some(p) = text[from..body_end].find("if (") {
        let at_if = from + p;
        from = at_if + 4;
        let line_start = text[..at_if].rfind('\n').map_or(0, |q| q + 1);
        if !text[line_start..at_if].chars().all(|c| c == ' ' || c == '\t') {
            continue;
        }
        let paren = at_if + 3;
        let Some(close) = close_of(&text, paren) else { continue };
        let cond = &text[paren + 1..close];
        let Some((o0, o1)) = comparison(cond) else { continue };
        let sides = [(0usize, o0), (o1, cond.len())];
        for (s0, s1) in sides {
            let Some((ty, expr)) = cast_side(&cond[s0..s1]) else { continue };
            let lead = &cond[s0..s1][..cond[s0..s1].len() - cond[s0..s1].trim_start().len()];
            let trail = &cond[s0..s1][cond[s0..s1].trim_end().len()..];
            let new_cond = format!("{}{lead}{local}{trail}{}", &cond[..s0], &cond[s1..]);
            let if_indent = &text[line_start..at_if];
            let child = format!(
                "{}{indent}{ty} {local};\n{}{if_indent}{local} = {expr};\n{}if ({new_cond}){}",
                &text[..insert],
                &text[insert..line_start],
                if_indent,
                &text[close + 1..]
            );
            out.push((cs(FAMILY), cs(&child)));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

fn close_brace(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cast_compare_operand_stage.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn stages_a_cast_side() {
        let src = "void f(void *arg0) {\n    s32 sp1C;\n\n    sp1C = D;\n    if (*(f32 *)((u8 *)arg0 + 0x3C) <= (f32) (timer(0) - (f64) *(f32 *)((u8 *)arg0 + 0x5C))) {\n        g();\n    }\n}\n";
        let out = one(src);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0],
            "void f(void *arg0) {\n    s32 sp1C;\n    f32 cmp_operand;\n\n    sp1C = D;\n    cmp_operand = timer(0) - (f64) *(f32 *)((u8 *)arg0 + 0x5C);\n    if (*(f32 *)((u8 *)arg0 + 0x3C) <= cmp_operand) {\n        g();\n    }\n}\n"
        );
    }

    #[test]
    fn needs_a_whole_side_cast() {
        assert!(one("void f(void) {\n    if (x <= (f32) a - b) {\n    }\n}\n").is_empty());
        assert!(one("void f(void) {\n    if (x <= a - b) {\n    }\n}\n").is_empty());
        assert!(one("void f(void) {\n    if ((x < (f32) a) && y) {\n    }\n}\n").is_empty());
        assert!(one("void f(void) {\n    } else if (x < (f32) a) {\n    }\n}\n").is_empty());
    }
}
