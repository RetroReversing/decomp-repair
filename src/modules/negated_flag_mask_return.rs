//! Rust-only repair: m2c's branchless select returned, `return A & -(C);` (or `t = A & -(C); return t;`), written
//! back as the early return it came from, `if (C) { return A; } return 0;`.
//!
//! GCC 2.7.2 turns `if (C) return A; return 0;` into `sltu/negu/and` with the address computed into `$v0` first. m2c
//! prints that as a negated-flag mask, and every assignment form of it (the mask, an `if`/`else` into a local, a
//! ternary) keeps `$v0` for the flag and scores 25 on a 6-instruction list lookup; only the early return gives the
//! target's registers (25 -> 0). Hypothesis: the early return makes `A` the return value's own pseudo, so the `and`
//! ties to it.
use super::flag_local_negated_mask::top_level;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "negated_flag_mask_return",
    families: &["negated_flag_mask_return"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "negated_flag_mask_return";

fn trim(text: &[char]) -> Text {
    let s: String = text.iter().collect();
    cs(s.trim())
}

/// Split `A & -(C)` (or `-(C) & A`) at its top-level `&` into `(A, C)` when `C` is a truth value.
fn split(expr: &[char]) -> Option<(Text, Text)> {
    let expr = trim(expr);
    let top = top_level(&expr);
    let amps: Vec<usize> = (0..top.len())
        .filter(|&i| top[i] == '&' && top.get(i + 1) != Some(&'&') && (i == 0 || top[i - 1] != '&'))
        .collect();
    if amps.len() != 1 || top.iter().any(|c| matches!(c, '|' | '^' | '?' | ',' | '=')) {
        return None;
    }
    let amp = amps[0];
    let (left, right) = (trim(&expr[..amp]), trim(&expr[amp + 1..]));
    let negated = |side: &[char]| -> Option<Text> {
        let side = trim(side);
        if side.first() != Some(&'-') {
            return None;
        }
        let rest = trim(&side[1..]);
        if rest.first() != Some(&'(') || close_paren(&rest, 0)? != rest.len() {
            return None;
        }
        Some(rest[1..rest.len() - 1].to_vec())
    };
    let (value, cond) = match (negated(&right), negated(&left)) {
        (Some(c), _) => (left, c),
        (None, Some(c)) => (right, c),
        _ => return None,
    };
    if value.is_empty() || value.windows(2).any(|w| w == ['+', '+'] || w == ['-', '-']) {
        return None;
    }
    let ctop = top_level(&cond);
    let truth = re(r"==|!=|<=|>=|&&|\|\||(?<![<>])[<>](?![<>=])").search(&ctop, 0).is_some() || trim(&ctop).first() == Some(&'!');
    if !truth || ctop.iter().any(|c| matches!(c, '?' | ',')) {
        return None;
    }
    Some((value, cond))
}

fn returned(cond: &[char], value: &[char]) -> Text {
    let c: String = cond.iter().collect();
    let v: String = value.iter().collect();
    cs(&format!("if ({c}) {{ return {v}; }} return 0;"))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Text| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };
    let direct = re(r"\breturn\b([^;{}]*);");
    for m in finditer(&direct, clean, part.opening, part.end) {
        if let Some((value, cond)) = split(group(clean, &m, 1)) {
            push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), returned(&cond, &value))]));
        }
    }
    let staged = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)([^;{{}}]*);\s*return\s+\1\s*;"));
    for m in finditer(&staged, clean, part.opening, part.end) {
        if let Some((value, cond)) = split(group(clean, &m, 2)) {
            push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), returned(&cond, &value))]));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "negated_flag_mask_return.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn staged_mask_becomes_early_return() {
        let src = "s32 f(void *arg0) {\n    s32 temp;\n    s32 temp2;\n    temp2 = (s32) (arg0 + 4);\n    temp = temp2 & -(M2C_FIELD(arg0, s32 *, 4) != 0);\n    return temp;\n}\n";
        let got = run(src);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("if (M2C_FIELD(arg0, s32 *, 4) != 0) { return temp2; } return 0;"), "{}", got[0]);
        assert!(!got[0].contains("return temp;"));
    }

    #[test]
    fn direct_return_either_side() {
        assert!(run("s32 f(s32 *p) {\n    return (s32) p & -(*p != 0);\n}\n")[0].contains("if (*p != 0) { return (s32) p; } return 0;"));
        assert!(run("s32 f(s32 a, s32 b) {\n    return -(a < b) & a;\n}\n")[0].contains("if (a < b) { return a; } return 0;"));
    }

    #[test]
    fn leaves_non_truth_masks_alone() {
        assert!(run("s32 f(s32 a, s32 b) {\n    return a & -(b);\n}\n").is_empty());
        assert!(run("s32 f(s32 a, s32 b) {\n    return a & -(b << 2);\n}\n").is_empty());
        assert!(run("s32 f(s32 a, s32 b) {\n    return a & b;\n}\n").is_empty());
    }
}
