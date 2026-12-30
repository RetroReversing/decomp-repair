//! Rust-only repair: flip zero-equality branches (`beqz`/`bnez`) <-> signed-zero branches (`blez`/`bgtz`).
//!
//! When target assembly uses `blez` where candidate emits `beqz` (or `bgtz` vs `bnez`),
//! flipping `if (x != 0)` <-> `if (x > 0)` (or `if (x == 0)` <-> `if (x <= 0)`) aligns the branch opcode.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "signed_zero_compare_flip",
    families: &["signed_zero_compare_flip"],
    needs: &["source", "name", "asm"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "signed_zero_compare_flip";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    // `x > 0` and `x != 0` differ for a negative `x`, so the listing has to show which: it has more sign branches than
    // the source has tests that make one, or fewer.
    // `slt x, $zero, v` and `slti x, v, 1` are the same tests kept as a value
    let branches = re(r"\b(?:blez|bgtz)l?\b|\bslt\s+\$\w+,\s*\$zero,|\bslti\s+\$\w+,\s*\$\w+,\s*(?:0x)?1\b").find_all(asm).len();
    let tests = re(r"(?<![<>-])>\s*0U?(?![\w.])|<=\s*0U?(?![\w.])").find_all(part.body()).len();
    let want_signed = branches > tests;
    let want_eq = !asm.is_empty() && branches < tests;

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    if want_signed {
        let eq_re = re(&format!(r"if\s*\(\s*({IDENT})\s*(!=|==)\s*0U?\s*\)"));
        for m in finditer(&eq_re, clean, part.opening, part.end) {
            let op = to_string(group(clean, &m, 2));
            let (os, oe) = (m[4].unwrap(), m[5].unwrap());
            let repl = if op == "!=" { ">" } else { "<=" };
            push(edit(source, &[(os, oe, cs(repl))]));
        }
    }

    if want_eq {
        let sgn_re = re(&format!(r"if\s*\(\s*({IDENT})\s*(>|<=)\s*0U?\s*\)"));
        for m in finditer(&sgn_re, clean, part.opening, part.end) {
            let op = to_string(group(clean, &m, 2));
            let (os, oe) = (m[4].unwrap(), m[5].unwrap());
            let repl = if op == ">" { "!=" } else { "==" };
            push(edit(source, &[(os, oe, cs(repl))]));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "signed_zero_compare_flip.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flips_ne_zero_to_gt_zero_for_blez() {
        let src = cs("void func(s32 n) {\n    if (n != 0) {\n        bar();\n    }\n}\n");
        let asm = cs("blez $v0, 0xec\n");
        let res = variants(&src, &cs("func"), &asm);
        assert!(res.iter().any(|(_, t)| to_string(t).contains("if (n > 0)")));
        assert!(variants(&src, &cs("func"), &cs("beqz $v0, 0xec\n")).is_empty());
        let signed = cs("void func(s32 n) {\n    if (n > 0) {\n        bar();\n    }\n}\n");
        assert!(variants(&signed, &cs("func"), &asm).is_empty());
        assert!(!variants(&signed, &cs("func"), &cs("bnez $v0, 0xec\n")).is_empty());
        assert!(variants(&signed, &cs("func"), &[]).is_empty());
    }
}
