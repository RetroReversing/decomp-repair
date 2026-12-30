//! A scalar local that holds values read through a pointer parameter, written as the parameter itself: the pointer
//! comes in as that scalar and is copied into a pointer local first (`s32 f(u8 *a, ..) { s32 x; .. x = a[6]; ..}` ->
//! `s32 f(s32 x, ..) { u8 *a; .. a = (u8 *)x; .. x = a[6]; ..}`).
//!
//! An SN GCC 2.7.2 `-O1` three-byte compare (`move $a2,$a0; lbu $a0,6($a2); lbu $v1,0($a1); bne $a0,$v1`) kept the
//! pointer in `$a2` and the bytes in `$a0`: global.c skips a register that a conflicting, lower-priority pseudo prefers
//! (`prune_preferences`, `regs_someone_prefers`), so a byte local of its own never takes the parameter's `$a0` while the
//! pointer parameter prefers it. When the byte holder *is* the parameter's pseudo, it keeps the `$a0` preference and the
//! pointer copy takes the next free register (125 -> 5 on that function). Hypothesis from global.c's source; the judge
//! decides.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_param_scalar_reuse",
    families: &["pointer_param_scalar_reuse"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pointer_param_scalar_reuse";
const LIMIT: usize = 4;
// Only types as wide as the pointer: the parameter carries the address until it is copied back, and `(u8 *)(u16)x`
// cuts it in half (a u16 local turned into the parameter saved a wrong program as a near match).
const SCALARS: &[&str] = &["s32", "u32", "int", "M2C_UNK"];
const CONTROL: &[&str] = &["if", "else", "for", "while", "do", "switch", "case", "default", "return", "goto", "break", "continue"];

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(is_ident_char)
}

/// Byte offsets of each whole-word occurrence of `word` in `text`.
fn word_at(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let end = at + word.len();
        let before = at == 0 || !is_ident_char(b[at - 1] as char);
        let after = end >= b.len() || !is_ident_char(b[end] as char);
        if before && after {
            out.push(at);
        }
        from = end;
    }
    out
}

/// `T *P` -> `(T, P)` when the piece is a pointer parameter.
fn pointer_param(piece: &str) -> Option<(String, String)> {
    let piece = piece.trim();
    let star = piece.rfind('*')?;
    let name = piece[star + 1..].trim();
    let ty = piece[..star + 1].trim();
    if !is_ident(name) || ty.contains('(') || ty.contains('[') {
        return None;
    }
    Some((ty.to_string(), name.to_string()))
}

/// `TYPE NAME[, NAME..];` on a line of its own, with a scalar TYPE: the type and the names.
fn scalar_decl(line: &str) -> Option<(String, Vec<String>)> {
    let t = line.trim();
    let t = t.strip_suffix(';')?.trim_end();
    let (ty, rest) = t.split_once(char::is_whitespace)?;
    let names: Vec<String> = rest.split(',').map(|n| n.trim().to_string()).collect();
    if !SCALARS.contains(&ty) || !names.iter().all(|n| is_ident(n)) {
        return None;
    }
    Some((ty.to_string(), names))
}

