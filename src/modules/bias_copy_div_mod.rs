//! Rust-only repair: m2c's sign-bias copy of a signed division by a power of two, with the remainder written as the
//! dividend minus the shifted quotient, back as `x / P` and `x % P` at their uses.
//!
//! agbcc expands `p[3] = x % 256; p[4] = x / 256;` as a biased copy (`adds r0, r1, #0; cmp r1, #0; bge; adds r0,
//! #0xFF; asrs r2, r0, #8; lsls r0, r2, #8; subs r0, r1, r0`), and m2c drafts that as
//!
//! ```c
//! v = x;
//! if (x < 0) {
//!     v += 0xFF;
//! }
//! q = v >> 8;
//! v = x - (q << 8);
//! ```
//!
//! `signed_division` reads this shape's quotient (`q = v / 0x100`, the copy kept) but never the remainder, and no
//! family writes `x - (q << 8)` as `x % 0x100`. A 16-instruction setter of a GBA game (`old_agbcc -mthumb-interwork
//! -O2`) stayed at 35 (seven register rows: the copy and the dividend each other's register) through 3,485 automatic
//! trials; the quotient and remainder as locals (`q = x / 0x100; v = x % 0x100;`) score 135, and both written at
//! their uses (`(s8) (x % 0x100)`, `(s8) (x / 0x100)`) are exact: the division expanded from the expression keeps the
//! dividend in its own register and biases a fresh copy, as the target does.
//!
//! Offered when the copy's biased value is never read after the shift (its next mention assigns it), and neither the
//! dividend nor the quotient is assigned after the block. Children, best first: both inlined at their uses (the
//! remainder's local inlined when it is assigned once from here on), the quotient inlined and the remainder kept in
//! its local, and both kept as locals. The reading of the compiler is a hypothesis; the judge decides.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "bias_copy_div_mod",
    families: &["bias_copy_div_mod"],
    needs: &["source", "name"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "bias_copy_div_mod";
const LIMIT: usize = 6;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn literal(k: &[char]) -> Option<i128> {
    let mut t = k.to_vec();
    while matches!(t.last(), Some('u' | 'U' | 'l' | 'L')) {
        t.pop();
    }
    if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(&t[2..], 16);
    }
    py_int(&t, 10)
}

/// A word that is not a member name: `(?<![\w.>])name\b`.
fn word(name: &str) -> String {
    format!(r"(?<![\w.>]){name}\b")
}

/// `name` is written (assigned, stepped or address-taken) somewhere in `text[from..to]`.
fn written(text: &[char], name: &str, from: usize, to: usize) -> bool {
    let w = word(name);
    let store = re(&format!(r"{w}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|{w}\s*(?:\+\+|--)|(?:\+\+|--)\s*{name}\b|(?&)\s*{name}\b"));
    !finditer(&store, text, from, to).is_empty()
}

/// The `(start, end)` of each read of `name` in `text[from..to]`.
fn reads(text: &[char], name: &str, from: usize, to: usize) -> Vec<(usize, usize)> {
    finditer(&re(&word(name)), text, from, to).iter().map(|m| span(m, 0)).collect()
}

/// The declaration line `T name;` of a local nothing else names any more, for removal.
fn unused_declaration(text: &[char], name: &str, opening: usize, end: usize) -> Option<(usize, usize)> {
    if reads(text, name, opening, end).len() != 1 {
        return None;
    }
    let line = re_m(&format!(r"^[ \t]*(?:(?:signed|unsigned|const)\s+)*{IDENT}\s+{name}\s*;[ \t]*\n"));
    finditer(&line, text, opening, end).first().map(|m| span(m, 0))
}

