//! Rust-only repair: m2c's `t = E; X = 1.5f; Y = t;` written as `Y = E; X = 1.5f;`.
//!
//! m2c reads the scheduler's order: when the original stored a computed value and then a constant, the compiler
//! often issues the constant's store first, so the draft keeps the computed value in a temporary across the constant
//! store. With IDO the temporary changes register choice: case, an N64 IDO 7.1 -O2 setter
//! (`t = (g() - 0.5f) * D; p->bc = 1.5f; p->b4 = t;`, score 20, the multiply result and the constant in each other's
//! float registers) matched once the value was stored directly before the constant store. `store_temp_inline` needs
//! the store on the very next line and no call in the value, and `deferred_store_undo` needs a run of temporaries, so
//! neither reached it.
//!
//! The shape: `v = E;`, then one or more stores of a plain constant (an integer or float literal) to places that `E`
//! does not mention, then `Y = v;`, where `v` is a local mentioned nowhere else but its declaration. The child writes
//! `Y = E;` where `v = E;` was and drops the temporary.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "temp_store_past_constant_stores",
    families: &["temp_store_past_constant_stores"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "temp_store_past_constant_stores";
const LIMIT: usize = 6;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// How many times `var` occurs in `text` as a whole identifier that is not a member (`p->v`, `s.v`).
fn mentions(text: &str, var: &str) -> usize {
    let b = text.as_bytes();
    let mut n = 0;
    let mut from = 0;
    while let Some(p) = text[from..].find(var) {
        let at = from + p;
        let end = at + var.len();
        let before = at == 0 || !is_ident_char(b[at - 1] as char);
        let after = end >= b.len() || !is_ident_char(b[end] as char);
        let member = at > 0 && (b[at - 1] == b'.' || (at > 1 && b[at - 1] == b'>' && b[at - 2] == b'-'));
        if before && after && !member {
            n += 1;
        }
        from = end;
    }
    n
}

/// `IND lhs = rhs;` split at the first top-level `=` that is an assignment: (indent, lhs, rhs).
fn assignment(line: &str) -> Option<(&str, &str, &str)> {
    let t = line.trim_end();
    let body = t.strip_suffix(';')?;
    let indent = &line[..line.len() - line.trim_start().len()];
    let b = body.as_bytes();
    let mut depth = 0i32;
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { b[i - 1] } else { b' ' };
                let next = if i + 1 < b.len() { b[i + 1] } else { b' ' };
                if next == b'=' || matches!(prev, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^') {
                    return None;
                }
                let lhs = body[indent.len()..i].trim();
                let rhs = body[i + 1..].trim();
                if lhs.is_empty() || rhs.is_empty() || body.contains(';') || body.contains('{') || body.contains('}') {
                    return None;
                }
                return Some((indent, lhs, rhs));
            }
            _ => {}
        }
    }
    None
}

fn is_identifier(s: &str) -> bool {
    !s.is_empty() && !s.as_bytes()[0].is_ascii_digit() && s.chars().all(is_ident_char)
}

/// An integer or float literal, optionally negative: `0`, `0x1E9`, `1.5f`, `-2.0`.
fn is_constant(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s).trim();
    !s.is_empty() && s.as_bytes()[0].is_ascii_digit() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
}

/// True when `line` is one or more chained constant stores (`a = 0;`, `a = b = 0.0f;`)
/// whose destinations do not mention `var` and are not referenced by `value`.
fn is_constant_store_line(line: &str, var: &str, value: &str) -> bool {
    let t = line.trim();
    let Some(body) = t.strip_suffix(';') else { return false };
    if body.contains(';') || body.contains('{') || body.contains('}') {
        return false;
    }
    let b = body.as_bytes();
    let mut depth = 0i32;
    let mut splits = vec![];
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { b[i - 1] } else { b' ' };
                let next = if i + 1 < b.len() { b[i + 1] } else { b' ' };
                if next == b'='
                    || matches!(
                        prev,
                        b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^'
                    )
                {
                    return false;
                }
                splits.push(i);
            }
            _ => {}
        }
    }
    if splits.is_empty() {
        return false;
    }
    let mut start = 0;
    for &pos in &splits {
        let lhs = body[start..pos].trim();
        if lhs.is_empty() || mentions(lhs, var) != 0 || value.contains(lhs) {
            return false;
        }
        start = pos + 1;
    }
    let rhs = body[start..].trim();
    is_constant(rhs)
}

