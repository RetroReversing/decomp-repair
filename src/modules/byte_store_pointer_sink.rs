//! Rust-only repair: a store through a global pointer sunk below the next store through it, both written through a
//! block-scoped copy of the pointer (`G->a = x; G->b = y;` as `{ T *p = G; p->b = y; p->a = x; }`).
//!
//! In SN GCC 2.8.1 (`-O2`, N64) cse keeps a global pointer's load in one register across stores of floats and words
//! through it, but a byte store (`s8`/`u8` field, the type that may alias anything) forgets it: the next statement
//! reloads the pointer. The target can show a float or word store through the *old* register after a byte store and
//! the reload (`sb $v0, 0x5c($a1); lw $v1, %lo(G)($a2); swc1 $f0, 0x60($a1)`). Written first, the store comes out
//! before the byte store; written second through `G`, it uses the reloaded pointer. Only the store written after the
//! byte store through a copy taken before it gives both: the old register and the late position. In a
//! 565-instruction N64 player-state function this was the last step (`t = G->unk60; { State *p = G; p->unk5C =
//! T[p->unk40].unk0D; p->unk60 = t + 25.0f; }`, 4320 -> 0 with the function's float literals; each half alone was
//! worse). The family offers every adjacent pair of single-line stores through one global pointer, swapped, in a
//! scope that holds the pointer; the judge decides which pair the target has.
use super::body_line_support::{body, declared, fresh, has_ident, indent, replace_ident, Body};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_store_pointer_sink",
    families: &["byte_store_pointer_sink"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_store_pointer_sink";
const LIMIT: usize = 64;
type Text = Vec<char>;

/// Global pointers declared above the function: `extern T *G;` lines.
fn global_pointers(b: &Body) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for line in &b.lines[..b.first.saturating_sub(1)] {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("extern ") else { continue };
        let Some(decl) = rest.strip_suffix(';') else { continue };
        if !decl.contains('*') || decl.contains('(') || decl.contains('[') || decl.contains(',') || decl.contains('=') {
            continue;
        }
        let name = decl.rsplit(|c: char| c == ' ' || c == '*').next().unwrap_or("").to_string();
        if let Some((ty, false)) = declared(std::slice::from_ref(line), &name) {
            if ty.ends_with('*') && !out.iter().any(|(_, n)| *n == name) {
                out.push((ty, name));
            }
        }
    }
    out
}

/// A call in the line (an identifier directly followed by `(`): it could change the pointer.
fn calls(line: &str) -> bool {
    let b = line.as_bytes();
    (1..b.len()).any(|k| b[k] == b'(' && (b[k - 1].is_ascii_alphanumeric() || b[k - 1] == b'_'))
}

/// `G->field ... = value;` as the whole line: the stored place (text before the `=`) and the field's name.
fn store_through(line: &str, g: &str) -> Option<(String, String)> {
    let t = line.trim();
    if !t.ends_with(';') || t.contains('{') || t.contains('}') || t.contains("++") || t.contains("--") || calls(t) {
        return None;
    }
    let rest = t.strip_prefix(g)?.strip_prefix("->")?;
    let eq = t.find('=')?;
    let after = &t[eq + 1..];
    let before = &t[..eq];
    // a plain `=`: not `==`, not a compound or comparison operator, and only one assignment in the line
    if after.starts_with('=') || before.ends_with(['!', '<', '>', '+', '-', '*', '/', '|', '&', '^', '%']) {
        return None;
    }
    if after.replace("==", "").replace("!=", "").replace("<=", "").replace(">=", "").contains('=') {
        return None;
    }
    let field: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    if field.is_empty() {
        return None;
    }
    Some((before.trim().to_string(), field))
}

/// `->field` read anywhere in the line, as a whole member name.
fn names_field(line: &str, field: &str) -> bool {
    let mut from = 0;
    while let Some(k) = line[from..].find("->") {
        let at = from + k + 2;
        let name: String = line[at..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if name == field {
            return true;
        }
        from = at;
    }
    false
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(b) = body(source, name) else { return vec![] };
    let mut out = vec![];
    for (ty, g) in global_pointers(&b) {
        for k in b.first..b.last.saturating_sub(1) {
            let (l1, l2) = (&b.lines[k], &b.lines[k + 1]);
            let (Some((_, f1)), Some((_, f2))) = (store_through(l1, &g), store_through(l2, &g)) else { continue };
            // the swap keeps the program: neither store's field is read or written by the other line
            if f1 == f2 || names_field(l2, &f1) || names_field(l1, &f2) || indent(l1) != indent(l2) {
                continue;
            }
            let p = fresh(&b.lines, "p");
            let ind = indent(l1);
            let mut lines = b.lines.clone();
            lines.splice(
                k..k + 2,
                [
                    format!("{ind}{{ {ty}{}{p} = {g};", if ty.ends_with('*') { "" } else { " " }),
                    replace_ident(l2, &g, &p),
                    replace_ident(l1, &g, &p),
                    format!("{ind}}}"),
                ],
            );
            out.push((cs(FAMILY), Body::join(&lines)));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_store_pointer_sink.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn sinks_the_store_below_the_byte_store_through_a_copy() {
        let src = "typedef struct { u8 b; f32 a; u8 c; } S;\nextern S *G;\nextern S T[];\nvoid f(f32 t) {\n    t = G->a;\n    G->a = t + 25.0f;\n    G->b = T[G->c].b;\n    h(t);\n}\n";
        let res: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect();
        assert_eq!(
            res,
            vec!["typedef struct { u8 b; f32 a; u8 c; } S;\nextern S *G;\nextern S T[];\nvoid f(f32 t) {\n    t = G->a;\n    { S *p = G;\n    p->b = T[p->c].b;\n    p->a = t + 25.0f;\n    }\n    h(t);\n}\n".to_string()]
        );
    }

    #[test]
    fn keeps_order_when_one_store_reads_the_other() {
        let src = "typedef struct { s32 a; s32 b; } S;\nextern S *G;\nvoid f(s32 t) {\n    G->a = t;\n    G->b = G->a + 1;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_calls_and_compound_updates_alone() {
        let src = "typedef struct { s32 a; s32 b; } S;\nextern S *G;\nvoid f(s32 t) {\n    G->a = g(t);\n    G->b |= 1;\n    G->a = t;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
