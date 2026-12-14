//! field_transfer_readback: a value moved from one field to another through a local (`v = o->a; o->a = 0; o->b = v;`),
//! written as the store from the field and the read-back of the field it went to (`o->b = o->a; o->a = 0; v = o->b;`).
//!
//! SN GCC 2.8.1 (`-G0 -mips3 -O2`), on a 42-instruction list-node handler that takes a pending node and makes it
//! current: the target loads the node into `$v0`, clears the pending field, copies `$v0` to `$v1` (`addu $v1, $v0,
//! $zero`), tests `$v1` and stores `$v0` in the delay slot. Every spelling through the local (an inline helper, the
//! assignment in the condition, a second temporary, any order of the three statements) compiled to the same code with
//! no copy (110). Storing the loaded value straight into the new field and reading that field back gave the copy
//! (110 -> 0). Hypothesis: cse replaces the read-back with the register it knows holds the field and records the
//! result as a new register set by a copy, which it then does not fold away; the copy's register lives into the `if`
//! body while the loaded one only feeds the store, so both stay global and the copy survives allocation. The same
//! shape (`o->b = o->a; v = o->a;`) is in a matched sibling of the same game. Offered for the three-statement form
//! with an optional clear of the source field between, the clear kept where it was.

use super::{cs, RustRepairMeta};

const FAMILY: &str = "field_transfer_readback";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !s.chars().next().unwrap().is_ascii_digit()
}

/// A memory access a statement can store to: `*p`, `p->f`, `p[i]`, a cast deref, `M2C_FIELD(...)`.
fn memory(s: &str) -> bool {
    !s.is_empty() && (s.starts_with('*') || s.contains("->") || s.ends_with(']') || s.starts_with("M2C_FIELD("))
}

/// `LHS = RHS;` as (LHS, RHS), both trimmed; no compound assignment or comparison.
fn assign(line: &str) -> Option<(&str, &str)> {
    let body = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = body.split_once(" = ")?;
    let (lhs, rhs) = (lhs.trim(), rhs.trim());
    if lhs.is_empty() || rhs.is_empty() || rhs.contains(" = ") || lhs.ends_with(['+', '-', '*', '/', '|', '&', '^', '<', '>', '!']) {
        return None;
    }
    Some((lhs, rhs))
}

/// A constant a field is cleared with: `0`, `NULL`, a number, possibly cast.
fn constant(s: &str) -> bool {
    let s = match s.strip_prefix('(') {
        Some(rest) => rest.split_once(')').map(|(_, v)| v.trim()).unwrap_or(s),
        None => s,
    };
    s == "NULL" || s.starts_with("0x") || s.starts_with("-0x") || (!s.is_empty() && s.trim_start_matches('-').chars().all(|c| c.is_ascii_digit()))
}

/// `(family, child)`: each `v = SRC; [SRC = K;] DEST = v;` (SRC and DEST memory, DEST not naming `v`) rewritten as
/// `DEST = SRC; [SRC = K;] v = DEST;`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some(head) = text.find(&format!("{name}(")) else { return vec![] };
    let Some(open) = text[head..].find('{').map(|p| p + head) else { return vec![] };
    let mut starts = vec![];
    let mut at = open;
    while let Some(p) = text[at..].find('\n') {
        starts.push(at + p + 1);
        at += p + 1;
    }
    let mut out = vec![];
    for i in 0..starts.len() {
        let a = starts[i];
        let Some(&b) = starts.get(i + 1) else { break };
        let first = &text[a..b];
        let Some((v, src)) = assign(first) else { continue };
        if !ident(v) || !memory(src) || src.contains(v) {
            continue;
        }
        // An optional clear of the source field, then the store of the local.
        for gap in 0..2 {
            let Some(&c) = starts.get(i + 1 + gap) else { break };
            let Some(&d) = starts.get(i + 2 + gap) else { break };
            let middle = &text[b..c];
            if gap == 1 {
                match assign(middle) {
                    Some((lhs, rhs)) if lhs == src && constant(rhs) => {}
                    _ => continue,
                }
            }
            let last = &text[c..d];
            let Some((dest, value)) = assign(last) else { continue };
            if value != v || !memory(dest) || dest.contains(v) || dest == src {
                continue;
            }
            let indent: String = first.chars().take_while(|ch| ch.is_whitespace()).collect();
            let child = format!(
                "{}{indent}{dest} = {src};\n{middle}{indent}{v} = {dest};\n{}",
                &text[..a],
                &text[d..]
            );
            out.push((cs(FAMILY), cs(&child)));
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
        "field_transfer_readback.variants" => {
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
    fn moves_the_field_and_reads_the_destination_back() {
        let src = "void f(T *o) {\n    void *next;\n    g();\n    next = o->pending;\n    o->pending = NULL;\n    o->current = next;\n    if (next != NULL) {\n        h(next);\n    }\n}\n";
        assert_eq!(
            one(src),
            vec!["void f(T *o) {\n    void *next;\n    g();\n    o->current = o->pending;\n    o->pending = NULL;\n    next = o->current;\n    if (next != NULL) {\n        h(next);\n    }\n}\n".to_string()]
        );
    }

    #[test]
    fn works_without_the_clear() {
        let src = "void f(T *o) {\n    s32 v;\n    v = o->a;\n    o->b = v;\n    h(v);\n}\n";
        assert_eq!(one(src), vec!["void f(T *o) {\n    s32 v;\n    o->b = o->a;\n    v = o->b;\n    h(v);\n}\n".to_string()]);
    }

    #[test]
    fn needs_memory_on_both_sides_and_the_same_local() {
        assert!(one("void f(T *o) {\n    v = a;\n    o->b = v;\n}\n").is_empty());
        assert!(one("void f(T *o) {\n    v = o->a;\n    w = v;\n}\n").is_empty());
        assert!(one("void f(T *o) {\n    v = o->a;\n    o->a = 0;\n    o->b = w;\n}\n").is_empty());
        assert!(one("void f(T *o) {\n    v = o->a;\n    o->c = 0;\n    o->b = v;\n}\n").is_empty());
        assert!(one("void f(T *o) {\n    v = o->a;\n    o->v[v] = v;\n}\n").is_empty());
    }
}
