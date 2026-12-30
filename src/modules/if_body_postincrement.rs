//! Fold a counter increment or decrement at the start of an `if` body into a post-increment/post-decrement
//! inside the `if` comparison: `if (x < bound) { x += 1; ... }` -> `if (x++ < bound) { ... }`.
//!
//! Under IDO 7.1 (`-O2 -mips2`), a plain `if (x < bound) { x += 1; ... }` lowers the branch via `as1`'s
//! `bge` macro (`slt $at, x, bound; beqz $at`), whereas `if (x++ < bound) { ... }` materializes the
//! comparison result into `$v0` (`slt $v0, x, bound; beqz $v0`) with `addiu x, x, 1` scheduled into the
//! branch delay slot (when `x` is dead on the false path). On a 67-instruction N64 stream-search function
//! (IDO 7.1 `-O2 -mips2`), folding `if (var_s0 < arg4) { var_s0 += 1; ... }` into `if (var_s0++ < arg4)`
//! dropped the score from 10 to 2 (resolving the sole remaining `$at` vs `$v0` diff), after which dropping
//! a redundant copy local reached 0.

use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, rstrip, slice, Edit};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape, RustRepairMeta};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "if_body_postincrement",
    families: &["if_body_postincrement"],
    needs: &["source", "name"],
    order: 185,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "if_body_postincrement";
const LIMIT: usize = 8;

fn statement_end(clean: &[char], mut at: usize, limit: usize) -> Option<usize> {
    while at < limit && py_isspace(clean[at]) {
        at += 1;
    }
    if at >= limit {
        return None;
    }
    if clean[at] == '{' {
        return close(clean, at, '{', '}');
    }
    clean[at..limit].iter().position(|&c| c == ';').map(|p| at + p + 1)
}

