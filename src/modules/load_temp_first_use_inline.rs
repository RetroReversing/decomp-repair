//! Rust-only repair: toggle first-use vs subsequent-use polarity between a load temporary and its
//! source memory expression in an `if` guard, optionally collapsing a dead alias chain
//! (`r = expr; temp = (cast)r;` -> `temp = expr;`) in the same step.
//!
//! ```text
//! r = *(void **)(p + 0x67AC); temp = (void *)r;      temp = *(void **)(p + 0x67AC);
//! i += 1;                                      ->    i += 1;
//! if (temp != NULL && *(u8 *)((s8 *)(*(void **)(p + 0x67AC)) + 4) == 1 && ...)
//!                                              ->    if ((*(void **)(p + 0x67AC)) != NULL && *(u8 *)((s8 *)temp + 4) == 1 && ...)
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, a 55-instruction object-lookup/spawn function in an N64
//! flight-combat game, score 15 -> 0):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): under IDO 7.1 `-O2`, when a loop
//! body loads a pointer `expr` into a local `temp` and tests it in an `if` guard before
//! dereferencing it twice:
//! - using `temp` at all 3 sites (`t, t, t`) allocates `temp=$v0, i=$v1, n=$a2` (score 25);
//! - using `temp` first and `expr` at the dereferences (`t, e, e`) shifts all three to
//!   `temp=$v1, i=$a2, n=$a3` (score 20);
//! - staging through an outer return local `r = expr; temp = (void *)r;` with `(t, e, e)` puts
//!   `r/temp=$v0, i=$v1, n=$a3` (score 15);
//! - collapsing to `temp = expr;` and using `(expr, temp, temp)` puts the loaded pointer in `$v0`,
//!   the loop counter `i` in `$a2`, and the bound `n` in `$a3` (score 0, byte-identical).
use std::collections::HashSet;

use super::csource::find;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "load_temp_first_use_inline";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 99,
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

fn is_load_expr(expr: &str) -> bool {
    let t = expr.trim();
    if t.is_empty() || t.contains(';') || t.contains(',') || t.contains('=') {
        return false;
    }
    t.contains('*') || t.contains("->") || t.contains('[')
}

/// Strip matching outer parentheses from an expression if they wrap the whole string.
fn strip_outer_parens(s: &str) -> &str {
    let mut cur = s.trim();
    while cur.starts_with('(') && cur.ends_with(')') {
        let bytes = cur.as_bytes();
        let mut depth = 0i32;
        let mut wraps = true;
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth == 0 && i + 1 < bytes.len() {
                    wraps = false;
                    break;
                }
            }
        }
        if wraps && depth == 0 {
            cur = cur[1..cur.len() - 1].trim();
        } else {
            break;
        }
    }
    cur
}

/// Parse `lhs = rhs` (without trailing `;`), returning `(decl_prefix_opt, lhs_ident, rhs_trimmed)`.
fn parse_simple_assign(stmt: &str) -> Option<(Option<&str>, &str, &str)> {
    let s = stmt.trim().strip_suffix(';')?;
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut eq_pos = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { 0 };
                let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
                if !matches!(prev, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^')
                    && next != b'='
                {
                    eq_pos = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let eq = eq_pos?;
    let lhs_raw = s[..eq].trim();
    let rhs = s[eq + 1..].trim();
    if rhs.is_empty() {
        return None;
    }
    if is_ident(lhs_raw) {
        return Some((None, lhs_raw, rhs));
    }
    // Optional declaration initializer: `void *temp = expr`
    let name_start = lhs_raw
        .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .map_or(0, |i| i + 1);
    let name = &lhs_raw[name_start..];
    let prefix = lhs_raw[..name_start].trim();
    if is_ident(name) && !prefix.is_empty() && !prefix.contains('(') && !prefix.contains('[') {
        return Some((Some(prefix), name, rhs));
    }
    None
}

/// Check if `rhs` is `ident` or `(cast)ident` (with optional whitespace/parens).
fn is_cast_or_copy_of(rhs: &str, ident: &str) -> bool {
    let r = strip_outer_parens(rhs);
    if r == ident {
        return true;
    }
    if r.starts_with('(') {
        let bytes = r.as_bytes();
        let mut depth = 0i32;
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth == 0 {
                    let rest = strip_outer_parens(&r[i + 1..]);
                    return rest == ident;
                }
            }
        }
    }
    false
}

/// Extract all standalone identifiers in `text`.
fn collect_idents(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && is_ident_char(bytes[i]) {
                i += 1;
            }
            out.insert(text[start..i].to_string());
        } else {
            i += 1;
        }
    }
    out
}

