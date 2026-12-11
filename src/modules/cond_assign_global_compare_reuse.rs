//! Rust-only repair: move an inline global load-assignment out of an `if` equality/inequality
//! condition into the branch body using a disjoint integer local (such as a later loop counter),
//! and unwrap any `/*__repair_loop_weight*/do { ... } while (0);` fence on that local in one step.
//!
//! ```text
//! s32 var_s0;
//! s32 cur;
//! if ((cur = D_8024E874) != (*(&D_8024E794))) {
//!     ... cur ...
//! }
//! ...
//! /*__repair_loop_weight*/do { ++var_s0; } while (0);
//!
//! ->
//!
//! s32 var_s0;
//! if (D_8024E794 != D_8024E874) {
//!     var_s0 = D_8024E874;
//!     ... var_s0 ...
//! }
//! ...
//! ++var_s0;
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, 69-instruction N64 display-list dispatcher, score 5 -> 0):
//! When comparing a local `cur` against a direct global `D_8024E794`, IDO 7.1 canonicalizes `beq`
//! with the colored local first (`beq $v0, $t7`) regardless of C operand order. Moving the
//! assignment inside the branch (`if (D_8024E794 != D_8024E874) { cur = D_8024E874; ... }`) makes
//! both operands globals and emits `beq $t7, ...`, but alone scores worse (5 -> 280) because `cur`
//! displaces `$v0` and shifts the CSE temporaries to `$v1`/`$a0`. Reusing a disjoint later loop
//! counter (`var_s0`) restores `$v0`/`$v1` (280 -> 35), and stripping the loop-weight fence that
//! was compensating for `var_s0`'s reference weight restores `$s0`/`$s1` (35 -> 0). Because each
//! intermediate step regresses from 5, a greedy search needs the combined child.
use std::collections::HashSet;

use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "cond_assign_global_compare_reuse";
const LIMIT: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_ident(s: &str) -> bool {
    let bytes = s.as_bytes();
    !bytes.is_empty()
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        && bytes.iter().all(|&b| is_ident_char(b))
}

fn is_int_scalar_type(ty: &str) -> bool {
    let t = ty.trim();
    let t = t.strip_prefix("register ").map_or(t, str::trim);
    matches!(
        t,
        "s32" | "u32" | "int" | "unsigned" | "unsigned int" | "s16" | "u16"
    )
}

#[derive(Clone, Debug)]
struct LocalDecl {
    decl_idx: usize,
    name: String,
}

fn parse_int_scalar_decl(decl_idx: usize, line: &str) -> Option<LocalDecl> {
    let t = line.trim();
    if !t.ends_with(';')
        || t.contains('[')
        || t.contains(',')
        || t.contains('=')
        || t.contains('(')
        || t.contains('{')
        || t.contains('}')
        || t.contains('*')
    {
        return None;
    }
    let body = t[..t.len() - 1].trim();
    let name_start = body
        .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .map_or(0, |i| i + 1);
    let name = &body[name_start..];
    let ty = body[..name_start].trim();
    if is_ident(name) && is_int_scalar_type(ty) {
        Some(LocalDecl {
            decl_idx,
            name: name.to_string(),
        })
    } else {
        None
    }
}

fn count_word(haystack: &str, word: &str) -> usize {
    let hb = haystack.as_bytes();
    let wb = word.as_bytes();
    if wb.is_empty() || wb.len() > hb.len() {
        return 0;
    }
    let mut count = 0;
    let mut i = 0;
    while i + wb.len() <= hb.len() {
        if &hb[i..i + wb.len()] == wb
            && (i == 0 || !is_ident_char(hb[i - 1]))
            && (i + wb.len() == hb.len() || !is_ident_char(hb[i + wb.len()]))
        {
            count += 1;
            i += wb.len();
        } else {
            i += 1;
        }
    }
    count
}

