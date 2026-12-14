//! Rust-only repair: m2c's label-headed loop whose first test it constant-folded into a flag
//! (`i = 0; t = 0 < 0x10; L: if (t != 0) { ...; i += 1; t = i < 0x10; goto L; }`), written with the
//! comparison itself at the label (`i = 0; L: if (i < 0x10) { ...; i += 1; goto L; }`).
//!
//! The target tests the counter at the label on every entry (`move $s1, $zero` ... `slti $v0, $s1, 0x10; beqz`,
//! the body ending `j` back to that test). A `goto` loop is never rotated (GCC 2.7.2 rotates a `while`/`for` at
//! expansion, in stmt.c), and at the label the counter has two reaching definitions, so cse cannot fold the first
//! test. m2c's flag instead is assigned a folded constant before the label, which cse propagates: the draft computes
//! `li $v0, 1` where the target has `slti`. Writing the comparison in the `if` is the same program because the folded
//! literal is exactly the counter's value at the entry (checked: the counter's last assignment before the flag is that
//! literal, and nothing between them mentions the counter).
//!
//! Measured on an N64 game's 24-instruction loop calling a helper on 16 words of a record (KMC GCC 2.7.2
//! `-G0 -mips3 -mgp32 -mfp32 -O2`): the saved best went 200 -> 0 with this child alone.
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "folded_loop_test_inline";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LITERAL: &str = r"-?(?:0[xX][0-9A-Fa-f]+|\d+)";

fn value(text: &str) -> Option<i64> {
    let (neg, t) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else {
        t.parse().ok()?
    };
    Some(if neg { -v } else { v })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let offset = part.opening + 1;
    let ops = r"<=|>=|==|!=|<|>";
    let head = re_m(&format!(
        r"(^[ \t]*({IDENT})[ \t]*=[ \t]*({LITERAL})[ \t]*({ops})[ \t]*({LITERAL})[ \t]*;[ \t]*\n)[ \t]*({IDENT})[ \t]*:[ \t]*\n[ \t]*if[ \t]*\([ \t]*(\2[ \t]*!=[ \t]*0)[ \t]*\)[ \t]*\{{[ \t]*\n"
    ));
    let mut out = vec![];
    for hit in finditer(&head, body, 0, body.len()) {
        let g = |i| group(body, &hit, i).iter().collect::<String>();
        let (temp, left, op, right, label) = (g(2), g(3), g(4), g(5), g(6));
        let (Some(left), Some(right_value)) = (value(&left), value(&right)) else {
            continue;
        };
        // The flag and the label have no other uses: declaration, entry, test, refresh; goto and label.
        if re(&format!(r"\b{label}\b")).find_all(body).len() != 2
            || re(&format!(r"\b{temp}\b")).find_all(body).len() != 4
        {
            continue;
        }
        let init = span(&hit, 1);
        let prefix = &body[..init.0];
        let Some(decl) = re_m(&format!(r"^[ \t]*{INTEGER}[ \t]+{temp}[ \t]*;[ \t]*\n")).search(prefix, 0)
        else {
            continue;
        };
        let decl = span(&decl, 0);
        if prefix[..decl.0].iter().any(|c| matches!(c, '{' | '}')) {
            continue;
        }
        // The refresh: the last statement before the backedge, comparing a plain variable to the same bound.
        let after = span(&hit, 0).1;
        let refresh_re = re_m(&format!(
            r"(^[ \t]*{temp}[ \t]*=[ \t]*({IDENT})[ \t]*({ops})[ \t]*({LITERAL})[ \t]*;[ \t]*\n)[ \t]*goto[ \t]+{label}[ \t]*;"
        ));
        let Some(refresh) = refresh_re.search(&body[after..], 0) else {
            continue;
        };
        let rg = |i| group(&body[after..], &refresh, i).iter().collect::<String>();
        let (counter, rop, rbound) = (rg(2), rg(3), rg(4));
        if rop != op || value(&rbound) != Some(right_value) {
            continue;
        }
        // The folded left operand is the counter's value at entry: its last mention before the flag is `counter = left;`.
        let mentions = re(&format!(r"\b{counter}\b")).find_all(prefix);
        let Some(last) = mentions.last() else {
            continue;
        };
        let from_last: String = prefix[span(last, 0).0..].iter().collect();
        let assign = regex_like_assign(&from_last, &counter);
        if assign != Some(left) {
            continue;
        }
        let refresh_span = span(&refresh, 1);
        let test = span(&hit, 7);
        let comparison: Vec<char> = format!("{counter} {op} {right}").chars().collect();
        let child = edit(
            source,
            &[
                (offset + decl.0, offset + decl.1, vec![]),
                (offset + init.0, offset + init.1, vec![]),
                (offset + test.0, offset + test.1, comparison),
                (
                    offset + after + refresh_span.0,
                    offset + after + refresh_span.1,
                    vec![],
                ),
            ],
        );
        out.push((cs(FAMILY), child));
    }
    out
}

/// `counter = LITERAL;` followed by straight-line code up to the flag: the literal's value.
fn regex_like_assign(text: &str, counter: &str) -> Option<i64> {
    let rest = text.strip_prefix(counter)?.trim_start();
    let rest = rest.strip_prefix('=')?;
    if rest.starts_with('=') {
        return None;
    }
    let (lit, tail) = rest.split_once(';')?;
    // Straight-line code up to the flag: no block opens or closes, no label or jump enters between.
    if tail.contains(['{', '}', ':']) || tail.contains("goto") {
        return None;
    }
    value(lit.trim())
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "folded_loop_test_inline.variants" => Some(list(
            &variants(&text(args[0]), &text(args[1])),
            |(family, child)| tuple(&[s(family), s(child)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(void *arg0) {\n    s32 temp_a0;\n    s32 var_s1;\n    s32 var_v0;\n    void *var_s0;\n\n    var_s1 = 0;\n    var_s0 = arg0;\n    var_v0 = 0 < 0x10;\nloop_1:\n    if (var_v0 != 0) {\n        temp_a0 = M2C_FIELD(var_s0, s32 *, 0x140);\n        var_s0 += 4;\n        var_s1 += 1;\n        g(temp_a0);\n        var_v0 = var_s1 < 0x10;\n        goto loop_1;\n    }\n}\n";

    #[test]
    fn writes_the_comparison_at_the_label() {
        let expected = SOURCE
            .replace("    s32 var_v0;\n", "")
            .replace("    var_v0 = 0 < 0x10;\n", "")
            .replace("        var_v0 = var_s1 < 0x10;\n", "")
            .replace("var_v0 != 0", "var_s1 < 0x10");
        assert_eq!(
            variants(&cs(SOURCE), &cs("f")),
            vec![(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn refuses_unfaithful_or_shared_shapes() {
        for (before, after) in [
            ("var_s1 = 0;", "var_s1 = 1;"),
            ("var_s0 = arg0;", "var_s0 = arg0 + var_s1;"),
            ("var_v0 = var_s1 < 0x10;", "var_v0 = var_s1 < 0x11;"),
            ("var_v0 = var_s1 < 0x10;", "var_v0 = var_s1 <= 0x10;"),
            ("g(temp_a0);", "g(temp_a0);\n        if (var_v0) goto loop_1;"),
            ("g(temp_a0);", "g(var_v0);"),
            ("    var_s0 = arg0;\n", "    if (arg0) {\n        var_s1 = 0;\n    }\n"),
        ] {
            assert!(
                variants(&cs(&SOURCE.replace(before, after)), &cs("f")).is_empty(),
                "{after}"
            );
        }
    }
}
