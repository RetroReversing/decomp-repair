//! constant_above_branch: a local set to a constant after one or more `if` statements that never touch it
//! (`if (..) {..} else {..} ... n = 4; count = 360 / n;`), moved up above each of those `if`s in turn
//! (`n = 4; if (..) {..} else {..} ... count = 360 / n;`).
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64`, a 655-instruction N64 strip builder, 18044 -> 15579): cse only knows a register's
//! constant inside one extended basic block, and an `if`/`else` join starts a new one. Set just before its use, `n = 4`
//! let cse fold `360 / n` to 90 and the copied test of `for (i = 0; i < n; i++)` away; the target divides by a register
//! holding 4 (`li $t2, 4; div $zero, $v1, $t2`) and keeps the loop's `beqz $t2`, which is what the constant set above
//! an earlier branch gives. `join_initializer_sink` moves such a constant the other way (down to a join).
//!
//! Offered for each top-level statement `v = CONST;` of the function body where `v` is a local the function declares
//! and never takes the address of: walking back over the statements before it that don't mention `v` (stopping at a
//! declaration or a label), one child per `if` or `switch` statement passed, the assignment moved to just above it.
use super::arm_block_support::{indentation, line_start, statements};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "constant_above_branch",
    families: &["constant_above_branch"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "constant_above_branch";
const LIMIT: usize = 8;
const KEYWORDS: &[&str] = &["return", "goto", "case", "default", "break", "continue", "else", "do"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn mentions(text: &str, var: &str) -> bool {
    re(&format!(r"(?<![\w.>]){var}\b")).search(&cs(text), 0).is_some()
}

fn is_declaration(text: &str) -> bool {
    let first: String = text.trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    if first.is_empty() || KEYWORDS.contains(&first.as_str()) {
        return false;
    }
    re(&format!(r"\A\s*(?:(?:const|volatile|struct|union|enum|unsigned|signed|static|register)\s+)*{IDENT}[\s*]+{IDENT}\s*(?:\[[^\]]*\]\s*)*(?:=[^;]*)?(?:,[^;]*)?;\s*\Z"))
        .match_at(&cs(text), 0)
        .is_some()
}

fn declares(text: &str, var: &str) -> bool {
    is_declaration(text) && mentions(&text[..text.find('=').unwrap_or(text.len())], var)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(spans) = statements(clean, part.opening as isize + 1, part.end as isize - 1) else { return vec![] };
    let texts: Vec<String> = spans.iter().map(|&(a, b)| st(&clean[a..b])).collect();
    let body = st(&clean[part.opening..part.end]);
    let assign = re(&format!(r"\A\s*({IDENT})\s*=\s*-?(?:0[xX][0-9A-Fa-f]+[uUlL]*|\d+[uUlL]*|\d+\.\d*(?:[eE][-+]?\d+)?[fF]?|\.\d+[fF]?)\s*;\s*\Z"));
    let label = re(&format!(r"\A\s*{IDENT}\s*:(?!:)"));
    let branch = re(r"\A\s*(?:if|switch)\b");
    let mut out: Vec<(String, Text)> = vec![];
    for (k, text) in texts.iter().enumerate() {
        let Some(m) = assign.match_at(&cs(text), 0) else { continue };
        let var = st(&cs(text)[m[2].unwrap()..m[3].unwrap()]);
        if re(&format!(r"(?&)\s*{var}\b")).search(&cs(&body), 0).is_some() || !texts[..k].iter().any(|t| declares(t, &var)) {
            continue;
        }
        let (a, b) = spans[k];
        let line_a = line_start(clean, a as isize).unwrap_or(a);
        let line_b = clean[b..].iter().position(|&c| c == '\n').map_or(b, |p| b + p + 1);
        let alone = clean[line_a..a].iter().all(|c| c.is_whitespace()) && clean[b..line_b].iter().all(|c| c.is_whitespace());
        let (cut_a, cut_b) = if alone { (line_a, line_b) } else { (a, b) };
        let stmt = st(&source[a..b]);
        for j in (0..k).rev() {
            let passed = &texts[j];
            if mentions(passed, &var) || is_declaration(passed) || label.match_at(&cs(passed), 0).is_some() {
                break;
            }
            if branch.match_at(&cs(passed), 0).is_none() {
                continue;
            }
            let at = spans[j].0;
            let start = line_start(clean, at as isize).unwrap_or(at);
            let indent = indentation(clean, at as isize).unwrap_or_default();
            let insert = if clean[start..at].iter().all(|c| c.is_whitespace()) {
                (start, start, cs(&format!("{}{stmt}\n", st(&indent))))
            } else {
                (at, at, cs(&format!("{stmt} ")))
            };
            let child = edit(source, &[insert, (cut_a, cut_b, vec![])]);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((FAMILY.to_string(), child));
            }
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_above_branch.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn the_constant_moves_above_each_branch() {
        let src = "void func(f32 a, f32 b) {\n    s32 n;\n    s32 i;\n    f32 d;\n    d = 32.0f;\n    if (a == 0.0f) {\n        g(1);\n    } else {\n        g(2);\n    }\n    h(b);\n    if (b != 0.0f) {\n        g(3);\n    }\n    n = 4;\n    for (i = 0; i < n; i++) {\n        g(360 / n);\n    }\n}\n";
        let got = kids(src);
        assert_eq!(got.len(), 2);
        assert!(got[0].contains("    h(b);\n    n = 4;\n    if (b != 0.0f)"));
        assert!(got[1].contains("    d = 32.0f;\n    n = 4;\n    if (a == 0.0f)"));
        assert!(got.iter().all(|t| t.matches("n = 4;").count() == 1));
    }

    #[test]
    fn left_alone() {
        // read in the branch it would cross
        assert!(kids("void func(s32 a) {\n    s32 n;\n    n = 1;\n    if (a) {\n        n += 2;\n    }\n    n = 4;\n    g(n);\n}\n").is_empty());
        // its address is taken
        assert!(kids("void func(s32 a) {\n    s32 n;\n    if (a) {\n        g(0);\n    }\n    n = 4;\n    h(&n);\n}\n").is_empty());
        // a global, not a local
        assert!(kids("void func(s32 a) {\n    if (a) {\n        g(0);\n    }\n    gCount = 4;\n    h();\n}\n").is_empty());
    }
}
