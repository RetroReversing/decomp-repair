//! constant_operand_step: a local set to an expression with a constant last operand of `|`, `&` or `^`
//! (`v = ((s32) (f - big)) | 0x80000000;`), written as the set and a compound step (`v = (s32) (f - big); v |= 0x80000000;`).
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64`, a 620-instruction N64 particle spawner, 115 -> 105, and 50 -> 35 later): m2c folds
//! the steps of a hand-written float-to-unsigned conversion into one expression; the target's `or $v1, $v1, $v0` writes
//! the result over the conversion's register, which is what a variable set twice gets (one pseudo for both sets, tied
//! to the `or`'s first operand), while the one-expression form gives the `or` a pseudo of its own that went to `$v0`.
//! `rmw_user_local_steps` does the same for a field's read-modify-write.
//!
//! Offered for each statement `v = X OP K;` with `v` a plain identifier not read by `X`, `OP` the expression's last
//! top-level operator and one of `|`, `&`, `^`, and `K` an integer constant.
use super::arm_block_support::{indentation, line_start};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "constant_operand_step",
    families: &["constant_operand_step"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "constant_operand_step";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `(operator position, operator)` of the last operator at parenthesis depth 0 in `t` among `|`, `&`, `^`, when
/// it is not part of `||`, `&&`, `|=`, ...; `None` when a lower-precedence operator (`?`, `,`, `||`, `&&`) is there too.
fn last_top_operator(t: &[char]) -> Option<(usize, char)> {
    let (mut depth, mut found) = (0i64, None);
    for p in 0..t.len() {
        match t[p] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '?' | ',' if depth == 0 => return None,
            c @ ('|' | '&' | '^') if depth == 0 => {
                let prev = if p > 0 { t[p - 1] } else { ' ' };
                let next = t.get(p + 1).copied().unwrap_or(' ');
                if next == c || prev == c {
                    return None;
                }
                if next == '=' {
                    continue;
                }
                found = Some((p, c));
            }
            _ => {}
        }
    }
    found
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let set = re(&format!(r"(?<![\w.>*])({IDENT})\s*=(?!=)\s*([^;{{}}]*);"));
    let constant = re(r"\A\s*(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*\s*\Z");
    let mut out: Vec<(String, Text)> = vec![];
    for m in set.find_all(&clean[..hi]) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        if s < lo {
            continue;
        }
        // a statement of its own: only whitespace, `;`, `{` or `}` before it on the line
        let la = line_start(clean, s as isize).unwrap_or(s);
        if !clean[la..s].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let local = st(&clean[m[2].unwrap()..m[3].unwrap()]);
        let (ra, rb) = (m[4].unwrap(), m[5].unwrap());
        let Some((op_at, op)) = last_top_operator(&clean[ra..rb]) else { continue };
        let left = st(&source[ra..ra + op_at]);
        let right = st(&source[ra + op_at + 1..rb]);
        if constant.match_at(&cs(&right), 0).is_none() || left.trim().is_empty() {
            continue;
        }
        if re(&format!(r"(?<![\w.>]){local}\b")).search(&cs(&left), 0).is_some() {
            continue;
        }
        let mut left = left.trim().to_string();
        // drop one pair of parentheses that only wrapped the left operand
        if left.starts_with('(') && left.ends_with(')') {
            let inner: Vec<char> = left[1..left.len() - 1].chars().collect();
            let mut depth = 0i64;
            let balanced = inner.iter().all(|&c| {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                depth >= 0
            }) && depth == 0;
            if balanced {
                left = st(&inner);
            }
        }
        let indent = st(&indentation(clean, s as isize).unwrap_or_default());
        let text = format!("{local} = {left};\n{indent}{local} {op}= {};", right.trim());
        let child = edit(source, &[(s, e, cs(&text))]);
        if child != source && !out.iter().any(|(_, t)| *t == child) {
            out.push((FAMILY.to_string(), child));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_operand_step.variants" => {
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
    fn the_constant_operand_becomes_a_step() {
        let src = "s32 func(f32 f, f32 big) {\n  s32 v;\n  if (f < big) {\n    v = (s32) f;\n  } else {\n    v = ((s32) (f - big)) | 0x80000000;\n  }\n  return v;\n}\n";
        let got = kids(src);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("    v = (s32) (f - big);\n    v |= 0x80000000;\n"), "{}", got[0]);
    }

    #[test]
    fn left_alone() {
        // the operand is not a constant
        assert!(kids("s32 func(s32 a, s32 b) {\n  s32 v;\n  v = a | b;\n  return v;\n}\n").is_empty());
        // logical operators, and a lower-precedence operator at the top
        assert!(kids("s32 func(s32 a) {\n  s32 v;\n  v = a || 1;\n  v = a ? 1 : 2 | 4;\n  return v;\n}\n").is_empty());
        // the local is read on the right
        assert!(kids("s32 func(s32 a) {\n  s32 v;\n  v = 0;\n  v = v | 4;\n  return v;\n}\n").is_empty());
    }
}