/// Check if a skipped statement between the load assignment and the `if` is safe (e.g. `i += 1;`
/// or `i++;`) and does not modify `temp` or any identifier appearing in `expr_idents`.
fn is_safe_intervening_stmt(line: &str, temp: &str, expr_idents: &HashSet<String>) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return true;
    }
    if !t.ends_with(';') || t.contains('{') || t.contains('}') {
        return false;
    }
    let body = t[..t.len() - 1].trim();
    // Allow `var += ...`, `var -= ...`, `var++`, `++var`, `var--`, `--var`, or simple `var = ...`
    let lhs = if let Some(rest) = body.strip_suffix("++").or_else(|| body.strip_suffix("--")) {
        rest.trim()
    } else if let Some(rest) = body.strip_prefix("++").or_else(|| body.strip_prefix("--")) {
        rest.trim()
    } else if let Some(pos) = body.find('=') {
        let left = body[..pos].trim();
        left.trim_end_matches(|c| matches!(c, '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '<' | '>'))
            .trim()
    } else {
        return false;
    };
    is_ident(lhs) && lhs != temp && !expr_idents.contains(lhs)
}

#[derive(Clone, Debug)]
struct LoadSite {
    start_line: usize,
    end_line: usize, // inclusive
    indent: String,
    decl_prefix: Option<String>,
    temp: String,
    expr: String,
    was_chain: bool,
}

fn parse_load_site(lines: &[&str], idx: usize) -> Option<LoadSite> {
    let line = lines[idx];
    let trimmed = line.trim();
    let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();

    // Case 1a: single-line chain `r = <load_expr>; temp = (cast)r;`
    let parts: Vec<&str> = trimmed.split(';').filter(|p| !p.trim().is_empty()).collect();
    if parts.len() == 2 && trimmed.ends_with(';') {
        let s1 = format!("{};", parts[0].trim());
        let s2 = format!("{};", parts[1].trim());
        if let (Some((None, r_var, expr)), Some((decl_p, temp_var, rhs2))) =
            (parse_simple_assign(&s1), parse_simple_assign(&s2))
        {
            if r_var != temp_var && is_load_expr(expr) && is_cast_or_copy_of(rhs2, r_var) {
                return Some(LoadSite {
                    start_line: idx,
                    end_line: idx,
                    indent,
                    decl_prefix: decl_p.map(|s| s.to_string()),
                    temp: temp_var.to_string(),
                    expr: strip_outer_parens(expr).to_string(),
                    was_chain: true,
                });
            }
        }
    }

    if parts.len() != 1 || !trimmed.ends_with(';') {
        return None;
    }

    let (decl1, var1, rhs1) = parse_simple_assign(trimmed)?;
    if !is_load_expr(rhs1) {
        return None;
    }

    // Case 1b: two-line chain `r = <load_expr>;\n temp = (cast)r;`
    if decl1.is_none() && idx + 1 < lines.len() {
        let next_trim = lines[idx + 1].trim();
        if let Some((decl2, var2, rhs2)) = parse_simple_assign(next_trim) {
            if var1 != var2 && is_cast_or_copy_of(rhs2, var1) {
                return Some(LoadSite {
                    start_line: idx,
                    end_line: idx + 1,
                    indent,
                    decl_prefix: decl2.map(|s| s.to_string()),
                    temp: var2.to_string(),
                    expr: strip_outer_parens(rhs1).to_string(),
                    was_chain: true,
                });
            }
        }
    }

    // Case 2: single load assignment `temp = <load_expr>;` or `T temp = <load_expr>;`
    Some(LoadSite {
        start_line: idx,
        end_line: idx,
        indent,
        decl_prefix: decl1.map(|s| s.to_string()),
        temp: var1.to_string(),
        expr: strip_outer_parens(rhs1).to_string(),
        was_chain: false,
    })
}

/// Find the byte range `(open_paren + 1, close_paren)` of `if (...)` on a line.
fn find_if_cond_span(line: &str) -> Option<(usize, usize)> {
    let bytes = line.as_bytes();
    let trimmed_start = line.len() - line.trim_start().len();
    let rest = &line[trimmed_start..];
    let after_if = rest.strip_prefix("if")?;
    if after_if.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let rel_open = after_if.find('(')?;
    let open = trimmed_start + 2 + rel_open;
    let mut depth = 0i32;
    for (i, &b) in bytes[open..].iter().enumerate() {
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth -= 1;
            if depth == 0 {
                return Some((open + 1, open + i));
            }
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OccKind {
    Temp,
    Expr,
}

#[derive(Clone, Debug)]
struct Occ {
    start: usize,
    end: usize,
    kind: OccKind,
}

/// Find all non-overlapping occurrences of `temp` and `expr` (or `(expr)`) inside `cond`.
fn find_occurrences(cond: &str, temp: &str, expr: &str) -> Vec<Occ> {
    let mut occs = Vec::new();
    let bytes = cond.as_bytes();
    let paren_expr = format!("({})", expr);
    let mut i = 0;
    while i < bytes.len() {
        // Match `(expr)` first (longest match)
        if cond[i..].starts_with(&paren_expr) {
            occs.push(Occ {
                start: i,
                end: i + paren_expr.len(),
                kind: OccKind::Expr,
            });
            i += paren_expr.len();
            continue;
        }
        // Match bare `expr`
        if cond[i..].starts_with(expr) {
            occs.push(Occ {
                start: i,
                end: i + expr.len(),
                kind: OccKind::Expr,
            });
            i += expr.len();
            continue;
        }
        // Match standalone identifier `temp` (skipping `.temp` and `->temp`)
        if cond[i..].starts_with(temp) {
            let before_ok = i == 0 || !is_ident_char(bytes[i - 1]);
            let after_idx = i + temp.len();
            let after_ok = after_idx == bytes.len() || !is_ident_char(bytes[after_idx]);
            let member_access = (i >= 1 && bytes[i - 1] == b'.')
                || (i >= 2 && bytes[i - 2] == b'-' && bytes[i - 1] == b'>');
            if before_ok && after_ok && !member_access {
                occs.push(Occ {
                    start: i,
                    end: after_idx,
                    kind: OccKind::Temp,
                });
                i = after_idx;
                continue;
            }
        }
        i += 1;
    }
    occs
}

fn rewrite_cond(cond: &str, occs: &[Occ], temp: &str, paren_expr: &str, mode: &[bool]) -> String {
    // mode[k] == true => use paren_expr, false => use temp
    let mut out = String::with_capacity(cond.len() + 32);
    let mut pos = 0;
    for (k, occ) in occs.iter().enumerate() {
        out.push_str(&cond[pos..occ.start]);
        if mode[k] {
            out.push_str(paren_expr);
        } else {
            out.push_str(temp);
        }
        pos = occ.end;
    }
    out.push_str(&cond[pos..]);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else {
        return Vec::new();
    };
    let prefix: String = source[..start].iter().collect();
    let body: String = source[start..end].iter().collect();
    let suffix: String = source[end..].iter().collect();

    let lines: Vec<&str> = body.split('\n').collect();
    let mut results: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(body.clone());

    for idx in 0..lines.len() {
        let Some(site) = parse_load_site(&lines, idx) else {
            continue;
        };
        let expr_idents = collect_idents(&site.expr);

        // Scan ahead up to 4 lines for an `if (...)` guard.
        let mut if_line_idx = None;
        for j in (site.end_line + 1)..lines.len().min(site.end_line + 6) {
            if find_if_cond_span(lines[j]).is_some() {
                if_line_idx = Some(j);
                break;
            }
            if !is_safe_intervening_stmt(lines[j], &site.temp, &expr_idents) {
                break;
            }
        }
        let Some(if_idx) = if_line_idx else {
            continue;
        };
        let Some((c_start, c_end)) = find_if_cond_span(lines[if_idx]) else {
            continue;
        };
        let cond = &lines[if_idx][c_start..c_end];
        let occs = find_occurrences(cond, &site.temp, &site.expr);
        if occs.len() < 2 {
            continue;
        }

        let paren_expr = format!("({})", site.expr);
        let collapsed_assign = match &site.decl_prefix {
            Some(dp) => format!("{}{} {} = {};", site.indent, dp, site.temp, site.expr),
            None => format!("{}{} = {};", site.indent, site.temp, site.expr),
        };

        // Emit three polarity patterns:
        // 1. (expr, temp, temp, ...) — inline load at first check, keep temp for subsequent derefs
        // 2. (temp, expr, expr, ...) — use temp at first check, inline load for subsequent derefs
        // 3. (temp, temp, temp, ...) — use temp everywhere (useful when collapsing an alias chain)
        let n = occs.len();
        let mut patterns: Vec<Vec<bool>> = Vec::new();
        let mut first_expr = vec![false; n];
        first_expr[0] = true;
        patterns.push(first_expr);

        let mut rest_expr = vec![true; n];
        rest_expr[0] = false;
        patterns.push(rest_expr);

        if site.was_chain || occs.iter().any(|o| o.kind == OccKind::Expr) {
            patterns.push(vec![false; n]);
        }

        for pat in patterns {
            let new_cond = rewrite_cond(cond, &occs, &site.temp, &paren_expr, &pat);
            let mut new_if = String::with_capacity(lines[if_idx].len() + 32);
            new_if.push_str(&lines[if_idx][..c_start]);
            new_if.push_str(&new_cond);
            new_if.push_str(&lines[if_idx][c_end..]);

            let mut out_lines: Vec<String> = Vec::with_capacity(lines.len());
            for (li, &l) in lines.iter().enumerate() {
                if li == site.start_line {
                    if site.was_chain {
                        out_lines.push(collapsed_assign.clone());
                    } else {
                        out_lines.push(l.to_string());
                    }
                } else if li > site.start_line && li <= site.end_line {
                    // Dropped second line of a two-line alias chain
                    continue;
                } else if li == if_idx {
                    out_lines.push(new_if.clone());
                } else {
                    out_lines.push(l.to_string());
                }
            }
            let cand_body = out_lines.join("\n");
            if seen.insert(cand_body.clone()) {
                results.push(cand_body);
                if results.len() >= LIMIT {
                    break;
                }
            }
        }
        if results.len() >= LIMIT {
            break;
        }
    }

    let fam = cs(FAMILY);
    results
        .into_iter()
        .take(LIMIT)
        .map(|b| {
            let mut full = String::with_capacity(prefix.len() + b.len() + suffix.len());
            full.push_str(&prefix);
            full.push_str(&b);
            full.push_str(&suffix);
            (fam.clone(), cs(&full))
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "load_temp_first_use_inline.variants" => {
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
    fn collapses_alias_chain_and_inlines_first_use() {
        let src = "\
void *alloc_item(void *, void *, s32, void *, void *);
void init_item(void *, s32);
extern s32 g_tbl;

void *find_or_alloc(void *arg0, s32 arg1) {
    s32 i;
    void *r;

    i = 0;
    if ((*(u8 *)((s8 *)arg0 + 0x67BC)) > 0) {
        u8 *p;
        do { p = arg0; } while (0);
        for (;;) {
            void *temp;
            r = *(void **)(p + 0x67AC); temp=(void *)r;
            i += 1;
            if (temp != NULL && *(u8 *)((s8 *)(*(void **)(p + 0x67AC)) + 4) == 1 && *(s32 *)(*(void **)(p + 0x67AC)) == arg1) {
                return NULL;
            }
            p += 4;
            if (i < (*(u8 *)((s8 *)arg0 + 0x67BC))) {
                continue;
            }
            break;
        }
    }
    r = alloc_item((s8 *)arg0 + 0x67AC, (s8 *)arg0 + 0x67BC, 4, (s8 *)arg0 + 0x67BD, &g_tbl);
    return r;
}
";
        let out = variants(&cs(src), &cs("find_or_alloc"));
        assert!(
            out.iter().any(|(fam, cand)| {
                let fam_s: String = fam.iter().collect();
                let cand_s: String = cand.iter().collect();
                fam_s == FAMILY
                    && cand_s.contains("temp = *(void **)(p + 0x67AC);")
                    && !cand_s.contains("r = *(void **)(p + 0x67AC);")
                    && cand_s.contains(
                        "if ((*(void **)(p + 0x67AC)) != NULL && *(u8 *)((s8 *)temp + 4) == 1 && *(s32 *)temp == arg1)"
                    )
            }),
            "expected collapsed (expr, temp, temp) variant, got {} candidates",
            out.len()
        );
    }

    #[test]
    fn toggles_plain_temp_first_use_in_if_guard() {
        let src = "\
void *scan(void *arg0, s32 arg1) {
    s32 i = 0;
    u8 *p = (u8 *)arg0;
    for (;;) {
        void *temp = *(void **)(p + 0x67AC);
        i += 1;
        if (temp != NULL && *(u8 *)((s8 *)temp + 4) == 1 && *(s32 *)temp == arg1) {
            return NULL;
        }
        p += 4;
        if (i >= 4) break;
    }
    return NULL;
}
";
        let out = variants(&cs(src), &cs("scan"));
        assert!(
            out.iter().any(|(_, cand)| {
                let cand_s: String = cand.iter().collect();
                cand_s.contains(
                    "if ((*(void **)(p + 0x67AC)) != NULL && *(u8 *)((s8 *)temp + 4) == 1 && *(s32 *)temp == arg1)"
                )
            }),
            "expected first-use inline variant, got {} candidates",
            out.len()
        );
    }

    #[test]
    fn skips_when_intervening_stmt_mutates_load_base() {
        let src = "\
void *scan(void *arg0, s32 arg1) {
    u8 *p = (u8 *)arg0;
    void *temp = *(void **)(p + 0x67AC);
    p += 4;
    if (temp != NULL && *(s32 *)temp == arg1) {
        return NULL;
    }
    return NULL;
}
";
        let out = variants(&cs(src), &cs("scan"));
        assert!(out.is_empty(), "must not inline across p += 4: got {}", out.len());
    }
}
