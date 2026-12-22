//! Rust-only repair: byte cursors stepped by K beside a loop counter, copied for an inner loop, written as `[][K]`
//! tables indexed by the counter, the declarations with them:
//!
//! ```c
//! extern char A[];                      extern char A[][3];
//! q = A;                                for (t = 0; t < 10; t++) {
//! for (; t < 10; t++) {           ->        for (j = 0; j < 3; j++) { A[t][j] = 0; }
//!     char *qq = q;                     }
//!     for (j = 0; j < 3; j++) { qq[j] = 0; }
//!     q += 3;
//! }
//! ```
//!
//! With the declarations left flat no spelling of the subscript matches: loop.c makes the cursor copies itself, after
//! the counter's zero, only from the two-dimensional form. SN GCC 2.7.2 `-O2`: 15 to 0.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 195,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "flat_cursor_rows";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn all(clean: &[char], pattern: &str, lo: usize, hi: usize) -> Vec<(usize, usize, Vec<String>)> {
    let pattern = re_m(pattern);
    finditer(&pattern, clean, lo, hi)
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), (1..m.len() / 2).map(|i| s(group(clean, m, i))).collect()))
        .collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    // The loop counted from a zero set ahead of it.
    let loops = all(clean, r"\bfor\s*\(\s*;\s*([A-Za-z_]\w*)\s*<", lo, hi);
    let Some((loop_at, _, g)) = loops.first() else { return vec![] };
    let counter = g[0].clone();
    let Some(zero) = all(clean, &format!(r"^[ \t]*{counter}\s*=\s*0\s*;[ \t]*\r?\n"), lo, *loop_at).pop() else { return vec![] };
    let mut edits: Vec<Edit> = vec![(zero.0, zero.1, vec![])];
    let head = loops[0].0;
    let semi = (head..hi).find(|&i| clean[i] == ';').map(|i| i + 1);
    let Some(semi) = semi else { return vec![] };
    edits.push((semi - 1, semi - 1, cs(&format!("{counter} = 0"))));
    let mut rows = 0;
    for (start, end, g) in all(clean, r"^[ \t]*([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*;[ \t]*\r?\n", lo, head) {
        let (cursor, symbol) = (g[0].clone(), g[1].clone());
        let declaration = all(clean, &format!(r"^extern[ \t]+(?:char|u8|s8|unsigned char)[ \t]+{symbol}[ \t]*\[[ \t]*\]"), 0, part.opening);
        let step = all(clean, &format!(r"^[ \t]*{cursor}\s*\+=\s*(0x[0-9A-Fa-f]+|\d+)\s*;[ \t]*\r?\n"), head, hi);
        let copies = all(clean, &format!(r"^[ \t]*(?:char|u8|s8)\s*\*\s*([A-Za-z_]\w*)\s*=\s*{cursor}\s*;[ \t]*\r?\n"), head, hi);
        let (Some(declaration), [step], [copy]) = (declaration.first(), step.as_slice(), copies.as_slice()) else { continue };
        // The cursor is named by its setup, its copy and its step only (and its declaration).
        let named = all(clean, &format!(r"(?<![\w.>]){cursor}\b"), lo, hi);
        let own = all(clean, &format!(r"^[ \t]*(?:char|u8|s8)\s*\*\s*{cursor}\s*;[ \t]*\r?\n"), lo, hi);
        if named.len() != 3 + own.len() {
            continue;
        }
        let row = format!("{symbol}[{counter}]");
        for hit in all(clean, &format!(r"(?<![\w.>]){}\b(?=\s*\[)", copy.2[0]), copy.1, hi) {
            edits.push((hit.0, hit.1, cs(&row)));
        }
        edits.push((declaration.1, declaration.1, cs(&format!("[{}]", step.2[0]))));
        edits.extend([(start, end, vec![]), (step.0, step.1, vec![]), (copy.0, copy.1, vec![])]);
        edits.extend(own.iter().map(|d| (d.0, d.1, vec![])));
        rows += 1;
    }
    if rows == 0 {
        return vec![];
    }
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flat_cursor_rows.variants" => {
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
    fn stepped_byte_cursors_become_rows() {
        let src = "extern char A[];\nextern char B[];\nvoid f(void) {\n    char *q;\n    char *p;\n    s32 t;\n    s32 j;\n    t = 0;\n    q = A;\n    p = B;\n    for (; t < 10; t++)\n    {\n        char *pp = p;\n        char *qq = q;\n        for (j = 0; j < 3; j++) { pp[j] = 0; qq[j] = 0; }\n        q += 3;\n        p += 3;\n    }\n}\n";
        let out = variants(&cs(src), &cs("f"));
        let txt = s(&out[0].1);
        assert!(txt.contains("extern char A[][3];\nextern char B[][3];"), "{txt}");
        assert!(txt.contains("for (t = 0; t < 10; t++)") && txt.contains("B[t][j] = 0; A[t][j] = 0;"), "{txt}");
        assert!(!txt.contains('*') && !txt.contains("t = 0;\n"), "{txt}");
    }
}