fn replace_word(haystack: &str, from: &str, to: &str) -> String {
    let hb = haystack.as_bytes();
    let fb = from.as_bytes();
    if fb.is_empty() || fb.len() > hb.len() {
        return haystack.to_string();
    }
    let mut out = String::with_capacity(haystack.len());
    let mut i = 0;
    while i < hb.len() {
        if i + fb.len() <= hb.len()
            && &hb[i..i + fb.len()] == fb
            && (i == 0 || !is_ident_char(hb[i - 1]))
            && (i + fb.len() == hb.len() || !is_ident_char(hb[i + fb.len()]))
        {
            out.push_str(to);
            i += fb.len();
        } else {
            let ch = haystack[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn find_matching(s: &str, open_idx: usize, open: u8, close: u8) -> Option<usize> {
    let b = s.as_bytes();
    if b.get(open_idx) != Some(&open) {
        return None;
    }
    let mut depth = 0usize;
    for (i, &c) in b.iter().enumerate().skip(open_idx) {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if t.starts_with('(')
            && t.ends_with(')')
            && find_matching(t, 0, b'(', b')') == Some(t.len() - 1)
        {
            s = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

/// Unwrap `(*(&SYM))` or `*&SYM` to `SYM`, otherwise return the trimmed expression.
fn unwrap_deref_addr(s: &str) -> String {
    let t = strip_outer_parens(s);
    if let Some(rest) = t.strip_prefix('*') {
        let inner = strip_outer_parens(rest);
        if let Some(sym) = inner.strip_prefix('&') {
            let sym = strip_outer_parens(sym);
            if is_ident(sym) {
                return sym.to_string();
            }
        }
    }
    t.to_string()
}

/// Parse `(tmp = rhs)` where `tmp` and `rhs` are simple identifiers.
fn parse_inline_assign(expr: &str) -> Option<(String, String)> {
    let t = strip_outer_parens(expr);
    // Find a single `=` that is not `==`, `!=`, `<=`, `>=`.
    let b = t.as_bytes();
    let mut eq_pos = None;
    for i in 0..b.len() {
        if b[i] == b'=' {
            let prev = if i > 0 { b[i - 1] } else { 0 };
            let next = if i + 1 < b.len() { b[i + 1] } else { 0 };
            if prev != b'!' && prev != b'<' && prev != b'>' && prev != b'=' && next != b'=' {
                if eq_pos.is_some() {
                    return None;
                }
                eq_pos = Some(i);
            }
        }
    }
    let pos = eq_pos?;
    let lhs = strip_outer_parens(&t[..pos]);
    let rhs = strip_outer_parens(&t[pos + 1..]);
    if is_ident(lhs) && is_ident(rhs) {
        Some((lhs.to_string(), rhs.to_string()))
    } else {
        None
    }
}

/// Split a top-level `lhs != rhs` or `lhs == rhs` comparison.
fn split_top_eq_cmp(cond: &str) -> Option<(&str, &str, &str)> {
    let b = cond.as_bytes();
    let mut depth = 0usize;
    let mut found = None;
    let mut i = 0;
    while i + 1 < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b'!' | b'=' if depth == 0 && b[i + 1] == b'=' => {
                if found.is_some() {
                    return None;
                }
                found = Some((i, &cond[i..i + 2]));
                i += 2;
                continue;
            }
            b'&' | b'|' if depth == 0 && b[i + 1] == b[i] => return None,
            _ => {}
        }
        i += 1;
    }
    let (pos, op) = found?;
    Some((cond[..pos].trim(), op, cond[pos + 2..].trim()))
}

/// Unwrap `/*__repair_loop_weight*/do { <inner> } while (0);` occurrences in `s`.
fn unwrap_loop_weight_fences(s: &str) -> String {
    let marker = "/*__repair_loop_weight*/";
    let mut cur = s.to_string();
    loop {
        let Some(m_pos) = cur.find(marker) else {
            break;
        };
        let after_marker = m_pos + marker.len();
        let rest = &cur[after_marker..];
        let trimmed = rest.trim_start();
        let ws = rest.len() - trimmed.len();
        let Some(after_do) = trimmed.strip_prefix("do") else {
            break;
        };
        if after_do
            .as_bytes()
            .first()
            .is_some_and(|&c| is_ident_char(c))
        {
            break;
        }
        let after_do_trim = after_do.trim_start();
        if !after_do_trim.starts_with('{') {
            break;
        }
        let brace_pos = after_marker + ws + 2 + (after_do.len() - after_do_trim.len());
        let Some(close_brace) = find_matching(&cur, brace_pos, b'{', b'}') else {
            break;
        };
        let tail = &cur[close_brace + 1..];
        let tail_trim = tail.trim_start();
        let Some(after_while) = tail_trim.strip_prefix("while") else {
            break;
        };
        let after_while_trim = after_while.trim_start();
        if !after_while_trim.starts_with('(') {
            break;
        }
        let paren_abs = close_brace
            + 1
            + (tail.len() - tail_trim.len())
            + 5
            + (after_while.len() - after_while_trim.len());
        let Some(close_paren) = find_matching(&cur, paren_abs, b'(', b')') else {
            break;
        };
        if cur[paren_abs + 1..close_paren].trim() != "0" {
            break;
        }
        let after_paren = &cur[close_paren + 1..];
        let after_paren_trim = after_paren.trim_start();
        if !after_paren_trim.starts_with(';') {
            break;
        }
        let end_abs = close_paren + 1 + (after_paren.len() - after_paren_trim.len()) + 1;
        let inner = &cur[brace_pos + 1..close_brace];
        let mut next = String::with_capacity(cur.len());
        next.push_str(&cur[..m_pos]);
        next.push_str(inner);
        next.push_str(&cur[end_abs..]);
        cur = next;
    }
    cur
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else {
        return vec![];
    };
    let body: String = source[s..e].iter().collect();
    let Some((lines, a, b)) = declaration_block(&body) else {
        return vec![];
    };
    let decl_lines = &lines[a..b];
    let locals: Vec<LocalDecl> = decl_lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| parse_int_scalar_decl(i, l))
        .collect();
    if locals.len() < 2 {
        return vec![];
    }
    let local_names: HashSet<&str> = locals.iter().map(|d| d.name.as_str()).collect();

    let prefix: String = lines[..a].concat();
    let suffix: String = lines[b..].concat();

    // Scan `if (` sites in `suffix`.
    let sb = suffix.as_bytes();
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut pos = 0usize;

    while pos + 2 < sb.len() {
        if &sb[pos..pos + 2] == b"if"
            && (pos == 0 || !is_ident_char(sb[pos - 1]))
            && !is_ident_char(sb[pos + 2])
        {
            let mut j = pos + 2;
            while j < sb.len() && sb[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < sb.len() && sb[j] == b'(' {
                if let Some(cond_close) = find_matching(&suffix, j, b'(', b')') {
                    let cond = &suffix[j + 1..cond_close];
                    let mut k = cond_close + 1;
                    while k < sb.len() && sb[k].is_ascii_whitespace() {
                        k += 1;
                    }
                    if k < sb.len() && sb[k] == b'{' {
                        if let Some(body_close) = find_matching(&suffix, k, b'{', b'}') {
                            if let Some((lhs, op, rhs)) = split_top_eq_cmp(cond) {
                                let matched = if let Some((tmp, g1)) = parse_inline_assign(lhs) {
                                    Some((tmp, g1, unwrap_deref_addr(rhs)))
                                } else if let Some((tmp, g1)) = parse_inline_assign(rhs) {
                                    Some((tmp, g1, unwrap_deref_addr(lhs)))
                                } else {
                                    None
                                };
                                if let Some((tmp, g1, g2)) = matched {
                                    // `tmp` must be a declared int scalar local, `g1` must be a global (not local),
                                    // and `tmp` must not be referenced outside this `if` statement.
                                    if !local_names.contains(g1.as_str()) {
                                        if let Some(tmp_decl) =
                                            locals.iter().find(|d| d.name == tmp)
                                        {
                                            let before_if = &suffix[..pos];
                                            let if_inner = &suffix[k + 1..body_close];
                                            let after_if = &suffix[body_close + 1..];
                                            if count_word(before_if, &tmp) == 0
                                                && count_word(after_if, &tmp) == 0
                                                && count_word(if_inner, &tmp) > 0
                                            {
                                                // Compute inner indentation from the first non-empty line in `if_inner`.
                                                let inner_indent = if_inner
                                                    .lines()
                                                    .find(|l| !l.trim().is_empty())
                                                    .map(|l| {
                                                        l.chars()
                                                            .take_while(|c| {
                                                                *c == ' ' || *c == '\t'
                                                            })
                                                            .collect::<String>()
                                                    })
                                                    .unwrap_or_else(|| "    ".to_string());

                                                // Rebuild declaration block without `tmp`.
                                                let new_decls: String = decl_lines
                                                    .iter()
                                                    .enumerate()
                                                    .filter(|&(i, _)| i != tmp_decl.decl_idx)
                                                    .map(|(_, l)| l.as_str())
                                                    .collect();

                                                // Candidate disjoint locals: not referenced before or inside the `if`,
                                                // referenced after the `if`.
                                                for reuse in &locals {
                                                    if reuse.name == tmp {
                                                        continue;
                                                    }
                                                    if count_word(before_if, &reuse.name) > 0
                                                        || count_word(if_inner, &reuse.name) > 0
                                                        || count_word(after_if, &reuse.name) == 0
                                                    {
                                                        continue;
                                                    }
                                                    let new_inner = format!(
                                                        "\n{}{} = {};{}",
                                                        inner_indent,
                                                        reuse.name,
                                                        g1,
                                                        replace_word(if_inner, &tmp, &reuse.name)
                                                    );
                                                    let new_suffix_base = format!(
                                                        "{}if ({} {} {}) {{{}{}",
                                                        before_if,
                                                        g2,
                                                        op,
                                                        g1,
                                                        new_inner,
                                                        &suffix[body_close..]
                                                    );
                                                    let unwrapped =
                                                        unwrap_loop_weight_fences(&new_suffix_base);

                                                    // Emit unwrapped-fence combined child first, then plain if distinct.
                                                    for cand_suffix in [unwrapped, new_suffix_base]
                                                    {
                                                        let new_body = format!(
                                                            "{}{}{}",
                                                            prefix, new_decls, cand_suffix
                                                        );
                                                        if new_body != body
                                                            && seen.insert(new_body.clone())
                                                        {
                                                            let mut t: Vec<char> =
                                                                source[..s].to_vec();
                                                            t.extend(new_body.chars());
                                                            t.extend_from_slice(&source[e..]);
                                                            out.push((cs(FAMILY), t));
                                                            if out.len() >= LIMIT {
                                                                return out;
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        pos += 1;
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cond_assign_global_compare_reuse.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_cond_assign_to_global_compare_reusing_loop_counter_and_unwraps_fence() {
        let src = "\
void func_8021EC9C(void) {
    s32 *__base_D_8024E794;
    register s32 *var_s1;
    s32 *__base_D_8024E790;
    s32 var_s0;
    s32 cur;

    __base_D_8024E790 = &D_8024E790;

    if (D_8024E78C) {
        __base_D_8024E794 = &D_8024E794;
        if ((cur = D_8024E874) != (*(&D_8024E794))) {
            (*(&D_8024E790)) = 0;
            (*__base_D_8024E794) = cur;
            (((__repair_record_D_8024E720*)D_8024E720)->field_3C) = (s32) (((unsigned)((cur * 1317) << 5)) + (((__repair_record_D_8024E720*)D_8024E720)->field_38));
        }
        func_8023CBF0(&D_80273B90);
        if (0 < D_8024E78C) {
            var_s0 = 0; var_s1 = &D_802710E0;
            do {
                func_8021EB98(var_s1);/*__repair_loop_weight*/do {
                ++var_s0;} while (0);
                var_s1 += 19;
            } while (D_8024E78C > var_s0);
        }
        func_8023A700(&D_80273B90);
        D_80273B90 -= 8;
        (*__base_D_8024E790) += D_8024E78C;
        D_8024E78C = 0;
    }
}
";
        let res = variants(&cs(src), &cs("func_8021EC9C"));
        assert!(!res.is_empty());
        assert!(res.iter().all(|(f, _)| f.iter().collect::<String>() == FAMILY));

        let first: String = res[0].1.iter().collect();
        assert!(!first.contains("s32 cur;"));
        assert!(first.contains("if (D_8024E794 != D_8024E874) {"));
        assert!(first.contains("var_s0 = D_8024E874;"));
        assert!(first.contains("(*__base_D_8024E794) = var_s0;"));
        assert!(first.contains("var_s0 * 1317"));
        assert!(!first.contains("/*__repair_loop_weight*/"));
        assert!(first.contains("++var_s0;"));
    }

    #[test]
    fn skips_when_local_is_used_after_branch() {
        let src = "\
void f(void) {
    s32 cur;
    s32 i;
    if ((cur = G1) != G2) {
        G2 = cur;
    }
    use(cur);
    for (i = 0; i < 4; i++) {
        step(i);
    }
}
";
        let res = variants(&cs(src), &cs("f"));
        assert!(res.is_empty());
    }
}
