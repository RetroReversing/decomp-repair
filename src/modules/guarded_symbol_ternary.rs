//! A pointer local given one symbol's address and overwritten with another's under a side-effect-free test,
//! `V = A; if (C) { V = B; }`, written as the conditional expression `V = (C) ? B : A;`.
//!
//! Why: `guarded_constant_ternary` does this for numeric literals only. A table picked by a flag (`tbl = D_80127980;
//! if (far) { tbl = D_80127990; }`, `&sym` or a raw-address macro) compiles to the same instructions either way in
//! KMC GCC 2.7.2 -O2, but under `-g` the `if` statement leaves a line note between the previous block's last insn and
//! the join label, where the `?:` has none; GAS flushes a pending coprocessor-move hazard `nop` at that note, so the
//! earlier `if (!flag) { ... (s32) (d / K); }` block's skip branch lands one instruction late (one branch-target row,
//! 1510 -> 0 on an 873-instruction actor-pair handler, an N64 game). The rewrite is exact: the arms are plain
//! identifiers (optionally `&ident`), the test assigns nothing, calls nothing and does not read `V`, so evaluating
//! the test before reading `A` changes nothing.
use super::q_util::*;
use super::{cs, rx, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_symbol_ternary",
    families: &["guarded_symbol_ternary"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guarded_symbol_ternary";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
/// A symbol's address: an identifier, or `&identifier`, never a literal (that is guarded_constant_ternary's).
const ARM: &str = r"(?:&\s*)?[A-Za-z_]\w*";

fn condition_end(text: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    for j in start..text.len() {
        if text[j] == '(' {
            depth += 1;
        } else if text[j] == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(j + 1);
            }
        }
    }
    None
}

fn arm_name(arm: &[char]) -> String {
    arm.iter().filter(|c| **c != '&' && !c.is_whitespace()).collect()
}

fn sites(source: &[char], name: &[char]) -> Vec<(usize, usize, Text)> {
    let Some(sp) = super::csource::find(source, name) else { return vec![] };
    let clean = super::csource::blank(source);
    let n: String = super::escape(name).iter().collect();
    let head = rx(&[&cs(&format!(r"\b{n}\s*\([^{{}};]*\)\s*\{{"))], 0);
    let Some(h) = head.search(&clean[sp.0..sp.1.min(clean.len())], 0) else { return vec![] };
    let span = (sp.0 + h[1].unwrap() - 1, sp.1);
    let hre = rx(&[&cs(&format!(r"(?m)^(?P<indent>[ \t]*)(?P<var>{IDENT})\s*=\s*(?P<a>{ARM})\s*;[ \t]*\n[ \t]*if\s*(?=\()"))], 0);
    let (ii, vi, ai) = (gi(&hre, "indent"), gi(&hre, "var"), gi(&hre, "a"));
    let mut out = vec![];
    for hit in finditer(&hre, &clean, span.0, span.1) {
        let var = grp(&clean, &hit, vi).unwrap();
        let vs: String = var.iter().collect();
        let a = strip(grp(&clean, &hit, ai).unwrap());
        if arm_name(a) == vs {
            continue;
        }
        let Some(cend) = condition_end(&clean, hit[1].unwrap()) else { continue };
        let cond = strip(sl(source, hit[1].unwrap() + 1, cend - 1));
        // The test runs before the default is read in the rewrite: it must not write anything, call anything or
        // read the variable it picks for.
        if rx(&[&cs(r"\+\+|--|[^=!<>]=(?!=)|[\w)\]]\s*\(")], 0).search(cond, 0).is_some()
            || rx(&[&cs(&format!(r"(?<![\w.>]){vs}\b"))], 0).search(cond, 0).is_some()
        {
            continue;
        }
        let body = rx(&[&cs(&format!(r"\s*(?:\{{\s*{vs}\s*=\s*(?P<b1>{ARM})\s*;\s*\}}|{vs}\s*=\s*(?P<b2>{ARM})\s*;)[ \t]*\n?"))], 0);
        let Some(m) = body.match_at(&clean, cend) else { continue };
        let (b1, b2) = (gi(&body, "b1"), gi(&body, "b2"));
        let mend = m[1].unwrap();
        if rx(&[&cs(r"\s*else\b")], 0).match_at(&clean[mend..], 0).is_some() {
            continue;
        }
        let b = strip(grp(&clean, &m, b1).or_else(|| grp(&clean, &m, b2)).unwrap());
        if arm_name(b) == vs {
            continue;
        }
        let t = cat(&[grp(&clean, &hit, ii).unwrap(), var, &cs(" = ("), cond, &cs(") ? "), b, &cs(" : "), a, &cs(";\n")]);
        out.push((hit[0].unwrap(), mend, t));
    }
    out
}