/// The line declaring `var` as a plain local (`T v;`, `T *v;`), if there is exactly one.
fn declaration(lines: &[String], var: &str) -> Option<usize> {
    let mut found = None;
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        let Some(d) = t.strip_suffix(';') else { continue };
        if d.contains('=') || d.contains('(') || d.contains('[') {
            continue;
        }
        let name = d.trim_end().rsplit(|c: char| c == ' ' || c == '*').next().unwrap_or("");
        if name == var && d.len() > var.len() && mentions(d, var) == 1 {
            if found.is_some() {
                return None;
            }
            found = Some(i);
        }
    }
    found
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let a = part.opening + 1;
    let Some(b) = (a..part.end.min(source.len())).rev().find(|&i| source[i] == '}') else { return vec![] };
    if part.clean[a..b] != source[a..b] {
        return vec![]; // comments or strings in the body: keep it simple
    }
    let body: String = source[a..b].iter().collect();
    let lines: Vec<String> = body.split('\n').map(str::to_string).collect();
    let mut out = vec![];
    for i in 0..lines.len() {
        let Some((indent, var, value)) = assignment(&lines[i]) else { continue };
        if !is_identifier(var) || mentions(value, var) != 0 || mentions(&body, var) != 3 {
            continue;
        }
        // one or more constant stores (including chained `a = b = 0.0f;`), then the store of the temporary
        let mut k = i + 1;
        while k < lines.len() && is_constant_store_line(&lines[k], var, value) {
            k += 1;
        }
        if k == i + 1 || k >= lines.len() {
            continue;
        }
        let Some((_, target, read)) = assignment(&lines[k]) else { continue };
        if read != var || mentions(target, var) != 0 {
            continue;
        }
        let Some(decl) = declaration(&lines, var) else { continue };
        let mut new = lines.clone();
        new[i] = format!("{indent}{target} = {value};");
        new.remove(k);
        new.remove(decl);
        let mut child: Vec<char> = source[..a].to_vec();
        child.extend(new.join("\n").chars());
        child.extend_from_slice(&source[b..]);
        out.push((cs(FAMILY), child));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "temp_store_past_constant_stores.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn the_value_is_stored_before_the_constant() {
        let src = "void f(void *arg0, s32 arg1) {\n    f32 temp_ft3;\n\n    if (arg1 == 0x2A) {\n        temp_ft3 = (g() - 0.5f) * D;\n        *(f32 *)((s8 *)arg0 + 0xBC) = 1.5f;\n        *(f32 *)((s8 *)arg0 + 0xB4) = temp_ft3;\n    }\n}\n";
        assert_eq!(
            run(src),
            vec!["void f(void *arg0, s32 arg1) {\n\n    if (arg1 == 0x2A) {\n        *(f32 *)((s8 *)arg0 + 0xB4) = (g() - 0.5f) * D;\n        *(f32 *)((s8 *)arg0 + 0xBC) = 1.5f;\n    }\n}\n".to_string()]
        );
    }

    #[test]
    fn several_constant_stores_between() {
        let src = "void f(s32 *p) {\n  s32 t;\n  t = g();\n  p[1] = 0;\n  p[2] = 0x10;\n  p[0] = t;\n}\n";
        assert_eq!(run(src), vec!["void f(s32 *p) {\n  p[0] = g();\n  p[1] = 0;\n  p[2] = 0x10;\n}\n".to_string()]);
    }

    #[test]
    fn a_temporary_read_twice_stays() {
        assert!(run("void f(s32 *p) {\n  s32 t;\n  t = g();\n  p[1] = 0;\n  p[0] = t;\n  h(t);\n}\n").is_empty());
    }

    #[test]
    fn a_computed_store_between_stays() {
        assert!(run("void f(s32 *p, s32 a) {\n  s32 t;\n  t = g();\n  p[1] = a;\n  p[0] = t;\n}\n").is_empty());
    }

    #[test]
    fn the_next_line_is_not_this_family() {
        assert!(run("void f(s32 *p) {\n  s32 t;\n  t = g();\n  p[0] = t;\n}\n").is_empty());
    }

    #[test]
    fn a_constant_store_the_value_reads_stays() {
        assert!(run("void f(s32 *p) {\n  s32 t;\n  t = p[1] + 1;\n  p[1] = 0;\n  p[0] = t;\n}\n").is_empty());
    }

    #[test]
    fn chained_constant_store_between_is_crossed() {
        let src = "void f(void *arg0) {\n    f32 temp_copy;\n    temp_copy = D_80342BB4;\n    *(s16 *)((s8 *)arg0 + 0xC4) = 0;\n    *(f32 *)((s8 *)arg0 + 0xCC) = *(f32 *)((s8 *)arg0 + 0xD0) = 0.0f;\n    *(f32 *)((s8 *)arg0 + 0xBC) = temp_copy;\n}\n";
        assert_eq!(
            run(src),
            vec!["void f(void *arg0) {\n    *(f32 *)((s8 *)arg0 + 0xBC) = D_80342BB4;\n    *(s16 *)((s8 *)arg0 + 0xC4) = 0;\n    *(f32 *)((s8 *)arg0 + 0xCC) = *(f32 *)((s8 *)arg0 + 0xD0) = 0.0f;\n}\n".to_string()]
        );
    }

    #[test]
    fn chained_constant_store_reading_value_stays() {
        let src = "void f(s32 *p) {\n  s32 t;\n  t = p[2] + 1;\n  p[1] = p[2] = 0;\n  p[0] = t;\n}\n";
        assert!(run(src).is_empty());
    }
}
