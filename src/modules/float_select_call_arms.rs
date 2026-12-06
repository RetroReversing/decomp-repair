//! float_select_call_arms: a float constant picked by `if`s (a default overridden under a test, or set in each arm)
//! and passed once to a call, written as the call made in each leaf with the literal in place.
//!
//! A 212-instruction N64 actor loop (gcc-2.7.2-kmc -O2 -g): `r = -90.0f; if (ang > -0.35f) r = -270.0f;` in each arm
//! of `if (ang < 0.0f)`, then `spawn(self, r, 1)`. The selected value lives in an FPR and reaches the call's integer
//! argument register with `mfc1`; the target loads each literal straight into `$a1` with `lui` in the arms and keeps one
//! `jal` (cross-jumping merged the four calls' tails). Written with a call in every leaf it went 3090 -> 1900, and
//! `reload_temp_inline` then reached 0. `nested_assign_call_arms` has the tree walk but takes only integer literals,
//! braced arms and one name per declaration line; this family braces single-assignment arms, takes float literals and
//! multi-name declarations, and hands the result to the same walk.
use super::csource::blank;
use super::nested_assign_call_arms::variants_with;
use super::pattern_repairs::{close_paren, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_select_call_arms",
    families: &["float_select_call_arms"],
    needs: &["source", "name"],
    order: 1443,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_select_call_arms";
/// A float literal (an integer one too: the tree may mix them), signed.
const LITERAL: &str = r"-?\s*(?:\d+\.\d*(?:[eE][-+]?\d+)?[fF]?|\.\d+(?:[eE][-+]?\d+)?[fF]?|\d+[eE][-+]?\d+[fF]?|0[xX][0-9a-fA-F]+|\d+)";

/// `if (c) v = K;` and `else v = K;` arms written with braces on the same line (line notes unchanged under -g), so the
/// tree walk can read them.
fn brace_assignment_arms(source: &[char]) -> Vec<char> {
    let clean = blank(source);
    let keyword = re(r"(?<![\w.])(if\s*\(|else\b)");
    let assign = re(&format!(r"\s*[A-Za-z_]\w*\s*=(?!=)\s*{LITERAL}\s*;"));
    let mut edits: Vec<(usize, usize)> = vec![];
    let mut pos = 0;
    while let Some(hit) = keyword.search(&clean, pos) {
        let (start, end) = (hit[0].unwrap(), hit[1].unwrap());
        pos = end.max(start + 1);
        let body = if clean[start] == 'i' {
            let Some(right) = close_paren(&clean, end - 1) else { continue };
            right
        } else {
            end
        };
        let next = (body..clean.len()).find(|i| !clean[*i].is_whitespace()).unwrap_or(clean.len());
        if next >= clean.len() || clean[next] == '{' {
            continue;
        }
        if let Some(m) = assign.match_at(&clean, body) {
            edits.push((body, m[1].unwrap()));
        }
    }
    let mut out = source.to_vec();
    for (start, end) in edits.into_iter().rev() {
        out.insert(end, '}');
        out.insert(end, ' ');
        out.insert(start, '{');
        out.insert(start, ' ');
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let braced = brace_assignment_arms(source);
    let Some(found) = variants_with(&braced, name, LITERAL, FAMILY, true) else { return vec![] };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (family, text) in found {
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(&family), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_select_call_arms.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void spawn(void *, f32, s32);\n\
void f(u8 *self, f32 ang) {\n\
    f32 s, r;\n\
    s = ang;\n\
    if (ang < 0.0f) {\n\
        r = -90.0f;\n\
        if (ang > -0.34906584f) r = -270.0f;\n\
    } else {\n\
        r = 90.0f;\n\
        if (ang < 0.34906584f) r = 270.0f;\n\
    }\n\
    spawn(self, r, 1);\n\
}\n";

    #[test]
    fn calls_with_each_float_literal_in_every_leaf() {
        let out = variants(&cs(SOURCE), &cs("f"));
        assert!(!out.is_empty());
        let text: String = out[0].1.iter().collect();
        for literal in ["-270.0f", "-90.0f", "270.0f", "90.0f"] {
            assert!(text.contains(&format!("spawn(self, {literal}, 1);")), "{text}");
        }
        assert!(!text.contains("spawn(self, r, 1)"), "{text}");
        assert_eq!(text.matches("spawn(self,").count(), 4, "{text}");
        assert!(text.find("-270.0f").unwrap() < text.find("-90.0f").unwrap(), "{text}");
        assert_eq!(out[0].0.iter().collect::<String>(), "float_select_call_arms");
    }

    #[test]
    fn leaves_a_value_used_elsewhere() {
        let source = SOURCE.replace("spawn(self, r, 1);\n", "spawn(self, r, 1);\n    s = r;\n");
        assert!(variants(&cs(&source), &cs("f")).is_empty());
    }

    #[test]
    fn braces_single_assignment_arms() {
        let out: String = brace_assignment_arms(&cs("if (a) x = 1.5f;\nelse x = -2.0f;\nif (b) y = 3;\n"))
            .iter()
            .collect();
        assert_eq!(out, "if (a) { x = 1.5f; }\nelse { x = -2.0f; }\nif (b) { y = 3; }\n");
    }
}
