//! outer_address_local_inline: a pointer local that only names a field's address (`at = &obj->pos;`, set once before a
//! loop and read inside it), written back as the address expression at each use.
//!
//! Why: GCC 2.7.2's loop.c hoists an invariant address out of an inner loop and marks it `moved_once`; when the outer
//! loop then moves it again, `move_movables` doubles that loop's `insn_count` for every later movable ("halved since
//! already moved"). A local computed before both loops is never an inner-loop movable, so the outer loop keeps the
//! smaller count and hoists cheap float constants (`32.0f`, `3.0f`) into saved registers that the target reloads each
//! pass. Writing `&obj->pos` in the inner loop's calls restores the doubling. Seen on a 441-instruction N64 task
//! (gcc-2.7.2-kmc -O2 -g): the hoisted `32.0f` was the last difference (635 -> 0).
//!
//! The rewrite keeps the program: the local is assigned exactly once, to `&base->field[.field...]`, before every other
//! use; it is never written again or has its address taken; and `base` is not assigned after that point, so every use
//! reads the same address.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "outer_address_local_inline",
    families: &["outer_address_local_inline"],
    needs: &["source", "name"],
    order: 166,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "outer_address_local_inline";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// Brace depth of `position` inside `text[from..]`.
fn depth(text: &[char], from: usize, position: usize) -> i32 {
    let mut d = 0;
    for &c in &text[from..position] {
        if c == '{' {
            d += 1;
        } else if c == '}' {
            d -= 1;
        }
    }
    d
}

/// Whether the use at `start..end` stands alone as a call argument or an assignment's right side, so the address
/// expression needs no parentheses there.
fn bare_context(text: &[char], start: usize, end: usize) -> bool {
    let before = text[..start].iter().rev().find(|c| !c.is_whitespace());
    let after = text[end..].iter().find(|c| !c.is_whitespace());
    matches!(before, Some('(') | Some(',') | Some('=')) && matches!(after, Some(',') | Some(')') | Some(';'))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let declaration = re(r"(?m)^[ \t]*(?:struct\s+)?[A-Za-z_]\w*\s*\*\s*([A-Za-z_]\w*)\s*;[ \t]*\n?");
    let mut result = vec![];
    for d in finditer(&declaration, clean, lo, hi) {
        let (decl_start, decl_end) = (d[0].unwrap(), d[1].unwrap());
        let local = st(group(clean, &d, 1));
        let local_esc = st(&escape(&cs(&local)));
        let word = re(&format!(r"(?<![\w.>]){local_esc}\b"));
        let uses: Vec<(usize, usize)> = finditer(&word, clean, lo, hi)
            .into_iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(s, _)| !(decl_start <= s && s < decl_end))
            .collect();
        if uses.len() < 2 {
            continue;
        }
        let assignment = re(&format!(
            r"(?m)^[ \t]*{local_esc}\s*=\s*((?&)\s*([A-Za-z_]\w*)\s*->\s*[A-Za-z_]\w*(?:\s*\.\s*[A-Za-z_]\w*)*)\s*;[ \t]*\n?"
        ));
        let Some(a) = finditer(&assignment, clean, decl_end, hi).into_iter().next() else { continue };
        let (a_start, a_end) = (a[0].unwrap(), a[1].unwrap());
        let value: Text = group(clean, &a, 1).to_vec();
        let base = st(group(clean, &a, 2));
        if base == local || depth(clean, lo, a_start) != 0 {
            continue;
        }
        // The assignment is the first use, and the only write.
        if !(a_start <= uses[0].0 && uses[0].1 <= a_end) {
            continue;
        }
        let rest = &uses[1..];
        let write_after = re(r"\s*(?:\+\+|--|(?:<<|>>|[-+*/%&|^])?=(?!=))");
        let written = rest.iter().any(|&(s, e)| {
            write_after.match_at(clean, e).is_some()
                || clean[..s].iter().rev().find(|c| !c.is_whitespace()).is_some_and(|&c| c == '&')
                || (s >= 2 && (clean[s - 2..s] == ['+', '+'] || clean[s - 2..s] == ['-', '-']))
        });
        if written {
            continue;
        }
        let base_esc = st(&escape(&cs(&base)));
        let base_write = re(&format!(
            r"(?<![\w.>]){base_esc}\s*(?:\+\+|--|(?:<<|>>|[-+*/%&|^])?=(?!=))|(?:\+\+|--)\s*{base_esc}\b|(?&)\s*{base_esc}\b"
        ));
        if finditer(&base_write, clean, a_end, hi).into_iter().next().is_some() {
            continue;
        }
        let mut edits = vec![(decl_start, decl_end, vec![]), (a_start, a_end, vec![])];
        for &(s, e) in rest {
            let text = if bare_context(clean, s, e) {
                value.clone()
            } else {
                let mut t = vec!['('];
                t.extend_from_slice(&value);
                t.push(')');
                t
            };
            edits.push((s, e, text));
        }
        result.push((cs(FAMILY), edit(source, &edits)));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "outer_address_local_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOP: &str = "void f(void) {\n    Effect *shadow;\n    Vec3 *at;\n    s32 i;\n\n    shadow = spawn();\n    at = &shadow->pos;\n    for (;;) {\n        for (i = 0; i < 4; i++) {\n            if (hit(i)) {\n                play(0x31, at, 256.0f);\n                puffs(at, 0.0f);\n            }\n        }\n        g = *at;\n    }\n}\n";

    #[test]
    fn writes_the_address_at_each_use() {
        let res = variants(&cs(LOOP), &cs("f"));
        assert_eq!(res.len(), 1);
        let out = st(&res[0].1);
        assert!(!out.contains("Vec3 *at;"));
        assert!(!out.contains("at = &shadow->pos;"));
        assert!(out.contains("play(0x31, &shadow->pos, 256.0f);"));
        assert!(out.contains("puffs(&shadow->pos, 0.0f);"));
        assert!(out.contains("g = *(&shadow->pos);"));
    }

    #[test]
    fn leaves_a_local_whose_base_changes() {
        let src = LOOP.replace("        g = *at;\n", "        shadow = spawn();\n");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_local_written_again() {
        let src = LOOP.replace("        g = *at;\n", "        at++;\n");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_an_assignment_inside_a_block() {
        let src = LOOP.replace("    at = &shadow->pos;\n    for (;;) {\n", "    for (;;) {\n    at = &shadow->pos;\n");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }
}
