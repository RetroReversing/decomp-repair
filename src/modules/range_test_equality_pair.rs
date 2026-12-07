//! Rust-only repair: an unsigned two-value range test written as the two equalities GCC folded into it.
//!
//! ```text
//! v = *(u8 *)&G;                        v = *(u8 *)&G;
//! D = 0;                         ->     D = 0;
//! if ((u32)(v - 3) < 2U) {              if (*(u8 *)&G == 3 || *(u8 *)&G == 4) {
//! ```
//!
//! GCC 2.7.2 turns `x == K || x == K + 1` into the range test `(unsigned)(x - K) < 2` itself (fold-const's
//! `merge_ranges`), so m2c only ever shows the range test. The two spellings are not the same RTL before that: the
//! equalities read their operand anew, so when the operand is a memory read, the test loads it again after an
//! intervening store (a byte store may alias it), and a second test of the same value in the guarded block is a
//! third load that CSE cannot merge with the folded one. The game had exactly that (`lbu s6; sb; lbu v0; addiu -3;
//! sltiu 2; ...; lbu v1`), which no spelling of the range test gave. Children: the equalities on the tested
//! expression, and, when that expression is a local last set from a plain global read (`v = *(T *)&G;` or `v = G;`,
//! with no call between), the equalities on that read.
//! One SN64 GCC 2.7.2 -O1 menu routine: 170 -> 65 with this step (no other family's child had the shape).
use super::cs;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "range_test_equality_pair",
    families: &["range_test_equality_pair"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "range_test_equality_pair";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn number(text: &str) -> Option<i64> {
    let t = text.trim().trim_end_matches(['U', 'u']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    // `(u32)(X - K) < 2U` or `<= 1U`, X an identifier.
    let pat = re(&format!(
        r"\(\s*(?:u32|unsigned(?:\s+int)?)\s*\)\s*\(\s*({IDENT})\s*-\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*(<\s*2|<=\s*1)[Uu]?\b"
    ));
    for m in finditer(&pat, clean, part.opening + 1, part.end) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let x = st(group(clean, &m, 1));
        let Some(k) = number(&st(group(clean, &m, 2))) else { continue };
        let mut operands = vec![x.clone()];
        // The local's last assignment before the test, when it is a plain global read.
        let read = re(&format!(
            r"\b{x}\s*=\s*(\*\s*\(\s*\w+\s*\*\s*\)\s*&\s*{IDENT}|{IDENT})\s*;"
        ));
        let mut last = None;
        for r in finditer(&read, clean, part.opening + 1, start) {
            last = Some(r);
        }
        if let Some(r) = last {
            let between = st(&clean[r[1].unwrap()..start]);
            let operand = st(&source[r[2].unwrap()..r[3].unwrap()]);
            let bc = cs(&between);
            let call = finditer(&re(&format!(r"\b({IDENT})\s*\(")), &bc, 0, bc.len()).into_iter().any(|c| {
                !matches!(st(group(&bc, &c, 1)).as_str(), "if" | "while" | "for" | "switch" | "return" | "sizeof")
            });
            if !call {
                if operand != x {
                    operands.push(operand);
                }
            }
        }
        for operand in operands {
            let repl = format!("{operand} == {k} || {operand} == {}", k + 1);
            // Inside an `if (...)` that holds only this test, the `||` needs no parentheses; elsewhere it gets them.
            let alone = {
                let before = clean[..start].iter().rposition(|c| !c.is_whitespace());
                let after = clean[end..].iter().position(|c| !c.is_whitespace()).map(|p| end + p);
                matches!(before.map(|p| clean[p]), Some('(')) && matches!(after.map(|p| clean[p]), Some(')'))
            };
            let repl = if alone { repl } else { format!("({repl})") };
            let cand = edit(source, &[(start, end, cs(&repl))]);
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "range_test_equality_pair.variants" => {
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
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn equalities_on_the_local_and_on_its_global_read() {
        let out = run("void f(void) {\n    s32 v;\n    v = *(u8 *)&gState;\n    D = 0;\n    if ((u32)(v - 3) < 2U) {\n        g(v);\n    }\n}\n");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("if (v == 3 || v == 4) {"), "{}", out[0]);
        assert!(out[1].contains("if (*(u8 *)&gState == 3 || *(u8 *)&gState == 4) {"), "{}", out[1]);
    }

    #[test]
    fn parenthesised_inside_a_larger_condition() {
        let out = run("void f(s32 v) {\n    if (a && (u32)(v - 0x10) <= 1U) {\n        g();\n    }\n}\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("a && (v == 16 || v == 17)"), "{}", out[0]);
    }

    #[test]
    fn no_global_child_after_a_call() {
        let out = run("void f(void) {\n    s32 v = gState;\n    v = gState;\n    h();\n    if ((u32)(v - 3) < 2U) {\n        g();\n    }\n}\n");
        assert_eq!(out.len(), 1);
    }
}
