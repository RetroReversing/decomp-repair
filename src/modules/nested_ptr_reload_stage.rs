//! Rust-only repair: stage repeated inline nested pointer-field reloads
//! (`(*(T **)((s8 *)base + OFF))`) used as base pointers with offsets into a
//! shared `void *` local assigned immediately before each selected statement.
//!
//! ```text
//! s32 f(void *arg0) {                                s32 f(void *arg0) {
//!     s32 __repair_unused_frame_2;                       s32 __repair_unused_frame_2;
//!     s32 __repair_unused_frame_3;                       void *__ptr_reload_0;
//!     ...                                                ...
//!     (*(s32 *)((s8 *)(*(s32 **)((s8 *)arg0 + 0x70)) ->  __ptr_reload_0 = *(void **)((s8 *)arg0 + 0x70);
//!               + 0x7168)) = 5;                          (*(s32 *)((s8 *)__ptr_reload_0 + 0x7168)) = 5;
//!     copy_matrix((s8 *)(*(s32 **)((s8 *)arg0 + 0x70))   __ptr_reload_0 = *(void **)((s8 *)arg0 + 0x70);
//!                 + 0x4DD4, sp48);                       copy_matrix((s8 *)__ptr_reload_0 + 0x4DD4, sp48);
//! }                                                  }
//! ```
//!
//! Why (N64 IDO 5.3 / 7.1 `-O2 -mips2 -G 0`, `func_802C9734` in Aero Fighters Assault):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): when a nested pointer
//! dereference `*(T **)((s8 *)arg0 + 0x70)` is written inline inside a store or call
//! argument offset expression, IDO allocates a fresh `$tN` / `$a0` temporary (`$t8`, `$a0`),
//! shifting later temporary register allocation (e.g. a subsequent struct copy). Staging
//! the reload through a declared `void *` local right before the statement causes IDO to
//! allocate `$v0` for the reloaded pointer. When the function already carries an unused
//! frame filler (`__repair_unused_frame_N`), replacing one filler slot with the local
//! preserves the exact stack frame size and local offsets. On `func_802C9734` this took
//! `ido-7.1` from 100 to 95 and `ido-5.3` from 105 directly to 0.
use std::collections::{BTreeMap, HashSet};

use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "nested_ptr_reload_stage";
const LIMIT: usize = 12;
const LOCAL_NAME: &str = "__ptr_reload_0";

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