/// `variants(source, name)`: every site at once first (when there are several), then each site alone.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let st = sites(source, name);
    let mut out = vec![];
    if st.len() > 1 {
        let mut all: Vec<&(usize, usize, Text)> = st.iter().collect();
        all.sort();
        all.reverse();
        let mut child = source.to_vec();
        for (a, b, t) in all {
            child = splice_py(&child, *a, *b, t);
        }
        out.push((cs(FAMILY), child));
    }
    for (a, b, t) in &st {
        out.push((cs(FAMILY), splice_py(source, *a, *b, t)));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_symbol_ternary.variants" => {
            if a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern int D_80127980[];
extern int D_80127990[];
int pick(int);
void f(unsigned char far0, unsigned char far1, int d0, int d1) {
    int *tbl0;
    int *tbl1;

    tbl0 = D_80127980;
    if (far1) {
        tbl0 = D_80127990;
    }
    tbl1 = D_80127980;
    if (far0 != 0) tbl1 = D_80127990;
    pick(tbl0[d0] + tbl1[d1]);
}
";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn writes_the_symbol_pick_as_a_conditional() {
        let got = children(SRC);
        assert_eq!(got.len(), 3, "{got:?}");
        assert!(got[0].contains("    tbl0 = (far1) ? D_80127990 : D_80127980;\n    tbl1 = (far0 != 0) ? D_80127990 : D_80127980;\n"), "{}", got[0]);
        assert!(got[1].contains("    tbl0 = (far1) ? D_80127990 : D_80127980;\n"), "{}", got[1]);
        assert!(got[1].contains("if (far0 != 0) tbl1 = D_80127990;"), "{}", got[1]);
    }

    #[test]
    fn takes_an_address_of_operator() {
        let src = SRC.replace("    tbl1 = D_80127980;\n", "    tbl1 = &D_80127980;\n");
        let got = children(&src);
        assert!(got.iter().any(|c| c.contains("    tbl1 = (far0 != 0) ? D_80127990 : &D_80127980;\n")), "{got:?}");
    }

    #[test]
    fn leaves_literals_to_guarded_constant_ternary() {
        let src = "void f(int c) {\n    int v;\n\n    v = 3;\n    if (c) {\n        v = 6;\n    }\n    g(v);\n}\n";
        assert!(children(src).is_empty());
    }

    #[test]
    fn leaves_a_test_that_calls_or_writes() {
        let src = SRC.replace("if (far1) {", "if (pick(far1)) {").replace("if (far0 != 0)", "if ((far0 = 1))");
        assert!(children(&src).is_empty(), "{:?}", children(&src));
    }

    #[test]
    fn leaves_an_if_with_an_else() {
        let src = SRC.replace("        tbl0 = D_80127990;\n    }\n", "        tbl0 = D_80127990;\n    } else {\n        d0 = 0;\n    }\n");
        assert!(!children(&src).iter().any(|c| c.contains("tbl0 = (far1)")));
    }

    #[test]
    fn leaves_a_test_that_reads_the_variable() {
        let src = SRC.replace("if (far1) {", "if (tbl0 == 0) {");
        assert!(!children(&src).iter().any(|c| c.contains("tbl0 = (")));
    }
}
