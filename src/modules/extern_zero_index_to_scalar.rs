//! An `extern` scalar array (`extern f32 D_80344088[];` or `extern f32 D_80344088[1];`, how m2c
//! declares an unknown-size data symbol) whose only uses are `[0]` (`D_80344088[0]`), rewritten as
//! a plain scalar `extern f32 D_80344088;` with `D_80344088[0]` replaced by `D_80344088`.
//!
//! Why (a hypothesis read from the output, not traced in the compiler): under IDO 7.1 `-O2`, an
//! array-element read `D_X[0]` has a different expression shape/weight from a plain scalar global
//! `D_X`, changing float temporary register allocation in expressions like `sp60 + D_X[0]`
//! (`lwc1 $f8`/`$f18` vs `$f18`/`$f8`).
//!
//! Case: `aero-fighters-assaul` `func_802E8FAC` (225 insns, IDO 7.1 `-O2 -mips2 -G 0`):
//! `extern f32 D_80344088[]; ... fastSin(sp60 + D_80344088[0])` -> `extern f32 D_80344088; ...
//! fastSin(sp60 + D_80344088)` improved the score 30 -> 20, fixing the `$f8`/`$f18` swap.

use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "extern_zero_index_to_scalar",
    families: &["extern_zero_index_to_scalar"],
    needs: &["source", "name"],
    order: 183,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "extern_zero_index_to_scalar";
const MAX_CHILDREN: usize = 8;