/// A leading declaration line: `T [*]name [= init];` with no control keyword and no call.
fn is_declaration(line: &str) -> bool {
    let t = line.trim();
    if !t.ends_with(';') || t.contains('(') && !t.contains('=') {
        return false;
    }
    let head = t.split(|c: char| c == '=' || c == ';').next().unwrap_or("");
    let words: Vec<&str> = head.split(|c: char| c.is_whitespace() || c == '*' || c == ',').filter(|w| !w.is_empty()).collect();
    words.len() >= 2 && words.iter().all(|w| is_ident(w)) && !CONTROL.contains(&words[0]) && !head.contains("->")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some(head) = word_at(&src, &name).into_iter().find(|&at| src[at + name.len()..].trim_start().starts_with('(')) else {
        return vec![];
    };
    let Some(open_paren) = src[head..].find('(').map(|i| head + i) else { return vec![] };
    let Some(close_paren) = src[open_paren..].find(')').map(|i| open_paren + i) else { return vec![] };
    let after = &src[close_paren + 1..];
    if !after.trim_start().starts_with('{') {
        return vec![];
    }
    let open_brace = close_paren + 1 + after.find('{').unwrap();
    let mut depth = 0i32;
    let mut close_brace = None;
    for (i, c) in src[open_brace..].char_indices() {
        depth += (c == '{') as i32 - (c == '}') as i32;
        if depth == 0 {
            close_brace = Some(open_brace + i);
            break;
        }
    }
    let Some(close_brace) = close_brace else { return vec![] };
    let params: Vec<&str> = src[open_paren + 1..close_paren].split(',').collect();
    let body = &src[open_brace + 1..close_brace];

    // The leading declaration lines, with their byte offsets in `body`.
    let mut lines = vec![];
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        lines.push((offset, line));
        offset += line.len();
    }
    let mut decl_end = None;
    let mut decls = vec![];
    for (i, (_, line)) in lines.iter().enumerate() {
        if line.trim().is_empty() || i == 0 && line.trim().is_empty() {
            continue;
        }
        if is_declaration(line) {
            decls.push(i);
        } else {
            decl_end = Some(i);
            break;
        }
    }
    let Some(decl_end) = decl_end else { return vec![] };

    let mut out = vec![];
    for (pi, piece) in params.iter().enumerate() {
        let Some((pty, p)) = pointer_param(piece) else { continue };
        let p_uses = word_at(body, &p);
        // The pointer is never assigned or address-taken in the body.
        let assigned = p_uses.iter().any(|&at| {
            let rest = body[at + p.len()..].trim_start();
            (rest.starts_with('=') && !rest.starts_with("==")) || rest.starts_with("++") || rest.starts_with("--")
                || rest.starts_with("+=") || rest.starts_with("-=")
                || body[..at].trim_end().ends_with('&') && !body[..at].trim_end().ends_with("&&")
        });
        // The pointer is copied back after the declarations, so an initializer that reads it would read it unset.
        let read_early = decls.iter().any(|&i| lines[i].1.split_once('=').is_some_and(|(_, init)| !word_at(init, &p).is_empty()));
        if assigned || read_early || p_uses.is_empty() {
            continue;
        }
        for &di in &decls {
            let (doff, dline) = lines[di];
            let Some((xty, names)) = scalar_decl(dline) else { continue };
            for x in names.iter() {
            if *x == p || params.iter().any(|q| !word_at(q, x).is_empty()) {
                continue;
            }
            let x = x.clone();
            // X's first use after its declaration is an assignment that reads through P.
            let x_uses: Vec<usize> = word_at(body, &x).into_iter().filter(|&at| at >= doff + dline.len()).collect();
            let Some(&first) = x_uses.first() else { continue };
            let rest = &body[first + x.len()..];
            let rest_t = rest.trim_start();
            if !rest_t.starts_with('=') || rest_t.starts_with("==") {
                continue;
            }
            let rhs_end = rest.find(';').unwrap_or(rest.len());
            if word_at(&rest[..rhs_end], &p).is_empty() {
                continue;
            }
            let indent: String = dline.chars().take_while(|c| c.is_whitespace() && *c != '\n').collect();
            let stmt_indent: String = lines[decl_end].1.chars().take_while(|c| c.is_whitespace() && *c != '\n').collect();
            let mut new_body = String::new();
            for (i, (_, line)) in lines.iter().enumerate() {
                if i == decl_end {
                    new_body.push_str(&format!("{stmt_indent}{p} = ({pty})({xty}){x};\n"));
                }
                if i == di {
                    let others: Vec<&str> = names.iter().filter(|n| **n != x).map(|n| n.as_str()).collect();
                    if !others.is_empty() {
                        new_body.push_str(&format!("{indent}{xty} {};\n", others.join(", ")));
                    }
                    new_body.push_str(&format!("{indent}{pty}{}{p};\n", if pty.ends_with('*') { "" } else { " " }));
                } else {
                    new_body.push_str(line);
                }
            }
            let new_params: Vec<String> = params
                .iter()
                .enumerate()
                .map(|(i, q)| if i == pi { format!("{}{xty} {x}", if i == 0 { "" } else { " " }) } else { q.to_string() })
                .collect();
            let child = format!(
                "{}{}{}{}{}",
                &src[..open_paren + 1],
                new_params.join(","),
                &src[close_paren..open_brace + 1],
                new_body,
                &src[close_brace..]
            );
            if child != src {
                out.push((cs(FAMILY), cs(&child)));
            }
            if out.len() >= LIMIT {
                return out;
            }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_param_scalar_reuse.variants" => {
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
        variants(&cs(src), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    const BYTES: &str = "s32 f(u8 *a, u8 *b) {\n    s32 x;\n    s32 y;\n    s32 r = 0;\n    x = a[6]; y = b[0];\n    if (x == y) {\n        r = a[8] == b[2];\n    }\n    return r;\n}\n";

    #[test]
    fn byte_holder_becomes_the_pointer_parameter() {
        let out = run(BYTES);
        assert!(out.iter().any(|c| c.starts_with("s32 f(s32 x, u8 *b) {\n    u8 *a;\n    s32 y;\n    s32 r = 0;\n    a = (u8 *)(s32)x;\n    x = a[6];")), "{out:?}");
        // y reads through b: the second parameter carries it too.
        assert!(out.iter().any(|c| c.starts_with("s32 f(u8 *a, s32 y) {\n    s32 x;\n    u8 *b;\n")), "{out:?}");
    }

    #[test]
    fn splits_a_shared_declaration() {
        let src = "s32 f(u8 *a, u8 *b) {\n    s32 x, y;\n    x = a[6]; y = b[0];\n    return x == y;\n}\n";
        let out = run(src);
        assert!(out.iter().any(|c| c.starts_with("s32 f(s32 x, u8 *b) {\n    s32 y;\n    u8 *a;\n    a = (u8 *)(s32)x;\n")), "{out:?}");
    }

    #[test]
    fn a_narrow_local_never_carries_the_pointer() {
        for ty in ["u8", "s8", "u16", "s16"] {
            assert!(run(&format!("s32 f(u8 *a) {{\n    {ty} x;\n    x = a[6];\n    return x;\n}}\n")).is_empty(), "{ty}");
        }
        assert!(!run("s32 f(u8 *a) {\n    u32 x;\n    x = a[6];\n    return x;\n}\n").is_empty());
    }

    #[test]
    fn skips_a_pointer_read_by_an_initializer() {
        assert!(run("s32 f(u8 *a) {\n    s32 x;\n    u8 *q = a + 1;\n    x = a[0];\n    return x + q[0];\n}\n").is_empty());
    }

    #[test]
    fn skips_assigned_pointers_and_locals_read_first() {
        assert!(run("s32 f(u8 *a) {\n    s32 x;\n    a++;\n    x = a[0];\n    return x;\n}\n").is_empty());
        assert!(run("s32 f(u8 *a) {\n    s32 x;\n    a = a + 1;\n    x = a[0];\n    return x;\n}\n").is_empty());
        assert!(run("s32 f(u8 *a, s32 n) {\n    s32 x;\n    x = n;\n    return a[x];\n}\n").is_empty());
    }
}