/// Inline `local = value;` (the statement at `stmt`) at every later read of `local`, dropping the statement and,
/// when nothing names the local any more, its declaration. `None` when the local is written again afterwards.
fn inline_local(source: &[char], name: &[char], stmt: (usize, usize), local: &str, value: &str) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    if written(clean, local, stmt.1, part.end) {
        return None;
    }
    let mut edits = vec![(stmt.0, stmt.1, vec![])];
    for (a, b) in reads(clean, local, stmt.1, part.end) {
        edits.push((a, b, cs(value)));
    }
    let text = edit(source, &edits);
    let part = view(&text, name)?;
    match unused_declaration(&part.clean, local, part.opening, part.end) {
        Some((a, b)) => Some(edit(&text, &[(a, b, vec![])])),
        None => Some(text),
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    // groups: 1 indent, 2 copy, 3 dividend, 4/5 bias, 6 quotient, 7 shift
    let block = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*({IDENT})\s*;[ \t]*\n[ \t]*if\s*\(\s*(?:\3|\2)\s*<\s*0\s*\)\s*\{{\s*\n[ \t]*\2\s*(?:\+=\s*({NUMBER})|=\s*(?:\3|\2)\s*\+\s*({NUMBER}))\s*;\s*\n[ \t]*\}}[ \t]*\n[ \t]*({IDENT})\s*=\s*\2\s*>>\s*({NUMBER})\s*;[ \t]*\n"
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&block, clean, part.opening, part.end) {
        let (copy, x, q) = (s(group(clean, &hit, 2)), s(group(clean, &hit, 3)), s(group(clean, &hit, 6)));
        if copy == x || q == x || q == copy {
            continue;
        }
        let bias = if hit[8].is_some() { group(clean, &hit, 4) } else { group(clean, &hit, 5) };
        let (Some(m), Some(n)) = (literal(bias), literal(group(clean, &hit, 7))) else { continue };
        if !(1..=30).contains(&n) || m != (1i128 << n) - 1 {
            continue;
        }
        let (start, end) = span(&hit, 0);
        if written(clean, &x, end, part.end) || written(clean, &q, end, part.end) {
            continue;
        }
        // The biased copy must be dead after the shift: its next mention assigns it.
        if let Some(&(a, _)) = reads(clean, &copy, end, part.end).first() {
            let assign = re(&format!(r"{}\s*=(?!=)", word(&copy)));
            if assign.match_at(clean, a).is_none() {
                continue;
            }
        }
        let power = format!("0x{:X}", 1i128 << n);
        let remainder = re(&format!(
            r"{x}\s*-\s*(?:\(\s*{q}\s*<<\s*{n0}\s*\)|\(\s*{q}\s*\*\s*(?:{power}|{p})\s*\)|{q}\s*\*\s*(?:{power}|{p})\b)",
            x = word(&x),
            q = word(&q),
            n0 = s(group(clean, &hit, 7)),
            p = 1i128 << n,
        ));
        let indent = s(group(clean, &hit, 1));
        let mut edits = vec![(start, end, cs(&format!("{indent}{q} = {x} / {power};\n")))];
        for r in finditer(&remainder, clean, end, part.end) {
            let (a, b) = span(&r, 0);
            // Only where the difference is a whole operand: nothing binding tighter, and no `-` before it.
            let before = clean[..a].iter().rev().find(|c| !c.is_whitespace()).copied().unwrap_or(' ');
            let after = clean[b..].iter().find(|c| !c.is_whitespace()).copied().unwrap_or(' ');
            let returned = clean[..a].iter().collect::<String>().trim_end().ends_with("return");
            if !(returned || "(=,+?:[".contains(before)) || !");,+-?:]".contains(after) {
                continue;
            }
            let bare = before == '(' && after == ')';
            edits.push((a, b, cs(&if bare { format!("{x} % {power}") } else { format!("({x} % {power})") })));
        }
        if edits.len() < 2 {
            continue;
        }
        let mut locals = edit(source, &edits);
        if let Some(lp) = view(&locals, name) {
            if let Some((a, b)) = unused_declaration(&lp.clean, &copy, lp.opening, lp.end) {
                locals = edit(&locals, &[(a, b, vec![])]);
            }
        }
        let Some(lp) = view(&locals, name) else { continue };
        let quotient_line = re_m(&format!(r"^[ \t]*{q} = {x} / {power};\n"));
        let Some(qhit) = finditer(&quotient_line, &lp.clean, lp.opening, lp.end).first().cloned() else { continue };
        let mut children = vec![];
        if let Some(q_inline) = inline_local(&locals, name, span(&qhit, 0), &q, &format!("({x} / {power})")) {
            // The remainder's local, when the whole right-hand side is the remainder.
            let rp = view(&q_inline, name);
            let rem_line = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*\({x} % {power}\);[ \t]*\n"));
            let both = rp.and_then(|rp| {
                let h = finditer(&rem_line, &rp.clean, rp.opening, rp.end).first().cloned()?;
                let local = s(group(&rp.clean, &h, 1));
                if local == x {
                    return None;
                }
                inline_local(&q_inline, name, span(&h, 0), &local, &format!("({x} % {power})"))
            });
            if let Some(both) = both {
                children.push(both);
            }
            children.push(q_inline);
        }
        children.push(locals);
        for text in children {
            let child = (cs(FAMILY), text);
            if !out.contains(&child) && child.1 != source {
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
        "bias_copy_div_mod.variants" => {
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

    const DRAFT: &str = "void f(void *arg0, s32 arg1, s32 arg2) {\n    s32 temp_r2;\n    s32 var_r0;\n\n    var_r0 = arg1;\n    if (arg1 < 0) {\n        var_r0 += 0xFF;\n    }\n    temp_r2 = var_r0 >> 8;\n    var_r0 = arg1 - (temp_r2 << 8);\n    M2C_FIELD(arg0, s8 *, 3) = (s8) var_r0;\n    M2C_FIELD(arg0, s8 *, 4) = (s8) temp_r2;\n    M2C_FIELD(arg0, s32 *, 0x24) = arg2;\n}\n";

    #[test]
    fn writes_quotient_and_remainder_at_their_uses() {
        let children = run(DRAFT);
        assert_eq!(
            children[0],
            "void f(void *arg0, s32 arg1, s32 arg2) {\n\n    M2C_FIELD(arg0, s8 *, 3) = (s8) (arg1 % 0x100);\n    M2C_FIELD(arg0, s8 *, 4) = (s8) (arg1 / 0x100);\n    M2C_FIELD(arg0, s32 *, 0x24) = arg2;\n}\n"
        );
        assert_eq!(
            children[1],
            "void f(void *arg0, s32 arg1, s32 arg2) {\n    s32 var_r0;\n\n    var_r0 = (arg1 % 0x100);\n    M2C_FIELD(arg0, s8 *, 3) = (s8) var_r0;\n    M2C_FIELD(arg0, s8 *, 4) = (s8) (arg1 / 0x100);\n    M2C_FIELD(arg0, s32 *, 0x24) = arg2;\n}\n"
        );
        assert_eq!(
            children[2],
            "void f(void *arg0, s32 arg1, s32 arg2) {\n    s32 temp_r2;\n    s32 var_r0;\n\n    temp_r2 = arg1 / 0x100;\n    var_r0 = (arg1 % 0x100);\n    M2C_FIELD(arg0, s8 *, 3) = (s8) var_r0;\n    M2C_FIELD(arg0, s8 *, 4) = (s8) temp_r2;\n    M2C_FIELD(arg0, s32 *, 0x24) = arg2;\n}\n"
        );
        assert_eq!(children.len(), 3);
    }

    #[test]
    fn the_drafts_remainder_written_in_the_store() {
        let src = "void f(void *arg0, s32 arg1, s32 arg2) {\n    s32 temp_r2;\n    s32 var_r0;\n\n    var_r0 = arg1;\n    if (arg1 < 0) {\n        var_r0 += 0xFF;\n    }\n    temp_r2 = var_r0 >> 8;\n    M2C_FIELD(arg0, s8 *, 3) = (s8) (arg1 - (temp_r2 << 8));\n    M2C_FIELD(arg0, s8 *, 4) = (s8) temp_r2;\n    M2C_FIELD(arg0, s32 *, 0x24) = arg2;\n}\n";
        let children = run(src);
        assert_eq!(
            children[0],
            "void f(void *arg0, s32 arg1, s32 arg2) {\n\n    M2C_FIELD(arg0, s8 *, 3) = (s8) (arg1 % 0x100);\n    M2C_FIELD(arg0, s8 *, 4) = (s8) (arg1 / 0x100);\n    M2C_FIELD(arg0, s32 *, 0x24) = arg2;\n}\n"
        );
        assert_eq!(children.len(), 2);
    }

    #[test]
    fn takes_the_bias_written_as_a_sum_and_a_product_remainder() {
        let src = "s32 f(s32 x) {\n    s32 v;\n    s32 q;\n    v = x;\n    if (v < 0) {\n        v = x + 3;\n    }\n    q = v >> 2;\n    return q + (x - q * 4);\n}\n";
        assert_eq!(run(src)[0], "s32 f(s32 x) {\n    return (x / 0x4) + (x % 0x4);\n}\n");
    }

    #[test]
    fn leaves_a_wrong_bias_a_live_copy_and_a_reassigned_dividend() {
        let wrong = DRAFT.replace("0xFF", "0x7F");
        assert!(run(&wrong).is_empty());
        let live = DRAFT.replace("var_r0 = arg1 - (temp_r2 << 8);", "g = var_r0;\n    var_r0 = arg1 - (temp_r2 << 8);");
        assert!(run(&live).is_empty());
        let reassigned = DRAFT.replace("M2C_FIELD(arg0, s32 *, 0x24) = arg2;", "arg1 = 0;");
        assert!(run(&reassigned).is_empty());
        let no_remainder = DRAFT.replace("var_r0 = arg1 - (temp_r2 << 8);", "var_r0 = 0;");
        assert!(run(&no_remainder).is_empty());
    }
}