fn is_scalar_type(ty: &str) -> bool {
    matches!(
        ty,
        "s8" | "u8"
            | "char"
            | "signed char"
            | "unsigned char"
            | "s16"
            | "u16"
            | "short"
            | "unsigned short"
            | "s32"
            | "u32"
            | "int"
            | "unsigned int"
            | "f32"
            | "float"
            | "long"
            | "unsigned long"
            | "s64"
            | "u64"
            | "f64"
            | "double"
            | "long long"
            | "unsigned long long"
    )
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

struct ArrayDecl {
    line: usize,
    ty: String,
    name: String,
}

/// Match `extern <scalar_ty> <name>[];` or `extern <scalar_ty> <name>[1];` on a line of its own.
fn array_declaration(line: &str) -> Option<(String, String)> {
    let s = line.trim();
    let rest = s.strip_prefix("extern")?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let rest = rest.trim().strip_suffix(';')?.trim_end();
    let open = rest.rfind('[')?;
    let close = rest.rfind(']')?;
    if close != rest.len() - 1 || open >= close {
        return None;
    }
    let inside = rest[open + 1..close].trim();
    if !inside.is_empty() && inside != "1" {
        return None;
    }
    let before_bracket = rest[..open].trim_end();
    let split = before_bracket.rfind([' ', '\t'])?;
    let ty = before_bracket[..split]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let name = &before_bracket[split + 1..];
    if name.is_empty()
        || !name.chars().all(is_ident)
        || name.starts_with(|c: char| c.is_ascii_digit())
    {
        return None;
    }
    if !is_scalar_type(&ty) {
        return None;
    }
    Some((ty, name.to_string()))
}

/// Every whole-word occurrence of `word` in `text`, as byte offsets.
fn occurrences(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(p) = text[from..].find(word) {
        let at = from + p;
        let end = at + word.len();
        let before = at == 0 || !is_ident(b[at - 1] as char);
        let after = end >= b.len() || !is_ident(b[end] as char);
        if before && after {
            out.push(at);
        }
        from = end;
    }
    out
}

/// If `text[end..]` starts with optional whitespace + `[` + optional whitespace + `0` + optional whitespace + `]`,
/// return the byte offset right after `]`.
fn zero_subscript_end(text: &str, end: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = end;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'[' {
        return None;
    }
    i += 1;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'0' {
        return None;
    }
    i += 1;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b']' {
        return None;
    }
    Some(i + 1)
}

/// Check that every non-declaration occurrence of `decl.name` in `lines` is `name[0]`
/// (and not preceded by `.` or `->`), and at least one occurrence exists in `body`.
fn only_zero_indexed(lines: &[&str], body: &str, decl: &ArrayDecl) -> bool {
    if occurrences(body, &decl.name).is_empty() {
        return false;
    }
    for (i, line) in lines.iter().enumerate() {
        if i == decl.line {
            continue;
        }
        let b = line.as_bytes();
        for at in occurrences(line, &decl.name) {
            // Skip member accesses like `s.name` or `p->name`
            let mut prev = at;
            while prev > 0 && b[prev - 1].is_ascii_whitespace() {
                prev -= 1;
            }
            if prev > 0 && (b[prev - 1] == b'.' || (prev >= 2 && &b[prev - 2..prev] == b"->")) {
                continue;
            }
            if zero_subscript_end(line, at + decl.name.len()).is_none() {
                return false;
            }
        }
    }
    true
}

fn rewrite_one(lines: &[&str], decl: &ArrayDecl) -> String {
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for (i, &l) in lines.iter().enumerate() {
        if i == decl.line {
            let indent = &l[..l.len() - l.trim_start().len()];
            out.push(format!("{indent}extern {} {};", decl.ty, decl.name));
            continue;
        }
        let mut line = l.to_string();
        let hits = occurrences(&line, &decl.name);
        for &at in hits.iter().rev() {
            let b = line.as_bytes();
            let mut prev = at;
            while prev > 0 && b[prev - 1].is_ascii_whitespace() {
                prev -= 1;
            }
            if prev > 0 && (b[prev - 1] == b'.' || (prev >= 2 && &b[prev - 2..prev] == b"->")) {
                continue;
            }
            if let Some(sub_end) = zero_subscript_end(&line, at + decl.name.len()) {
                line.replace_range(at + decl.name.len()..sub_end, "");
            }
        }
        out.push(line);
    }
    out.join("\n")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let text: String = source.iter().collect();
    let body: String = source[fs..fe].iter().collect();
    let lines: Vec<&str> = text.split('\n').collect();

    let mut decls: Vec<ArrayDecl> = vec![];
    let mut dupes: Vec<String> = vec![];
    for (i, l) in lines.iter().enumerate() {
        if let Some((ty, n)) = array_declaration(l) {
            if decls.iter().any(|d| d.name == n) || dupes.contains(&n) {
                decls.retain(|d| d.name != n);
                dupes.push(n);
                continue;
            }
            decls.push(ArrayDecl {
                line: i,
                ty,
                name: n,
            });
        }
    }

    decls.retain(|d| only_zero_indexed(&lines, &body, d));

    let mut out = vec![];
    for d in &decls {
        if out.len() >= MAX_CHILDREN {
            break;
        }
        let cand = rewrite_one(&lines, d);
        if cand != text {
            out.push((cs(FAMILY), cs(&cand)));
        }
    }

    if decls.len() > 1 && out.len() < MAX_CHILDREN {
        let mut all = text.clone();
        for d in &decls {
            let ls: Vec<&str> = all.split('\n').collect();
            let refreshed = ArrayDecl {
                line: d.line,
                ty: d.ty.clone(),
                name: d.name.clone(),
            };
            all = rewrite_one(&ls, &refreshed);
        }
        if all != text {
            out.push((cs(FAMILY), cs(&all)));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "extern_zero_index_to_scalar.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn rewrites_single_zero_indexed_extern_array_to_scalar() {
        let src = concat!(
            "extern f32 D_80344088[];\n",
            "f32 fastSin(f32);\n",
            "f32 f(f32 x) {\n",
            "    return fastSin(x + D_80344088[0]);\n",
            "}\n",
        );
        let out = texts(src);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("extern f32 D_80344088;\n"), "{}", out[0]);
        assert!(out[0].contains("fastSin(x + D_80344088);"), "{}", out[0]);
        assert!(!out[0].contains("D_80344088[0]"), "{}", out[0]);
    }

    #[test]
    fn skips_nonzero_index_or_bare_pointer_decay() {
        let src = concat!(
            "extern f32 A[];\n",
            "extern f32 B[];\n",
            "extern f32 C[4];\n",
            "void g(f32 *);\n",
            "f32 f(int i) {\n",
            "    g(B);\n",
            "    return A[0] + A[1] + B[0] + C[0];\n",
            "}\n",
        );
        assert!(texts(src).is_empty(), "{:?}", texts(src));
    }

    #[test]
    fn two_qualifying_externs_emit_each_plus_combined() {
        let src = concat!(
            "extern f32 D_80000000[];\n",
            "extern s32 D_80000004[1];\n",
            "f32 f(void) {\n",
            "    return D_80000000[0] + (f32)D_80000004[0];\n",
            "}\n",
        );
        let out = texts(src);
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[0].contains("extern f32 D_80000000;\n") && out[0].contains("D_80000004[0]"));
        assert!(out[1].contains("extern s32 D_80000004;\n") && out[1].contains("D_80000000[0]"));
        assert!(
            out[2].contains("extern f32 D_80000000;\n")
                && out[2].contains("extern s32 D_80000004;\n")
                && out[2].contains("return D_80000000 + (f32)D_80000004;")
        );
    }
}
