//! Rust-only repair: when a function already assigns a pointer local from a member-pointer
//! expression (`p = ((Rec *) arg0)->m14;`) and later stores through an inline dereference of the
//! same expression (with or without a `(0, ...)` comma-operator wrapper, e.g.
//! `((0, (Rec *) ((Rec *) arg0)->m14))->m716C = 1;`), reload the existing pointer local right
//! before each such store and write through it (`p = ((Rec *) arg0)->m14; ((Rec *) p)->m716C = 1;`).
//!
//! Under IDO 5.3 / 7.1 (`-O2`), an inline dereference `((Rec *) ((Rec *) arg0)->m14)->field = k`
//! loads the pointer into a fresh temporary register (`$t0`), shifting subsequent temporaries
//! (`$t0 -> $t1`), whereas reloading into the already-allocated pointer local keeps the reload in
//! `$v0`.
//!
//! Case: `func_802B28E4` (108 insns, Aero Fighters Assault, `ido-5.3` / `ido-7.1 -O2 -mips2 -G 0`):
//! reloading `m14` before the `m716C = 1` and `m716D = 0x64` stores (stripping the `(0, ...)`
//! wrapper on `m716C`) improved 110 -> 70 under `ido-7.1` and matched byte-identically (score 0)
//! under `ido-5.3`.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, rstrip, slice};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "field_pointer_local_reload",
    families: &["field_pointer_local_reload"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "field_pointer_local_reload";

fn to_string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn normalize_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_ident = false;
    let mut pending_space = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            pending_space = true;
            continue;
        }
        let cur_ident = is_ident_char(ch);
        if pending_space && prev_ident && cur_ident {
            out.push(' ');
        }
        out.push(ch);
        prev_ident = cur_ident;
        pending_space = false;
    }
    out
}

/// Strip matching outermost balanced parentheses around `s`.
fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if !t.starts_with('(') || !t.ends_with(')') {
            return t;
        }
        let mut depth = 0usize;
        let mut wraps_all = true;
        for (idx, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && idx + 1 < t.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            s = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

/// If `s` (after stripping outer parens) is a comma-operator fence `0, <rest>` at top level,
/// return `<rest>`.
fn strip_zero_comma_fence(s: &str) -> &str {
    let t = strip_outer_parens(s);
    let mut depth = 0usize;
    let mut comma_pos = None;
    for (idx, ch) in t.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                comma_pos = Some(idx);
                break;
            }
            _ => {}
        }
    }
    if let Some(pos) = comma_pos {
        let left = strip_outer_parens(&t[..pos]);
        if left == "0" {
            return strip_outer_parens(&t[pos + 1..]);
        }
    }
    t
}

/// If `s` starts with a C cast `(<type>) <inner>` where `<type>` ends with `*`,
/// return `Some((cast_with_parens, inner))`.
fn split_leading_pointer_cast(s: &str) -> Option<(&str, &str)> {
    let t = strip_outer_parens(s);
    if !t.starts_with('(') {
        return None;
    }
    let mut depth = 0usize;
    let mut close = None;
    for (idx, ch) in t.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let close_idx = close?;
    let cast_inner = t[1..close_idx].trim();
    if !cast_inner.ends_with('*') {
        return None;
    }
    let rest = t[close_idx + 1..].trim();
    if rest.is_empty() {
        return None;
    }
    Some((&t[..=close_idx], rest))
}

