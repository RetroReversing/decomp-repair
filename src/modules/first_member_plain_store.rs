//! Rust-only repair: a store to a struct's first member through a pointer, written as a plain store through the
//! pointer cast to the member's type (`v->x = e;` -> `*(s16 *)v = e;`), in the function and in the one-line macros
//! it calls.
//!
//! GCC 2.7.2 marks a memory reference "in struct" when it is a member access (or its address is a sum), and its
//! scheduler (`true_dependence`/`anti_dependence`/`output_dependence` in sched.c) lets an in-struct store through a
//! varying pointer pass any access to a scalar global. The same store spelt `*(s16 *)v` is not in struct, so it stays
//! ordered against the global stores around it. A 422-instruction N64 sprite-drawing routine (SN GCC 2.7.2,
//! `-G0 -mips3 -O2`) writes four vertices per quad through a global cursor (`D->x = ...; ...; D++;`); in the target
//! each cursor update (`sw $v1, %lo(cursor)($at)`) sits right after the vertex's `x` store, while with `D->x` every
//! update sank below the next vertex's stores. With the `x` stores written `*(s16 *)D = ...` both quads' cursor
//! updates land where the target has them: 1475 -> 695. No family changes how a member store is spelt.
//!
//! The same program: the member is the struct's first (offset 0), a scalar of a known width, and the pointer is a
//! plain name whose declared type is a pointer to that struct.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "first_member_plain_store",
    families: &["first_member_plain_store"],
    needs: &["source", "name", "header"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "first_member_plain_store";
const LIMIT: usize = 6;
const SCALAR: &str = r"(?:unsigned\s+(?:char|short|int|long)|signed\s+(?:char|short|int)|[su](?:8|16|32)|f32|char|short|int|long|float)";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// Every struct the text defines, by the names a pointer type can use (`Name`, `struct Tag`), with its first member's
/// (type, name) when that member is a plain scalar.
fn structs(text: &[char]) -> Vec<(String, (String, String))> {
    let mut out = vec![];
    let opening = re(&format!(r"\b(typedef\s+)?struct(?:\s+({IDENT}))?\s*\{{"));
    let first = re(&format!(r"\s*(?:volatile\s+|const\s+)*({SCALAR})\s+({IDENT})\s*[,;]"));
    let after = re(&format!(r"\s*({IDENT})\s*;"));
    for m in finditer(&opening, text, 0, text.len()) {
        let brace = span(&m, 0).1 - 1;
        let Some(end) = close(text, brace, '{', '}') else { continue };
        let Some(member) = first.match_at(text, brace + 1) else { continue };
        let kind: String = st(group(text, &member, 1)).split_whitespace().collect::<Vec<_>>().join(" ");
        let field = (kind, st(group(text, &member, 2)));
        if m[4].is_some() {
            out.push((format!("struct {}", st(group(text, &m, 2))), field.clone()));
        }
        if m[2].is_some() {
            if let Some(name) = after.match_at(text, end) {
                out.push((st(group(text, &name, 1)), field));
            }
        }
    }
    out
}

/// The struct type each plain pointer name is declared with (`T *name`, `struct Tag *name`); the last one wins, so a
/// local shadows a global.
fn pointers(text: &[char], kinds: &[(String, (String, String))]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    let decl = re(&format!(r"(?<![\w])((?:struct\s+)?{IDENT})\s*\*\s*({IDENT})\s*(?=[;,=)\[])"));
    for m in finditer(&decl, text, 0, text.len()) {
        let kind: String = st(group(text, &m, 1)).split_whitespace().collect::<Vec<_>>().join(" ");
        let name = st(group(text, &m, 2));
        out.retain(|(n, _)| *n != name);
        if kinds.iter().any(|(k, _)| *k == kind) {
            out.push((name, kind));
        }
    }
    out
}

/// The `(start, end)` of the bodies of one-line `#define NAME(...) BODY` lines before `stop` that `body` calls.
fn called_macros(text: &[char], stop: usize, body: &[char]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let define = re(&format!(r"#[ \t]*define[ \t]+({IDENT})(?:\([^)\n]*\))?"));
    for m in finditer(&define, text, 0, stop) {
        let (ms, me) = span(&m, 0);
        let line_start = text[..ms].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        if text[line_start..ms].iter().any(|c| !c.is_whitespace()) {
            continue;
        }
        let end = text[me..].iter().position(|&c| c == '\n').map_or(text.len(), |p| me + p);
        if text[me..end].iter().rev().find(|c| !c.is_whitespace()) == Some(&'\\') {
            continue; // continued lines are not read
        }
        let macro_name = st(group(text, &m, 1));
        if re(&format!(r"\b{macro_name}\s*\(")).search(body, 0).is_some() {
            out.push((me, end));
        }
    }
    out
}

/// `variants(source, name, header)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(clean);
    let kinds = structs(&context);
    if kinds.is_empty() {
        return vec![];
    }
    let ptrs = pointers(&context, &kinds);
    let mut regions: Vec<(usize, usize)> = vec![(part.opening + 1, part.end)];
    regions.extend(called_macros(source, part.opening, &clean[part.opening..part.end]));
    let mut out: Vec<(Text, Text)> = vec![];
    for (pointer, kind) in &ptrs {
        let Some((_, (ftype, field))) = kinds.iter().rev().find(|(k, _)| k == kind) else { continue };
        let store = re(&format!(r"(?<![\w.>]){pointer}\s*->\s*{field}\s*=(?!=)"));
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for &(lo, hi) in &regions {
            // a macro body is read in the source as written; the function body in its comment-free copy
            let text: &[char] = if lo > part.opening { clean } else { source };
            for m in finditer(&store, text, lo, hi) {
                let (ms, me) = span(&m, 0);
                let mut before = ms;
                while before > lo && text[before - 1].is_whitespace() {
                    before -= 1;
                }
                let prev = if before > lo { text[before - 1] } else { ';' };
                if !matches!(prev, ';' | '{' | '}' | ')') {
                    continue;
                }
                let mut replacement = cs("*(");
                replacement.extend(ftype.chars());
                replacement.extend(cs(" *)"));
                replacement.extend(pointer.chars());
                replacement.extend(cs(" ="));
                edits.push((ms, me, replacement));
            }
        }
        if edits.is_empty() {
            continue;
        }
        let candidate = edit(source, &edits);
        if candidate.as_slice() != source && !out.iter().any(|(_, t)| *t == candidate) {
            out.push((cs(FAMILY), candidate));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "first_member_plain_store.variants" => {
            let [source, fname, header] = a else { return None };
            Some(list(&variants(&text(source), &text(fname), &text(header)), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, header: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(header)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn writes_the_first_member_store_plainly_in_the_body_and_its_macros() {
        let header = "typedef struct { s16 x, y, z; u16 rg; } V;\nextern V *cur;\n";
        let src = "#define PUT(X, Y) cur->x = (X); cur->y = (Y); cur++;\nvoid f(s32 a) {\n    cur->x = a;\n    cur->y = a;\n    PUT(a, 1);\n}\n";
        let got = run(src, header);
        assert_eq!(got.len(), 1, "{got:#?}");
        assert_eq!(
            got[0],
            "#define PUT(X, Y) *(s16 *)cur = (X); cur->y = (Y); cur++;\nvoid f(s32 a) {\n    *(s16 *)cur = a;\n    cur->y = a;\n    PUT(a, 1);\n}\n"
        );
    }

    #[test]
    fn reads_tagged_structs_and_local_pointers() {
        let src = "struct item { u8 kind; u8 n; };\nvoid f(void) {\n    struct item *p = g();\n    p->kind = 3;\n}\n";
        let got = run(src, "");
        assert_eq!(got.len(), 1, "{got:#?}");
        assert!(got[0].contains("    *(u8 *)p = 3;"), "{}", got[0]);
    }

    #[test]
    fn leaves_other_members_compares_and_unknown_pointers() {
        let header = "typedef struct { s16 x, y; } V;\nextern V *cur;\nextern W *other;\n";
        assert!(run("void f(s32 a) {\n    cur->y = a;\n}\n", header).is_empty());
        assert!(run("void f(s32 a) {\n    if (cur->x == a) g();\n}\n", header).is_empty());
        assert!(run("void f(s32 a) {\n    other->x = a;\n}\n", header).is_empty());
        // a first member that is an array is not a plain scalar
        assert!(run("void f(s32 a) {\n    cur->x = a;\n}\n", "typedef struct { s16 x[3]; } V;\nextern V *cur;\n").is_empty());
        // a macro the function does not call is left alone
        let got = run("#define PUT(X) cur->x = (X);\nvoid f(s32 a) {\n    cur->x = a;\n}\n", header);
        assert_eq!(got.len(), 1);
        assert!(got[0].starts_with("#define PUT(X) cur->x = (X);"), "{}", got[0]);
    }
}