fn find_matching_paren(bytes: &[u8], open: usize) -> Option<usize> {
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    let mut depth = 0usize;
    for (i, &b) in bytes.iter().enumerate().skip(open) {
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Parse a pointer-field dereference starting at `start` in `line`, such as:
///   `(*(s32 **)((s8 *)arg0 + 0x70))`
///   `*(void **)((u8 *)arg0 + 0x70)`
/// Returns `(end_exclusive, inner_addr_expr)` where `inner_addr_expr` is e.g. `((s8 *)arg0 + 0x70)`.
fn parse_ptr_field_deref(line: &str, start: usize) -> Option<(usize, String)> {
    let bytes = line.as_bytes();
    let (wrapped, mut i) = if bytes.get(start) == Some(&b'(') {
        let close = find_matching_paren(bytes, start)?;
        // Must start with `(*(` inside the outer parens.
        let inner = line[start + 1..close].trim_start();
        if !inner.starts_with('*') {
            return None;
        }
        (Some(close), start + 1)
    } else if bytes.get(start) == Some(&b'*') {
        (None, start)
    } else {
        return None;
    };

    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if bytes.get(i) != Some(&b'*') {
        return None;
    }
    i += 1;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    // Expect `(TYPE **)`
    let cast_open = i;
    let cast_close = find_matching_paren(bytes, cast_open)?;
    let cast_inner = line[cast_open + 1..cast_close].trim();
    if !cast_inner.ends_with("**") {
        return None;
    }
    let base_ty = cast_inner[..cast_inner.len() - 2].trim();
    if base_ty.is_empty() || base_ty.contains('(') || base_ty.contains(')') {
        return None;
    }
    i = cast_close + 1;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    // Expect `((s8 *)base + OFF)` or `(base + OFF)`
    let addr_open = i;
    let addr_close = find_matching_paren(bytes, addr_open)?;
    let addr_expr = line[addr_open..=addr_close].trim();
    if !addr_expr.contains('+') {
        return None;
    }
    // Avoid side effects inside the address expression.
    if addr_expr.contains("++")
        || addr_expr.contains("--")
        || addr_expr.contains('=')
        || addr_expr.contains(',')
    {
        return None;
    }

    let end = if let Some(close) = wrapped {
        // Ensure nothing follows `addr_close` inside the outer parens.
        if !line[addr_close + 1..close].trim().is_empty() {
            return None;
        }
        close + 1
    } else {
        addr_close + 1
    };

    Some((end, addr_expr.to_string()))
}

#[derive(Clone)]
struct UseSite {
    line_idx: usize,
    span_start: usize,
    span_end: usize,
    addr_expr: String,
}

/// Find lines in `body_lines` that use a nested pointer-field dereference as the base
/// of a byte-offset expression `(s8 *)DEREF + ...` or `(u8 *)DEREF + ...`.
fn find_offset_use_sites(body_lines: &[String]) -> BTreeMap<String, Vec<UseSite>> {
    let mut by_addr: BTreeMap<String, Vec<UseSite>> = BTreeMap::new();
    for (idx, line) in body_lines.iter().enumerate() {
        let t = line.trim();
        if t.is_empty()
            || !t.ends_with(';')
            || t.starts_with("if ")
            || t.starts_with("if(")
            || t.starts_with("else")
            || t.starts_with("for ")
            || t.starts_with("for(")
            || t.starts_with("while ")
            || t.starts_with("while(")
            || t.starts_with("switch ")
            || t.starts_with("switch(")
            || t.starts_with("return")
            || t.starts_with("//")
            || t.starts_with("/*")
        {
            continue;
        }
        let bytes = line.as_bytes();
        // Scan for `(s8 *)` or `(u8 *)` followed immediately by a pointer-field dereference and `+`.
        for cast in ["(s8 *)", "(u8 *)", "(char *)"] {
            let mut search_from = 0usize;
            while let Some(rel) = line[search_from..].find(cast) {
                let cast_pos = search_from + rel;
                let mut pos = cast_pos + cast.len();
                while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                    pos += 1;
                }
                if let Some((end, addr_expr)) = parse_ptr_field_deref(line, pos) {
                    let after = line[end..].trim_start();
                    if after.starts_with('+') {
                        let sites = by_addr.entry(addr_expr.clone()).or_default();
                        if !sites.iter().any(|s| s.line_idx == idx) {
                            sites.push(UseSite {
                                line_idx: idx,
                                span_start: pos,
                                span_end: end,
                                addr_expr,
                            });
                        }
                    }
                    search_from = end;
                } else {
                    search_from = pos;
                }
            }
        }
    }
    by_addr
}

fn is_unused_frame_filler(decl_line: &str) -> bool {
    let t = decl_line.trim();
    t.contains("__repair_unused_frame_") && t.ends_with(';') && !t.contains('=')
}

fn build_decls(decl_lines: &[String], decl_indent: &str, replace_filler: bool) -> Option<String> {
    let new_decl = format!("{decl_indent}void *{LOCAL_NAME};\n");
    if replace_filler {
        // Replace the last unused frame filler so surrounding stack slots stay in place.
        let filler_idx = decl_lines.iter().rposition(|l| is_unused_frame_filler(l))?;
        let mut out = decl_lines.to_vec();
        out[filler_idx] = new_decl;
        Some(out.concat())
    } else {
        let mut out = decl_lines.to_vec();
        out.push(new_decl);
        Some(out.concat())
    }
}

fn apply_subset(body_lines: &[String], sites: &[&UseSite]) -> String {
    let mut edits_by_line: BTreeMap<usize, &UseSite> = BTreeMap::new();
    for s in sites {
        edits_by_line.insert(s.line_idx, *s);
    }
    let mut out = String::new();
    for (idx, line) in body_lines.iter().enumerate() {
        if let Some(site) = edits_by_line.get(&idx) {
            let indent: String = line
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            out.push_str(&format!(
                "{indent}{LOCAL_NAME} = *(void **){};\n",
                site.addr_expr
            ));
            out.push_str(&line[..site.span_start]);
            out.push_str(LOCAL_NAME);
            out.push_str(&line[site.span_end..]);
        } else {
            out.push_str(line);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else {
        return vec![];
    };
    let body: String = source[s..e].iter().collect();
    if body.contains(LOCAL_NAME) {
        return vec![];
    }
    let Some((lines, a, b)) = declaration_block(&body) else {
        return vec![];
    };
    let decl_lines = &lines[a..b];
    if decl_lines.is_empty() {
        return vec![];
    }
    let prefix: String = lines[..a].concat();
    let body_lines = &lines[b..];
    let decl_indent: String = decl_lines[0]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();

    let by_addr = find_offset_use_sites(body_lines);
    let mut groups: Vec<(String, Vec<UseSite>)> = by_addr
        .into_iter()
        .filter(|(_, sites)| sites.len() >= 2)
        .collect();
    if groups.is_empty() {
        return vec![];
    }
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()));

    let has_filler = decl_lines.iter().any(|l| is_unused_frame_filler(l));
    let mut decl_variants: Vec<String> = Vec::new();
    if has_filler {
        if let Some(d) = build_decls(decl_lines, &decl_indent, true) {
            decl_variants.push(d);
        }
    }
    if let Some(d) = build_decls(decl_lines, &decl_indent, false) {
        decl_variants.push(d);
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push_cand = |decls: &str, new_suffix: String| {
        if out.len() >= LIMIT {
            return;
        }
        let new_body = format!("{prefix}{decls}{new_suffix}");
        if new_body != body && seen.insert(new_body.clone()) {
            let mut t: Vec<char> = source[..s].to_vec();
            t.extend(new_body.chars());
            t.extend_from_slice(&source[e..]);
            out.push((cs(FAMILY), t));
        }
    };

    for (_, sites) in &groups {
        let cap = sites.len().min(4);
        let active: Vec<&UseSite> = sites[..cap].iter().collect();

        // Build subset list: all sites, then pairs (when cap >= 3), then individual sites.
        let mut subsets: Vec<Vec<&UseSite>> = Vec::new();
        subsets.push(active.clone());
        if cap >= 3 {
            for i in 0..cap {
                for j in (i + 1)..cap {
                    subsets.push(vec![active[i], active[j]]);
                }
            }
        }
        for site in &active {
            subsets.push(vec![*site]);
        }

        // Prefer frame-preserving filler replacement first across all subsets, then plain append.
        for decls in &decl_variants {
            for subset in &subsets {
                let new_suffix = apply_subset(body_lines, subset);
                push_cand(decls, new_suffix);
            }
        }
    }

    // Keep helper used so compiler never warns if simplified later.
    let _ = is_ident(LOCAL_NAME);

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_ptr_reload_stage.variants" => {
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
    fn stages_repeated_nested_ptr_reloads_replacing_unused_frame_filler() {
        let src = "\
s32 func_802C9734(void *arg0, void *arg1) {
    f32 sp48[16];
    s32 __repair_unused_frame_2;
    s32 __repair_unused_frame_3;
    f32 fv;

    (*(s32 *)((s8 *)(*(s32 **)((s8 *)arg0 + 0x70)) + 0x7168)) = 5;
    copy_matrix((s8 *)(*(s32 **)((s8 *)arg0 + 0x70)) + 0x4DD4, sp48);
    func_803036F8((s8 *)(*(s32 **)((s8 *)arg0 + 0x70)) + 0x6B8, 0x17, fv);
    return 1;
}
";
        let res = variants(&cs(src), &cs("func_802C9734"));
        assert!(!res.is_empty());
        assert!(res.iter().all(|(f, _)| f.iter().collect::<String>() == FAMILY));

        // First variant stages all 3 sites and replaces __repair_unused_frame_3.
        let v0: String = res[0].1.iter().collect();
        assert!(v0.contains("    s32 __repair_unused_frame_2;\n"));
        assert!(!v0.contains("__repair_unused_frame_3"));
        assert!(v0.contains("    void *__ptr_reload_0;\n"));
        assert_eq!(
            v0.matches("__ptr_reload_0 = *(void **)((s8 *)arg0 + 0x70);").count(),
            3,
            "{v0}"
        );

        // Second variant stages the first two sites (0x7168 store + copy_matrix) while keeping 0x6B8 inline.
        let v1: String = res[1].1.iter().collect();
        assert_eq!(
            v1.matches("__ptr_reload_0 = *(void **)((s8 *)arg0 + 0x70);").count(),
            2,
            "{v1}"
        );
        assert!(v1.contains("(*(s32 *)((s8 *)__ptr_reload_0 + 0x7168)) = 5;"));
        assert!(v1.contains("copy_matrix((s8 *)__ptr_reload_0 + 0x4DD4, sp48);"));
        assert!(v1.contains("func_803036F8((s8 *)(*(s32 **)((s8 *)arg0 + 0x70)) + 0x6B8, 0x17, fv);"));
    }

    #[test]
    fn skips_single_site_or_already_staged() {
        let src = "\
s32 f(void *arg0) {
    s32 x;
    (*(s32 *)((s8 *)(*(s32 **)((s8 *)arg0 + 0x70)) + 0x7168)) = 5;
    return 1;
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
