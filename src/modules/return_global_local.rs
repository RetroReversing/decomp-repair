//! Rust-only repair: a function's final `return G;` of a scalar global, read into a local of the global's type first.
//!
//! IDO builds `return G;` with the global's address and value in one register (`lui $v0; lbu $v0, ($v0)`); read into a
//! local first (`u8 r; ... r = G; return r;`) the address goes to `$v1` and the value to `$v0`, the target's shape.
//! Case: an N64 controller-init function (IDO 7.1 -O2) whose only difference was that pair, 10 -> 0.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "return_global_local",
    families: &["return_global_local"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "return_global_local";

fn ident(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `extern T name;` (a scalar, not an array or pointer) before the function: `T`.
fn extern_type(head: &str, name: &str) -> Option<String> {
    let mut found = None;
    for line in head.lines() {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("extern ") else { continue };
        let Some(rest) = rest.strip_suffix(';') else { continue };
        let rest = rest.trim();
        if let Some(ty) = rest.strip_suffix(name) {
            let ty = ty.trim();
            if !ty.is_empty() && !ty.ends_with('*') && ty.split_whitespace().all(ident) && !ty.contains("volatile") {
                found = Some(ty.to_string());
            }
        }
    }
    found
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let a = part.opening + 1;
    let Some(b) = (a..part.end.min(source.len())).rev().find(|&i| source[i] == '}') else { return vec![] };
    let head: String = part.clean[..part.opening].iter().collect();
    let body: String = source[a..b].iter().collect();
    let lines: Vec<&str> = body.split('\n').collect();
    // the last statement of the body is `return G;`
    let Some(last) = lines.iter().rposition(|l| !l.trim().is_empty()) else { return vec![] };
    let t = lines[last].trim();
    let Some(g) = t.strip_prefix("return ").and_then(|r| r.strip_suffix(';')).map(str::trim) else { return vec![] };
    if !ident(g) {
        return vec![];
    }
    let Some(ty) = extern_type(&head, g) else { return vec![] };
    let local = "result";
    if body.contains(local) {
        return vec![];
    }
    let indent: String = lines[last].chars().take_while(|c| c.is_whitespace()).collect();
    // the declaration goes after the body's existing declarations: the first line that isn't `T name...;` or blank
    let decl_end = lines
        .iter()
        .position(|l| {
            let s = l.trim();
            !(s.is_empty() || (s.ends_with(';') && !s.contains('(') && !s.contains('=') && s.split_whitespace().count() >= 2))
        })
        .unwrap_or(last);
    let mut out: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
    out[last] = format!("{indent}{local} = {g};\n{indent}return {local};");
    let at = if decl_end > 0 && out[decl_end - 1].trim().is_empty() { decl_end - 1 } else { decl_end };
    out.insert(at, format!("{indent}{ty} {local};"));
    let mut text: Vec<char> = source[..a].to_vec();
    text.extend(out.join("\n").chars());
    text.extend_from_slice(&source[b..]);
    vec![(cs(FAMILY), text)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "return_global_local.variants" => {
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
    fn the_returned_global_goes_through_a_local() {
        let r = run("extern u8 D;\nu8 f(void) {\n    s32 sp2C;\n\n    g(&sp2C, &D);\n    return D;\n}\n");
        assert_eq!(r, vec!["extern u8 D;\nu8 f(void) {\n    s32 sp2C;\n    u8 result;\n\n    g(&sp2C, &D);\n    result = D;\n    return result;\n}\n".to_string()]);
    }

    #[test]
    fn an_array_or_a_local_is_left_alone() {
        assert!(run("extern u8 D[];\nu8 f(void) {\n    return D;\n}\n").is_empty());
        assert!(run("u8 f(void) {\n    u8 x;\n    x = 1;\n    return x;\n}\n").is_empty());
    }
}
