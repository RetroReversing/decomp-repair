//! Rust-only repair: a statement that steps a variable by one, spelled `x += 1;` (m2c's spelling) or `x++;`, written
//! the other way.
//!
//! The two spellings are the same program and compile alike once optimising, but GCC 2.7.2 at `-O0` (KMC `-O0 -g`
//! and SN64 `-O0`) expands them differently: `p += 1;` adds into the variable's own register before the store
//! (`lw $v1; addiu $v1,$v1,1; sw $v1`), while `p++;` adds into a fresh one and copies it back (`lw $v1; addiu
//! $v0,$v1,1; addu $v1,$v0,$zero; sw $v1`). An N64 game's byte-writer of a big-endian word (43 instructions, the
//! cursor stepped four times) scored 440 under KMC `-O0 -g` with m2c's `arg1 += 1;` and 0 with `arg1++;`.
//! Families:
//! * `o0_step_spelling`: every statement-level `x += 1;` / `x -= 1;` written `x++;` / `x--;` (one child), and
//!   every `x++;` / `x--;` statement written `x += 1;` / `x -= 1;` (another), plus one child per variable when several
//!   are stepped.
//!
//! Only whole statements change (after `;`, `{`, `}` or at a line's start, ending in `;`), so a step inside an
//! expression or a `for` header keeps its value.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re_m, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "o0_step_spelling",
    families: &["o0_step_spelling"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const PER_VARIABLE: usize = 4;

/// The statement-level steps of one spelling: `(variable, edit)` for each.
fn steps(source: &[char], name: &[char], to_postfix: bool) -> Vec<(Text, Edit)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let pattern = if to_postfix {
        format!(r"(?:(?<=[;{{}}])|^)[ \t]*({IDENT})[ \t]*([-+])=[ \t]*1[ \t]*;")
    } else {
        format!(r"(?:(?<=[;{{}}])|^)[ \t]*({IDENT})[ \t]*(\+\+|--)[ \t]*;")
    };
    let rx = re_m(&pattern);
    let mut out = vec![];
    for m in finditer(&rx, clean, lo, hi) {
        // A `;` inside a `for (` header is not a statement's end: `for (; n--; ..)` tests the old value of `n`.
        if clean[lo..m[0].unwrap()].iter().fold(0i32, |d, &c| d + i32::from(c == '(') - i32::from(c == ')')) > 0 {
            continue;
        }
        let x = group(clean, &m, 1).to_vec();
        let op = group(clean, &m, 2)[0];
        let (st, en) = (m[2].unwrap(), m[1].unwrap());
        let xs: String = x.iter().collect();
        let text = if to_postfix { format!("{xs}{op}{op};") } else { format!("{xs} {op}= 1;") };
        out.push((x, (st, en, cs(&text))));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    for to_postfix in [true, false] {
        let found = steps(source, name, to_postfix);
        if found.is_empty() {
            continue;
        }
        let all: Vec<Edit> = found.iter().map(|(_, e)| e.clone()).collect();
        let child = edit(source, &all);
        if child != source {
            out.push((cs("o0_step_spelling"), child));
        }
        let mut names: Vec<Text> = vec![];
        for (x, _) in &found {
            if !names.contains(x) {
                names.push(x.clone());
            }
        }
        if names.len() > 1 {
            for x in names.iter().take(PER_VARIABLE) {
                let some: Vec<Edit> = found.iter().filter(|(y, _)| y == x).map(|(_, e)| e.clone()).collect();
                let child = edit(source, &some);
                if child != source {
                    out.push((cs("o0_step_spelling"), child));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "o0_step_spelling.variants" => {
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
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    // m2c's draft of the big-endian word writer (440 under KMC -O0 -g; the postfix spelling is exact)
    const WRITER: &str = "void f(u32 v, u8 *p) {\n    *p = (u8) (v >> 0x18);\n    p += 1;\n    *p = (u8) (v >> 0x10);\n    p += 1;\n    *p = (u8) v;\n    p += 1;\n    *p = 0;\n}\n";

    #[test]
    fn a_for_header_condition_is_not_a_statement() {
        for src in ["void f(s32 n, u8 *t) {\n    for (; n--; *t++ = 0);\n}\n", "void f(s32 n) {\n    s32 i;\n    for (i = 0; n--; i++) {}\n}\n"] {
            assert!(run(src).is_empty(), "{src}");
        }
        assert_eq!(run("void f(s32 n) {\n    n--;\n}\n").len(), 1);
    }

    #[test]
    fn compound_steps_become_postfix() {
        let out = run(WRITER);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0], "void f(u32 v, u8 *p) {\n    *p = (u8) (v >> 0x18);\n    p++;\n    *p = (u8) (v >> 0x10);\n    p++;\n    *p = (u8) v;\n    p++;\n    *p = 0;\n}\n");
    }

    #[test]
    fn postfix_steps_become_compound_and_each_variable_alone() {
        let out = run("void f(s32 n) {\n    s32 i; s32 j;\n    i = 0; j = n;\n    i++; j--;\n    g(i, j);\n}\n");
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[0].contains("i += 1; j -= 1;"), "{}", out[0]);
        assert!(out[1].contains("i += 1; j--;"), "{}", out[1]);
        assert!(out[2].contains("i++; j -= 1;"), "{}", out[2]);
    }

    #[test]
    fn steps_inside_expressions_and_other_amounts_stay() {
        assert!(run("void f(s32 *p, s32 n) {\n    s32 i;\n    for (i = 0; i < n; i++) p[i] = n += 1;\n    n += 2;\n}\n").is_empty());
    }
}
