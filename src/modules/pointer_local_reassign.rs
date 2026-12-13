//! Rust-only repair: a pointer local set once to a constant address, set to it again at the head of an `if` block that
//! reads through it, so the reads there start from a fresh value.
//!
//! ```text
//! u8 *tbl;                                       u8 *tbl;
//! do { tbl = (u8 *)&D_tbl + 2; } while (0);      do { tbl = (u8 *)&D_tbl + 2; } while (0);
//! ...                                            ...
//! y = *(s16 *)(tbl + o * 2 + 4);                 y = *(s16 *)(tbl + o * 2 + 4);
//! if (y != 0) {                          ->      if (y != 0) {
//!     f(x + *(s16 *)(tbl + o * 2 + 2), y);           tbl = (u8 *)&D_tbl + 2;
//! }                                                  f(x + *(s16 *)(tbl + o * 2 + 2), y);
//!                                                }
//! ```
//!
//! The case (SN GCC 2.7.2, `-O2`, a 1,016-instruction N64 menu-drawing function, 337 -> 222): a title group whose
//! guard reads one halfword of a row and whose call reads the next. The target computes the row's address (`addu v0,
//! s0, v1`) again before the second load; with one value of the pointer CSE reuses the first sum. Set again, the
//! pointer is a new value, CSE has no sum of it to reuse, and the address is computed again as the target does. It
//! helped one group and not the next (both at once scored 357), so each block is offered alone first.
//!
//! Offered for `T *p;` set exactly once to a fixed address and then read inside a later `if` block whose first
//! statement can follow the repeated assignment. The repair offers each eligible block and all of them together.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::pointer_tie_repairs::fixed_object_address;
use super::update_chain_block_local::{depths, enclosing, is_ident, matching, mentions, plain_write, s, statement_start};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_local_reassign",
    families: &["pointer_local_reassign"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pointer_local_reassign";
const LIMIT: usize = 5;

type Text = Vec<char>;

const TYPE_WORDS: &[&str] = &[
    "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "int", "char", "short", "long", "unsigned",
    "signed", "float", "double", "struct", "union", "const", "volatile", "static", "register", "void",
];

/// Whether the statement text `t` declares something (starts with a type word, or `Name *x`/`Name x` then `;`, `=`, `[`).
fn declaration(t: &str) -> bool {
    let t = t.trim_start();
    let word: String = t.chars().take_while(|c| is_ident(*c)).collect();
    if word.is_empty() {
        return false;
    }
    if TYPE_WORDS.contains(&word.as_str()) {
        return true;
    }
    let rest = t[word.len()..].trim_start().trim_start_matches('*').trim_start();
    let name: String = rest.chars().take_while(|c| is_ident(*c)).collect();
    if name.is_empty() || name.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return false;
    }
    let after = rest[name.len()..].trim_start();
    after.starts_with(';') || (after.starts_with('=') && !after.starts_with("==")) || after.starts_with('[')
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let d = depths(clean);
    let mut out: Vec<Text> = vec![];
    // pointer declarations `T *p;` on their own
    let text = s(&clean[lo..hi]);
    let mut decls: Vec<(String, usize)> = vec![];
    let mut off = 0;
    for line in text.split('\n') {
        let at = lo + text[..off].chars().count();
        off += line.len() + 1;
        let t = line.trim();
        let Some(body) = t.strip_suffix(';') else { continue };
        let Some(star) = body.rfind('*') else { continue };
        let ty = body[..star].trim();
        let v = body[star + 1..].trim();
        if ty.is_empty() || v.is_empty() || !v.chars().all(is_ident) || !ty.chars().all(|c| is_ident(c) || c == ' ') {
            continue;
        }
        if !TYPE_WORDS.iter().any(|w| ty.split_whitespace().any(|x| x == *w)) && ty.split_whitespace().count() != 1 {
            continue;
        }
        decls.push((v.to_string(), at));
    }
    for (v, at) in decls {
        let vc = cs(&v);
        let scope = enclosing(clean, lo - 1, at + 1).first().copied().unwrap_or(lo - 1);
        let Some(scope_close) = (if scope == lo - 1 { Some(hi) } else { matching(clean, scope) }) else { continue };
        let uses = mentions(clean, &vc, at, scope_close);
        let writes: Vec<usize> = uses.iter().copied().filter(|&p| plain_write(clean, &vc, p)).collect();
        if writes.len() != 1 || !mentions(clean, &cs(&format!("&{v}")), lo, hi).is_empty() {
            continue;
        }
        let w = writes[0];
        if !statement_start(clean, &d, w) {
            continue;
        }
        let eq = (w + vc.len()..hi).find(|&j| clean[j] == '=').unwrap();
        let Some(semi) = (eq..hi).find(|&j| clean[j] == ';' && d.paren[j] == d.paren[w]) else { continue };
        let e = s(&clean[eq + 1..semi]).trim().to_string();
        if !fixed_object_address(&part, &e) || uses.iter().any(|&p| p > w && p < semi + 1 && p != w) {
            continue;
        }
        // `++`/`--`/compound updates of the pointer anywhere would make a second set wrong
        let stepped = uses.iter().any(|&p| {
            let after = s(&clean[p + vc.len()..(p + vc.len() + 3).min(hi)]);
            let a = after.trim_start();
            a.starts_with("++") || a.starts_with("--") || (a.len() > 1 && "+-*/&|^".contains(&a[..1]) && a[1..].starts_with('='))
        }) || uses.iter().any(|&p| {
            let before = s(&clean[p.saturating_sub(2)..p]);
            before.ends_with("++") || before.ends_with("--")
        });
        if stepped {
            continue;
        }
        // later `if (...) {` blocks of the scope that read the pointer
        let mut blocks: Vec<(usize, String)> = vec![];
        for i in mentions(clean, &cs("if"), semi, scope_close) {
            let k = (i + 2..hi).find(|&j| !clean[j].is_whitespace()).unwrap_or(hi);
            if k >= hi || clean[k] != '(' {
                continue;
            }
            let Some(cc) = matching(clean, k) else { continue };
            let Some(b) = (cc + 1..hi).find(|&j| !clean[j].is_whitespace()) else { continue };
            if clean[b] != '{' {
                continue;
            }
            let Some(bc) = matching(clean, b) else { continue };
            if mentions(clean, &vc, b, bc).is_empty() {
                continue;
            }
            let Some(first) = (b + 1..bc).find(|&j| !clean[j].is_whitespace()) else { continue };
            let first_stmt: String = s(&clean[first..bc]).split(';').next().unwrap_or("").to_string();
            if declaration(&first_stmt) {
                continue;
            }
            let line_start = clean[..first].iter().rposition(|&c| c == '\n').map_or(0, |x| x + 1);
            let indent: String = clean[line_start..first].iter().collect();
            let insert = if indent.chars().all(|c| c == ' ' || c == '\t') && line_start > b {
                format!("{v} = {e};\n{indent}")
            } else {
                format!("{v} = {e}; ")
            };
            blocks.push((first, insert));
        }
        for (first, insert) in &blocks {
            out.push(edit(source, &[(*first, *first, cs(insert))]));
        }
        if blocks.len() > 1 {
            let all: Vec<Edit> = blocks.iter().map(|(f, i)| (*f, *f, cs(i))).collect();
            out.push(edit(source, &all));
        }
    }
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|t| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_local_reassign.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 o, s32 x) {\n    s32 y;\n    {\n        u8 *tbl;\n        do { tbl = (u8 *)&D_tbl + 2; } while (0);\n        y = *(s16 *)(tbl + o * 2 + 4);\n        if (y != 0) {\n            g(x + *(s16 *)(tbl + o * 2 + 2), y);\n        }\n        if (*(s16 *)(tbl + o * 2 + 8) != 0) {\n            g(x + *(s16 *)(tbl + o * 2 + 6), 0);\n        }\n    }\n}\n";

    #[test]
    fn sets_the_pointer_again_in_each_block_that_reads_it() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 3, "{res:?}");
        let first = s(&res[0].1);
        assert!(first.contains("        if (y != 0) {\n            tbl = (u8 *)&D_tbl + 2;\n            g(x + *(s16 *)(tbl + o * 2 + 2), y);"), "{first}");
        assert_eq!(first.matches("tbl = (u8 *)&D_tbl + 2;").count(), 2, "{first}");
        assert_eq!(s(&res[2].1).matches("tbl = (u8 *)&D_tbl + 2;").count(), 3);
    }

    #[test]
    fn leaves_a_pointer_that_is_stepped_set_twice_or_set_from_a_call() {
        let stepped = SRC.replace("        if (y != 0) {\n", "        tbl++;\n        if (y != 0) {\n");
        assert!(variants(&cs(&stepped), &cs("f")).is_empty());
        let twice = SRC.replace("        if (y != 0) {\n", "        tbl = 0;\n        if (y != 0) {\n");
        assert!(variants(&cs(&twice), &cs("f")).is_empty());
        let call = SRC.replace("(u8 *)&D_tbl + 2", "(u8 *)h()");
        assert!(variants(&cs(&call), &cs("f")).is_empty());
    }

    #[test]
    fn keeps_the_old_pointer_when_a_render_buffer_cursor_is_advanced() {
        let src = "extern unsigned int *cursor;\nvoid f(int ready) {\n    unsigned int *head;\n    head = cursor;\n    cursor = head - 16;\n    if (ready) {\n        head[-1] = 1;\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn accepts_a_fixed_numeric_address() {
        let src = SRC.replace("(u8 *)&D_tbl + 2", "(u8 *)0x80004000 + 2");
        let res = variants(&cs(&src), &cs("f"));
        assert_eq!(res.len(), 3);
        assert!(s(&res[0].1).contains("if (y != 0) {\n            tbl = (u8 *)0x80004000 + 2;"));
    }

    #[test]
    fn refuses_runtime_indexing_and_shadowable_addresses() {
        let indexed = SRC.replace("(u8 *)&D_tbl + 2", "(u8 *)&D_cursor[2]");
        assert!(variants(&cs(&indexed), &cs("f")).is_empty());
        let shadowed = SRC.replace("        u8 *tbl;", "        u8 *tbl;\n        u8 D_tbl;");
        assert!(variants(&cs(&shadowed), &cs("f")).is_empty());
    }

    #[test]
    fn keeps_a_block_that_starts_with_a_declaration() {
        let src = SRC.replace("        if (y != 0) {\n            g(", "        if (y != 0) {\n            s32 t = 1;\n            g(");
        let res = variants(&cs(&src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(!s(&res[0].1).contains("{\n            tbl = (u8 *)&D_tbl + 2;\n            s32 t"));
    }
}
