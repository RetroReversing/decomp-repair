//! Rust-only repair: a local's assignment inside a one-statement `do { } while (0);` fence, unwrapped and written where
//! the local is first used (`assignment_at_use` on the unfenced statement).
//!
//! A search leaves fences around single statements (`do { p = a->next; } while (0);`); `assignment_at_use` takes only a
//! bare `v = E;` line, and `scaffold_strip` opens the fence where it stands, so the move a fenced assignment needs is two
//! steps that each leave the score where it was. On a 20-instruction field setter of a GBA game (`old_agbcc
//! -mthumb-interwork -O2`) the saved best had the pointer load fenced above a byte store (`ldr r2, [r0, #0x18]` one
//! store too early): with the flag byte's bit written as a bit-field (`byte_mask_bitfield`) it stayed at 60, opened in
//! place 60, and sunk below the store it was exact. `prove_chain --families all` found no step from 60.
//!
//! For each fence that holds exactly one assignment to a name, the fence is opened and `assignment_at_use` asked for
//! its moves of that statement (sunk to just before its first use, or folded into it); its checks apply unchanged (the
//! local is declared, the value has no call, nothing between assigns a name the value reads). Only children that moved
//! this statement are kept.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fenced_assignment_at_use",
    families: &["fenced_assignment_at_use"],
    needs: &["source", "name"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "fenced_assignment_at_use";
const LIMIT: usize = 6;
type Text = Vec<char>;

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let fence = re_m(&format!(
        r"^([ \t]*)do\s*\{{\s*({IDENT}\s*=(?!=)\s*[^;{{}}]+;)\s*\}}\s*while\s*\(\s*0\s*\)\s*;[ \t]*\n"
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&fence, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        let (ss, se) = span(&hit, 2);
        let mut line: Text = group(clean, &hit, 1).to_vec();
        line.extend_from_slice(&source[ss..se]);
        line.push('\n');
        let mut open: Text = source[..start].to_vec();
        open.extend_from_slice(&line);
        open.extend_from_slice(&source[end..]);
        for (_, child) in super::assignment_use_repairs::variants(&open, name) {
            // Only the moves of this statement: everything before it unchanged, and it is gone from its place.
            if child.len() < start + line.len() || child[..start] != open[..start] || child[start..start + line.len()] == line[..] {
                continue;
            }
            let child = (cs(FAMILY), child);
            if !out.contains(&child) {
                out.push(child);
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fenced_assignment_at_use.variants" => {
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
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn sinks_a_fenced_load_below_the_store_before_its_use() {
        let src = "void f(Rec *a) {\n    Sub *b;\n\n    a->m0_bit4 = 1;\n    do { b = a->m18; } while (0);\n    a->m4 = 2;\n    b->m8 = 2;\n    b->m9 = 0;\n}\n";
        let children = run(src);
        assert_eq!(children[0], "void f(Rec *a) {\n    Sub *b;\n\n    a->m0_bit4 = 1;\n    a->m4 = 2;\n    b = a->m18;\n    b->m8 = 2;\n    b->m9 = 0;\n}\n");
        assert!(children.iter().all(|c| !c.contains("do {")));
    }

    #[test]
    fn leaves_unfenced_assignments_calls_and_a_changed_operand() {
        // a bare assignment is assignment_at_use's own
        assert!(run("void f(Rec *a) {\n    Sub *b;\n    b = a->m18;\n    a->m4 = 2;\n    b->m8 = 2;\n}\n").is_empty());
        // a call in the value
        assert!(run("void f(Rec *a) {\n    Sub *b;\n    do { b = g(a); } while (0);\n    a->m4 = 2;\n    b->m8 = 2;\n}\n").is_empty());
        // the value's base reassigned before the use
        assert!(run("void f(Rec *a) {\n    Sub *b;\n    do { b = a->m18; } while (0);\n    a = 0;\n    b->m8 = 2;\n}\n").is_empty());
        // two statements in the fence
        assert!(run("void f(Rec *a) {\n    Sub *b;\n    do { b = a->m18; a->m4 = 1; } while (0);\n    a->m4 = 2;\n    b->m8 = 2;\n}\n").is_empty());
    }
}