/// If the first statement after `{` is a unit increment/decrement of `counter`, return
/// `(step_op, removal_start, removal_end)` where `removal_start..removal_end` removes the
/// statement line (or leading statement).
fn leading_unit_step(clean: &[char], brace_open: usize, brace_close: usize, counter: &[char]) -> Option<(&'static str, usize, usize)> {
    let mut pos = brace_open + 1;
    while pos < brace_close && py_isspace(clean[pos]) {
        pos += 1;
    }
    if pos >= brace_close {
        return None;
    }
    let semi = clean[pos..brace_close].iter().position(|&c| c == ';')?;
    let stmt_end = pos + semi + 1;
    let stmt = slice(clean, pos, stmt_end - 1);
    let cn: String = escape(counter).iter().collect();

    let inc_re = re(&format!(r"^\s*(?:{cn}\s*\+=\s*1|{cn}\s*\+\+|\+\+\s*{cn}|{cn}\s*=\s*{cn}\s*\+\s*1)\s*$"));
    let dec_re = re(&format!(r"^\s*(?:{cn}\s*-=\s*1|{cn}\s*--|--\s*{cn}|{cn}\s*=\s*{cn}\s*-\s*1)\s*$"));

    let op = if inc_re.match_at(stmt, 0).is_some() {
        "++"
    } else if dec_re.match_at(stmt, 0).is_some() {
        "--"
    } else {
        return None;
    };

    // Expand removal to the whole line when the statement sits on its own line.
    let line_start = clean[brace_open + 1..pos]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(pos, |p| brace_open + 1 + p + 1);
    let remove_start = if clean[line_start..pos].iter().all(|&c| c == ' ' || c == '\t') {
        line_start
    } else {
        pos
    };
    let mut remove_end = stmt_end;
    while remove_end < brace_close && (clean[remove_end] == ' ' || clean[remove_end] == '\t') {
        remove_end += 1;
    }
    if remove_end < brace_close && clean[remove_end] == '\n' {
        remove_end += 1;
    }
    Some((op, remove_start, remove_end))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let limit = part.end - 1;
    let body_region = slice(clean, part.opening + 1, limit);
    let lhs_pat = cs(&format!(r"\s*\(?\s*({IDENT})\s*\)?\s*(==|!=|<=|>=|<|>)\s*(.+?)\s*"));
    let rhs_pat = cs(&format!(r"\s*(.+?)\s*(==|!=|<=|>=|<|>)\s*\(?\s*({IDENT})\s*\)?\s*"));
    let side_effect = re(r"\+\+|--|(?<![=!<>])=(?!=)");
    let else_re = re(r"\s*else\b");

    let mut result = vec![];
    for statement in finditer(&re(r"\bif\s*\("), body_region, 0, body_region.len()) {
        if result.len() >= LIMIT {
            break;
        }
        let start = part.opening + 1 + statement[0].unwrap();
        let previous = rstrip(&clean[..start]);
        match previous.last() {
            Some(c) if ";{}".contains(*c) => {}
            _ => continue,
        }
        let opening = part.opening + 1 + statement[1].unwrap() - 1;
        let Some(closing) = close_paren(clean, opening) else { continue };
        let condition = slice(clean, opening + 1, closing - 1);

        let mut brace = closing;
        while brace < limit && py_isspace(clean[brace]) {
            brace += 1;
        }
        if brace >= limit || clean[brace] != '{' {
            continue;
        }
        let Some(brace_end) = close(clean, brace, '{', '}') else { continue };

        let lhs_match = fullmatch(&[&lhs_pat], DOTALL, condition);
        let rhs_match = fullmatch(&[&rhs_pat], DOTALL, condition);

        let mut candidates: Vec<(&[char], &[char], &[char], bool)> = vec![];
        if let Some(m) = &lhs_match {
            candidates.push((
                grp(condition, m, 1).unwrap(),
                grp(condition, m, 3).unwrap(),
                grp(condition, m, 2).unwrap(),
                true,
            ));
        }
        if let Some(m) = &rhs_match {
            let c = grp(condition, m, 3).unwrap();
            if candidates.first().is_none_or(|(prev, _, _, _)| *prev != c) {
                candidates.push((
                    c,
                    grp(condition, m, 1).unwrap(),
                    grp(condition, m, 2).unwrap(),
                    false,
                ));
            }
        }

        for (counter, other, cmp_op, on_left) in candidates {
            if result.len() >= LIMIT {
                break;
            }
            let cn: String = escape(counter).iter().collect();
            let word = re(&format!(r"(?<![\w.>]){cn}\b"));
            if word.search(other, 0).is_some()
                || side_effect.search(other, 0).is_some()
                || address_taken(part.body(), counter)
            {
                continue;
            }
            // Skip if an `else` arm reads `counter` (post-incrementing would change its value there).
            if let Some(after) = else_re.match_at(slice(clean, brace_end, limit), 0) {
                if let Some(else_end) = statement_end(clean, brace_end + after[1].unwrap(), limit) {
                    if word.search(slice(clean, brace_end, else_end), 0).is_some() {
                        continue;
                    }
                }
            }
            // the counter now steps when the test fails too: nothing after the `if` may read it
            let after_if = match else_re.match_at(slice(clean, brace_end, limit), 0) {
                Some(after) => statement_end(clean, brace_end + after[1].unwrap(), limit).unwrap_or(brace_end),
                None => brace_end,
            };
            let rest: Text = slice(clean, after_if, limit).to_vec();
            if let Some(next) = word.find_all(&rest).first() {
                if re(r"\s*=(?!=)").match_at(&rest[next[1].unwrap()..], 0).is_none() {
                    continue;
                }
            }
            let Some((step_op, rem_start, rem_end)) = leading_unit_step(clean, brace, brace_end - 1, counter) else {
                continue;
            };
            let mut new_cond: Text = vec![];
            if on_left {
                new_cond.extend_from_slice(counter);
                new_cond.extend(cs(step_op));
                new_cond.push(' ');
                new_cond.extend_from_slice(cmp_op);
                new_cond.push(' ');
                new_cond.extend_from_slice(other);
            } else {
                new_cond.extend_from_slice(other);
                new_cond.push(' ');
                new_cond.extend_from_slice(cmp_op);
                new_cond.push(' ');
                new_cond.extend_from_slice(counter);
                new_cond.extend(cs(step_op));
            }
            let edits: Vec<Edit> = vec![
                (opening + 1, closing - 1, new_cond),
                (rem_start, rem_end, vec![]),
            ];
            result.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "if_body_postincrement.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn folds_leading_increment_into_if_compare() {
        let src = "\
s32 f(s32 arg3, s32 arg4) {
    s32 i = 0;
    if (i < arg4) {
        i += 1;
        if (i >= arg4) {
            return 1;
        }
    }
    return 0;
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("if (i++ < arg4) {"));
        assert!(!out[0].contains("i += 1;"));
        assert!(out[0].contains("if (i >= arg4) {"));
    }

    #[test]
    fn folds_mirrored_compare_and_decrement() {
        let src = "\
s32 f(s32 n) {
    s32 i = n;
    if (0 < i) {
        i -= 1;
        g(i);
    }
    return 0;
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("if (0 < i--) {"));
        assert!(!out[0].contains("i -= 1;"));
    }

    #[test]
    fn skips_when_else_reads_counter_or_address_taken() {
        let with_else = "\
s32 f(s32 n) {
    s32 i = 0;
    if (i < n) {
        i++;
        g(i);
    } else {
        g(i);
    }
    return 0;
}
";
        assert!(run(with_else, "f").is_empty());

        let addr_taken = "\
s32 f(s32 n) {
    s32 i = 0;
    h(&i);
    if (i < n) {
        i++;
    }
    return 0;
}
";
        assert!(run(addr_taken, "f").is_empty());
    }

    #[test]
    fn dispatch_answers_its_name() {
        let src = "s32 f(s32 n) { s32 i = 0; if (i < n) { i += 1; } return 0; }";
        assert!(dispatch("if_body_postincrement.variants", &[src, "f"]).is_some());
        assert!(dispatch("other.variants", &["", ""]).is_none());
    }
    #[test]
    fn a_counter_read_after_the_test_keeps_its_step_inside() {
        let src = "s32 f(s32 v) {\n    if (v == 0) {\n        v += 1;\n    }\n    return g(v);\n}\n";
        assert!(run(src, "f").is_empty());
    }
}