/// Find the last top-level `->` in `lhs` (not inside `(...)` or `[...]`).
fn split_last_arrow(lhs: &str) -> Option<(&str, &str)> {
    let bytes = lhs.as_bytes();
    let mut depth_p = 0usize;
    let mut depth_b = 0usize;
    let mut last_arrow = None;
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        match bytes[i] {
            b'(' => depth_p += 1,
            b')' => depth_p = depth_p.saturating_sub(1),
            b'[' => depth_b += 1,
            b']' => depth_b = depth_b.saturating_sub(1),
            b'-' if bytes[i + 1] == b'>' && depth_p == 0 && depth_b == 0 => {
                last_arrow = Some(i);
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    let pos = last_arrow?;
    let base = lhs[..pos].trim();
    let field = lhs[pos + 2..].trim();
    if base.is_empty() || field.is_empty() || !field.chars().all(is_ident_char) {
        return None;
    }
    Some((base, field))
}

/// True if `expr` looks like a pure member-pointer load (contains `->`, no function call).
fn is_pure_field_expr(expr: &str) -> bool {
    if !expr.contains("->") || expr.contains(';') {
        return false;
    }
    // Reject function calls like `foo(...)`.
    let chars: Vec<char> = expr.chars().collect();
    for i in 1..chars.len() {
        if chars[i] == '(' {
            let mut j = i - 1;
            while j > 0 && chars[j].is_whitespace() {
                j -= 1;
            }
            if is_ident_char(chars[j]) {
                return false;
            }
        }
    }
    true
}

/// True if `local` appears as a standalone variable reference (not preceded by `->` or `.`)
/// in `text`.
fn has_local_read(text: &str, local: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let needle: Vec<char> = local.chars().collect();
    if needle.is_empty() || chars.len() < needle.len() {
        return false;
    }
    for i in 0..=chars.len() - needle.len() {
        if chars[i..i + needle.len()] != needle[..] {
            continue;
        }
        if i > 0 && is_ident_char(chars[i - 1]) {
            continue;
        }
        let end = i + needle.len();
        if end < chars.len() && is_ident_char(chars[end]) {
            continue;
        }
        // Ignore member names after `->` or `.`.
        let mut prev = i;
        while prev > 0 && chars[prev - 1].is_whitespace() {
            prev -= 1;
        }
        if prev > 0 && chars[prev - 1] == '.' {
            continue;
        }
        if prev >= 2 && chars[prev - 2] == '-' && chars[prev - 1] == '>' {
            continue;
        }
        return true;
    }
    false
}

struct SeedAssign {
    local: String,
    norm_expr: String,
    raw_expr: String,
}

struct StoreSite {
    start: usize,
    end: usize,
    cast: Option<String>,
    field: String,
    rhs: String,
}

/// Find statement-level `<local> = <field_expr>;` assignments in the function body.
fn find_seed_assigns(clean: &[char], source: &[char], body_start: usize, body_end: usize) -> Vec<SeedAssign> {
    let pat = re(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*=\s*");
    let mut out = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    for m in finditer(&pat, clean, body_start, body_end) {
        let start = m[0].unwrap();
        let before = rstrip(slice(clean, body_start.saturating_sub(1), start));
        if !matches!(before.last(), Some(';' | '{' | '}')) {
            continue;
        }
        let eq_end = m[1].unwrap();
        // Exclude `==`
        if eq_end < body_end && clean[eq_end] == '=' {
            continue;
        }
        let local = to_string(&clean[m[2].unwrap()..m[3].unwrap()]);
        let mut p = eq_end;
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut semi = None;
        while p < body_end {
            match clean[p] {
                '(' => paren += 1,
                ')' => {
                    if paren == 0 {
                        break;
                    }
                    paren -= 1;
                }
                '[' => bracket += 1,
                ']' => {
                    if bracket == 0 {
                        break;
                    }
                    bracket -= 1;
                }
                '{' | '}' => break,
                ';' if paren == 0 && bracket == 0 => {
                    semi = Some(p);
                    break;
                }
                _ => {}
            }
            p += 1;
        }
        let Some(semi_pos) = semi else {
            continue;
        };
        let raw_expr = to_string(&source[eq_end..semi_pos]).trim().to_string();
        if !is_pure_field_expr(&raw_expr) {
            continue;
        }
        let norm_expr = normalize_ws(strip_outer_parens(&raw_expr));
        if seen.iter().any(|(l, e)| l == &local && e == &norm_expr) {
            continue;
        }
        seen.push((local.clone(), norm_expr.clone()));
        out.push(SeedAssign {
            local,
            norm_expr,
            raw_expr,
        });
    }
    out
}

/// Split the function body into top-level/block statements `(start, end)` (inclusive of `;`)
/// and find member-store statements whose base matches `seed.norm_expr`.
fn find_store_sites(
    clean: &[char],
    source: &[char],
    body_start: usize,
    body_end: usize,
    seed: &SeedAssign,
) -> Vec<StoreSite> {
    let mut sites = Vec::new();
    let mut i = body_start;
    while i < body_end {
        while i < body_end && (clean[i].is_whitespace() || matches!(clean[i], '{' | '}' | ';')) {
            i += 1;
        }
        if i >= body_end {
            break;
        }
        let stmt_start = i;
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut eq_pos = None;
        let mut semi_pos = None;
        while i < body_end {
            match clean[i] {
                '(' => paren += 1,
                ')' => paren = paren.saturating_sub(1),
                '[' => bracket += 1,
                ']' => bracket = bracket.saturating_sub(1),
                '{' | '}' if paren == 0 && bracket == 0 => {
                    i += 1;
                    break;
                }
                '=' if paren == 0 && bracket == 0 => {
                    let prev_op = i > stmt_start
                        && matches!(
                            clean[i - 1],
                            '=' | '!' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^'
                        );
                    let next_eq = i + 1 < body_end && clean[i + 1] == '=';
                    if !prev_op && !next_eq && eq_pos.is_none() {
                        eq_pos = Some(i);
                    }
                }
                ';' if paren == 0 && bracket == 0 => {
                    semi_pos = Some(i);
                    i += 1;
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        let (Some(eq), Some(semi)) = (eq_pos, semi_pos) else {
            continue;
        };
        let lhs = to_string(&source[stmt_start..eq]).trim().to_string();
        let rhs = to_string(&source[eq + 1..semi]).trim().to_string();
        if lhs.is_empty() || rhs.is_empty() {
            continue;
        }
        let Some((base_raw, field)) = split_last_arrow(&lhs) else {
            continue;
        };
        let base_unfenced = strip_zero_comma_fence(base_raw);
        let matched = if let Some((cast, inner)) = split_leading_pointer_cast(base_unfenced) {
            if normalize_ws(strip_outer_parens(inner)) == seed.norm_expr {
                Some(Some(cast.to_string()))
            } else {
                None
            }
        } else if normalize_ws(strip_outer_parens(base_unfenced)) == seed.norm_expr {
            Some(None)
        } else {
            None
        };
        let Some(cast) = matched else {
            continue;
        };
        sites.push(StoreSite {
            start: stmt_start,
            end: semi + 1,
            cast,
            field: field.to_string(),
            rhs,
        });
    }
    sites
}

fn rewrite_sites(source: &[char], seed: &SeedAssign, sites: &[&StoreSite]) -> Vec<char> {
    let mut edits = Vec::with_capacity(sites.len());
    for site in sites {
        let line = source[..site.start]
            .iter()
            .rposition(|&c| c == '\n')
            .map_or(0, |pos| pos + 1);
        let indent: String = source[line..site.start]
            .iter()
            .take_while(|&&c| c == ' ' || c == '\t')
            .collect();
        let store_lhs = match &site.cast {
            Some(cast) => format!("({cast} {})->{}", seed.local, site.field),
            None => format!("{}->{}", seed.local, site.field),
        };
        let replacement = format!(
            "{} = {};\n{indent}{store_lhs} = {};",
            seed.local, seed.raw_expr, site.rhs
        );
        edits.push((site.start, site.end, cs(&replacement)));
    }
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_start = part.opening + 1;
    let body_end = part.end;
    let seeds = find_seed_assigns(clean, source, body_start, body_end);
    if seeds.is_empty() {
        return vec![];
    }

    let mut out = Vec::new();
    for seed in &seeds {
        let all_sites = find_store_sites(clean, source, body_start, body_end, seed);
        if all_sites.is_empty() {
            continue;
        }
        // Keep only sites after which `seed.local` is not read as a standalone variable
        // (so overwriting `seed.local` right before the store cannot clobber a live value).
        let safe_sites: Vec<&StoreSite> = all_sites
            .iter()
            .filter(|site| {
                let tail = to_string(&clean[site.end..body_end]);
                !has_local_read(&tail, &seed.local)
            })
            .collect();
        if safe_sites.is_empty() {
            continue;
        }
        // Combined variant first: rewrite all safe sites together.
        let combined = rewrite_sites(source, seed, &safe_sites);
        if combined != source && !out.iter().any(|(_, c)| *c == combined) {
            out.push((cs(FAMILY), combined));
        }
        // Individual site variants when there are multiple sites.
        if safe_sites.len() > 1 {
            for site in safe_sites.iter().take(4) {
                let cand = rewrite_sites(source, seed, &[*site]);
                if cand != source && !out.iter().any(|(_, c)| *c == cand) {
                    out.push((cs(FAMILY), cand));
                }
            }
        }
        if out.len() >= 8 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_pointer_local_reload.variants" => {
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
    fn reuses_existing_pointer_local_for_inline_and_fenced_member_stores() {
        let src = r#"typedef struct {
    char pad0[0x14];
    void *m14;
    char pad18[0x7150];
    s32 m7168;
    s8 m716C;
    s8 m716D;
} Rec;

s32 func_802B28E4(void *arg0) {
    void *m14;
    m14 = ((Rec *) arg0)->m14;
    ((Rec *) m14)->m7168 = 6;
    func_80205E0C(0, 6);
    ((0, (Rec *) ((Rec *) arg0)->m14))->m716C = 1;
    ((Rec *) ((Rec *) arg0)->m14)->m716D = 0x64;
    return 1;
}
"#;
        let out = variants(&cs(src), &cs("func_802B28E4"));
        assert!(!out.is_empty(), "expected at least one variant");
        let combined: String = out[0].1.iter().collect();
        assert!(
            combined.contains("m14 = ((Rec *) arg0)->m14;\n    ((Rec *) m14)->m716C = 1;"),
            "missing m716C reload:\n{combined}"
        );
        assert!(
            combined.contains("m14 = ((Rec *) arg0)->m14;\n    ((Rec *) m14)->m716D = 0x64;"),
            "missing m716D reload:\n{combined}"
        );
        assert!(
            !combined.contains("((0,"),
            "comma fence should be stripped:\n{combined}"
        );
    }

    #[test]
    fn skips_when_pointer_local_is_still_live_after_store() {
        let src = r#"s32 f(void *arg0) {
    void *m14;
    m14 = ((Rec *) arg0)->m14;
    ((Rec *) ((Rec *) arg0)->m14)->m716C = 1;
    use_ptr(m14);
    return 1;
}
"#;
        let out = variants(&cs(src), &cs("f"));
        assert!(out.is_empty(), "must not clobber live local m14");
    }
}
