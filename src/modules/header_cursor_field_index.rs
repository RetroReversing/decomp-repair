//! Rust-only repair: a record cursor that the `for` header steps beside its counter, `for (i = 0; ...; p++, i++)`
//! with `p->x` in the body, written as the counter indexing the cursor, `for (i = 0; ...; i++)` with `p[i].x`.
//!
//! A stepped cursor is a biv of its own: GCC 2.7.2's loop pass keeps it, then strength-reduces the other fields'
//! addresses (`p + 2`, `p + 4`, `p + 6`) into a second register (`addiu $t4, $v1, 0xe`, loads at -4/-2/0) and walks
//! both. Indexed by the counter, every field is one giv of the counter, combined into one register at the record's
//! base (`move $t4, $v0`, loads at 0/2/4/6). In a 1,537-instruction N64 draw routine (a PSX port, SN64 GCC 2.7.2
//! `-O2`) a marker loop `mk = D_M + 1; for (i = 0; i < D_N; mk++, i++) { ... mk->x ... mk->r ... }` written
//! `for (i = 0; i < D_N; i++) { ... mk[i].x ... mk[i].r ... }` went 2205 -> 1295; spelling the base in the subscript
//! (`D_M[i + 1].x`) scored 3910.
//!
//! Conditions: the header's first clause is `I = 0` and its last is `P++, I++` or `I++, P++` (either `++` side); the
//! body is braced, reads `P` only as `P->field` and never assigns it; the test does not read `P`, and nothing after
//! the loop in the function reads `P` (it would no longer have walked).
use super::integer_repair_support::{edit, view};
use super::label_if_goto_copy::close_of;
use super::pattern_repairs::re;
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "header_cursor_field_index",
    families: &["header_cursor_field_index"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "header_cursor_field_index";
const LIMIT: usize = 40;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// Split `text` at its top-level `sep`, trimmed.
fn split_top(text: &str, sep: char) -> Vec<String> {
    let mut out = vec![];
    let mut depth = 0i64;
    let mut cur = String::new();
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if c == sep && depth == 0 {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    out.push(cur.trim().to_string());
    out
}

fn is_ident(t: &str) -> bool {
    let mut it = t.chars();
    matches!(it.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && it.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `X++` or `++X`: the name stepped.
fn stepped(t: &str) -> Option<&str> {
    let t = t.trim();
    let name = t.strip_suffix("++").or_else(|| t.strip_prefix("++"))?.trim();
    is_ident(name).then_some(name)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let header = re(r"\bfor\s*\(");
    let mut out: Vec<(Text, Text)> = vec![];
    let mut at = part.opening;
    while let Some(m) = header.search(&clean[..part.end], at) {
        let open = m[1].unwrap() - 1;
        at = m[1].unwrap();
        let Some(close) = close_of(clean, open) else { continue };
        let clauses = split_top(&s(&clean[open + 1..close]), ';');
        if clauses.len() != 3 {
            continue;
        }
        let first = split_top(&clauses[0], '=');
        if first.len() != 2 || !is_ident(&first[0]) || first[1] != "0" {
            continue;
        }
        let counter = first[0].as_str();
        let steps = split_top(&clauses[2], ',');
        if steps.len() != 2 {
            continue;
        }
        let names: Vec<Option<&str>> = steps.iter().map(|x| stepped(x)).collect();
        let cursor = match (names[0], names[1]) {
            (Some(a), Some(b)) if a == counter && b != counter => b,
            (Some(a), Some(b)) if b == counter && a != counter => a,
            _ => continue,
        };
        let word = re(&format!(r"\b{}\b", s(&escape(&cs(cursor)))));
        if word.search(&cs(&clauses[1]), 0).is_some() {
            continue;
        }
        // the braced body
        let mut b = close + 1;
        while b < part.end && clean[b].is_whitespace() {
            b += 1;
        }
        if clean.get(b) != Some(&'{') {
            continue;
        }
        let Some(body_end) = close_of(clean, b) else { continue };
        let uses = word.find_all(&clean[b..body_end]);
        if uses.is_empty() {
            continue;
        }
        let mut edits = vec![];
        let mut ok = true;
        for u in &uses {
            let (us, ue) = (b + u[0].unwrap(), b + u[1].unwrap());
            let after = s(&clean[ue..(ue + 2).min(clean.len())]);
            if after != "->" {
                ok = false;
                break;
            }
            edits.push((us, ue + 2, cs(&format!("{cursor}[{counter}]."))));
        }
        if !ok {
            continue;
        }
        // read after the loop: the cursor would no longer have walked
        if word.search(&clean[..part.end], body_end).is_some() {
            continue;
        }
        // the header's step list keeps only the counter
        let close_text = s(&clean[open + 1..close]);
        let last_semi = close_text.rfind(';').unwrap();
        let steps_start = open + 1 + close_text[..last_semi].chars().count() + 1;
        edits.push((steps_start, close, cs(&format!(" {counter}++"))));
        let child = edit(source, &edits);
        if child != source && !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY), child));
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
        "header_cursor_field_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_the_cursor_by_the_counter() {
        let src = "void f(void) {\n    Mk *mk;\n    s32 i;\n    mk = D_M + 1;\n    for (i = 0; i < D_N; mk++, i++) {\n        g(mk->x - 1, mk->r);\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        let kid = s(&res[0].1);
        assert!(kid.contains("for (i = 0; i < D_N; i++) {\n        g(mk[i].x - 1, mk[i].r);"), "{kid}");
        assert!(kid.contains("mk = D_M + 1;"), "{kid}");
    }

    #[test]
    fn leaves_cursors_read_otherwise_or_later() {
        let plain = "void f(void) {\n    for (i = 0; i < n; i++, p++) {\n        g(*p);\n    }\n}\n";
        assert!(variants(&cs(plain), &cs("f")).is_empty());
        let later = "void f(void) {\n    for (i = 0; i < n; i++, p++) {\n        g(p->x);\n    }\n    h(p);\n}\n";
        assert!(variants(&cs(later), &cs("f")).is_empty());
        let tested = "void f(void) {\n    for (i = 0; p->x; i++, p++) {\n        g(p->x);\n    }\n}\n";
        assert!(variants(&cs(tested), &cs("f")).is_empty());
    }
}
