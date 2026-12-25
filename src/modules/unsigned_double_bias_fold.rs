//! unsigned_double_bias_fold.py: m2c's `(f64) temp; if (temp < 0) var += bias;` written back as `(f64) (u32) temp;`.
//! The test may be the first statement of a block opened between the two (`d = (f64) g; { if (g < 0) {`, `do {`: a
//! search's fence): the opener is kept after the folded statement (KMC GCC 2.7.2, an N64 function, no child before).
use super::q_util::*;
use super::{cs, rx};
use crate::pyre::Regex;

const FAMILY: &str = "unsigned_double_bias_fold";
const LIMIT: usize = 8;

fn is_bias(clean: &[char], bias: &[char], asm: &[char]) -> bool {
    if bias[0].is_ascii_digit() {
        return true;
    }
    let ldc = rx(&[&cs(r"\bldc1\s+\$\w+\s*,\s*%lo\(\s*([A-Za-z_]\w*)\s*\)")], 0);
    let loaded: Vec<Text> = ldc.find_all(asm).iter().map(|m| grp(asm, m, 1).unwrap().to_vec()).collect();
    if loaded.iter().any(|l| l == bias) {
        return true;
    }
    let b: String = bias.iter().collect();
    let assign = rx(&[&cs(&format!(r"(?<![\w.>]){b}\s*=(?!=)\s*([^;]+);"))], 0);
    let values: Vec<Text> = assign.find_all(clean).iter().map(|m| grp(clean, m, 1).unwrap().to_vec()).collect();
    !values.is_empty() && values.iter().all(|v| {
        let a = v.iter().position(|&c| !crate::scan::py_isspace(c)).unwrap_or(v.len());
        let e = v.iter().rposition(|&c| !crate::scan::py_isspace(c)).map_or(a, |p| p + 1);
        loaded.iter().any(|l| l[..] == v[a..e])
    })
}

fn expansion() -> Regex {
    rx(&[&cs(
        r"(?<![\w.>])(?P<dst>[A-Za-z_]\w*)\s*=\s*\(\s*(?:f64|double)\s*\)\s*(?P<src>[A-Za-z_]\w*(?:\.\w+)?)\s*;\s*(?P<open>(?:do\s*)?\{\s*)?if\s*\(\s*(?:\(\s*(?:s32|int)\s*\)\s*)?(?P=src)\s*<\s*0\s*\)\s*(?P<brace>\{\s*)?(?P=dst)\s*\+=\s*(?P<bias>4294967296(?:\.0*)?|0x1p32|[A-Za-z_]\w*)\s*;(?(brace)\s*\})",
    )], 0)
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = super::csource::find(source, name) else { return vec![] };
    let clean = super::csource::blank(source);
    let re = expansion();
    let (di, si, bi, oi) = (gi(&re, "dst"), gi(&re, "src"), gi(&re, "bias"), gi(&re, "open"));
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for h in finditer(&re, &clean, span.0, span.1) {
        if is_bias(&clean, grp(&clean, &h, bi).unwrap(), asm) {
            let mut t = cat(&[&cs(""), grp(&clean, &h, di).unwrap(), &cs(" = (f64) (u32) "), grp(&clean, &h, si).unwrap(), &cs(";")]);
            // a block opened before the test stays open: its closing brace is further down
            if let Some(open) = grp(&clean, &h, oi) {
                let opener: String = open.iter().collect();
                t.extend(cs(&format!(" {}", opener.trim_end())));
            }
            edits.push((h[0].unwrap(), h[1].unwrap(), t));
        }
    }
    let mut groups: Vec<Vec<&(usize, usize, Text)>> = vec![];
    if edits.len() > 1 {
        groups.push(edits.iter().collect());
    }
    for e in &edits {
        groups.push(vec![e]);
    }
    let mut out = vec![];
    for g in groups.into_iter().take(LIMIT) {
        let mut g = g;
        g.sort();
        g.reverse();
        let mut child = source.to_vec();
        for (a, b, t) in g {
            child = splice(&child, *a, *b, t);
        }
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_double_bias_fold.variants" => {
            if a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            let r = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn folds_the_bias_test() {
        let out = children("void f(void) {\n    f64 d;\n    d = (f64) g;\n    if (g < 0) {\n        d += 4294967296.0;\n    }\n    use(d);\n}\n");
        assert_eq!(out, vec!["void f(void) {\n    f64 d;\n    d = (f64) (u32) g;\n    use(d);\n}\n"]);
    }

    #[test]
    fn keeps_a_block_opened_before_the_bias_test() {
        let out = children("void f(void) {\n    f64 d;\n    d = (f64) g;\n    { if (g < 0) {\n        d += 4294967296.0;\n    }\n    use(d); }\n}\n");
        assert_eq!(out, vec!["void f(void) {\n    f64 d;\n    d = (f64) (u32) g; {\n    use(d); }\n}\n"]);
        let out = children("void f(void) {\n    f64 d;\n    d = (f64) g;\n    do {\n        if (g < 0) {\n            d += 4294967296.0;\n        }\n        use(d);\n    } while (0);\n}\n");
        assert_eq!(out, vec!["void f(void) {\n    f64 d;\n    d = (f64) (u32) g; do {\n        use(d);\n    } while (0);\n}\n"]);
    }
}
