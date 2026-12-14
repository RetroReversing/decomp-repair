//! Rust-only repair: eliminate a local pointer/value temporary that is assigned
//! once (`tmp = rhs;`), stored into a struct field (`p->field = tmp;`), and
//! otherwise only tested in a null/zero guard (`if (tmp != NULL)` etc.).
//!
//! Under IDO 5.3 `-O2`, holding `b->next` in a named local variable forces uopt
//! to allocate a global register (`$a0`) and stack slot for it instead of using
//! an expression temporary (`$t1`), shifting every subsequent `$t` register.
//! Rewriting `p->field = rhs; ... if (p->field != NULL)` drops the local so
//! uopt CSEs `p->field` into `$t1`, and hoisting `p->field = rhs;` above an
//! immediately preceding independent `p->other = val;` store enables the
//! enclosing `beql` delay-slot fill and loop-invariant constant hoisting
//! (`77 -> 0` on `func_802C65D8` in `aero-fighters-assaul` under `ido-5.3 -O2`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stored_field_null_check_inline",
    families: &[
        "stored_field_null_check_inline",
        "stored_field_null_check_inline_hoist_store",
    ],
    needs: &["source", "name"],
    order: 76,
    lanes: &["draft", "beam", "local"],
    archs: &["any"],
    directives: false,
    sdk: false,
};

const FAMILY_PLAIN: &str = "stored_field_null_check_inline";
const FAMILY_HOIST: &str = "stored_field_null_check_inline_hoist_store";
const MAX_CHILDREN: usize = 8;

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn esc_str(s: &str) -> String {
    escape(&cs(s)).iter().collect()
}

fn line_bounds(clean: &[char], start: usize, end: usize) -> (usize, usize) {
    let mut ls = start;
    while ls > 0 && clean[ls - 1] != '\n' {
        ls -= 1;
    }
    let mut le = end;
    while le < clean.len() && clean[le] != '\n' {
        le += 1;
    }
    if le < clean.len() && clean[le] == '\n' {
        le += 1;
    }
    (ls, le)
}

fn is_whitespace_only(slice: &[char]) -> bool {
    slice.iter().all(|c| c.is_whitespace())
}

fn is_member_access(chars: &[char], pos: usize) -> bool {
    let mut i = pos;
    while i > 0 && chars[i - 1].is_whitespace() {
        i -= 1;
    }
    if i >= 1 && chars[i - 1] == '.' {
        return true;
    }
    if i >= 2 && chars[i - 2] == '-' && chars[i - 1] == '>' {
        return true;
    }
    false
}

fn contains_ident(haystack: &str, ident: &str) -> bool {
    let pat = re(&format!(r"\b{}\b", esc_str(ident)));
    let h = cs(haystack);
    finditer(&pat, &h, 0, h.len())
        .into_iter()
        .any(|m| m[0].is_some_and(|pos| !is_member_access(&h, pos)))
}

fn param_span(clean: &[char], opening: usize) -> (usize, usize) {
    let mut close = opening;
    while close > 0 {
        close -= 1;
        if clean[close] == ')' {
            let mut depth = 1i32;
            let mut open = close;
            while open > 0 {
                open -= 1;
                match clean[open] {
                    ')' => depth += 1,
                    '(' => {
                        depth -= 1;
                        if depth == 0 {
                            return (open, close + 1);
                        }
                    }
                    _ => {}
                }
            }
            break;
        }
    }
    (opening, opening)
}

fn is_pure_rhs(rhs: &str) -> bool {
    let t = rhs.trim();
    if t.is_empty() || t.contains('(') || t.contains('=') || t.contains("++") || t.contains("--") {
        return false;
    }
    true
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_start = part.opening;
    let body_end = part.end;

    // Match standalone local declarations without initializers: `Type *tmp;` or `Type tmp;`
    let decl_re = re_m(&format!(
        r"^([ \t]*)(?:struct\s+)?{IDENT}(?:\s*\*+|\s+)({IDENT})\s*;"
    ));
    let decls = finditer(&decl_re, clean, body_start, body_end);
    if decls.is_empty() {
        return vec![];
    }

    // Match simple assignments `tmp = rhs;`
    let assign_re = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*([^;=\n]+);"
    ));
    // Match struct field stores `base->field = tmp;`
    let field_store_re = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*->\s*({IDENT})\s*=\s*({IDENT})\s*;"
    ));
    // Match previous independent store to another field of the same base `base->other = val;`
    let prev_store_re = re(&format!(
        r"^([ \t]*)({IDENT})\s*->\s*({IDENT})\s*=\s*([^;=\n]+);[ \t]*\n?$"
    ));

    let (p_start, p_end) = param_span(clean, body_start);
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();

    for dm in decls {
        if out.len() >= MAX_CHILDREN {
            break;
        }
        let (Some(d_start), Some(d_end)) = (dm[0], dm[1]) else {
            continue;
        };
        let tmp = to_string(group(clean, &dm, 2));
        if tmp == "return" || tmp == "else" || tmp == "break" || tmp == "continue" {
            continue;
        }

        // Count all non-member occurrences of `tmp` in the function body.
        let ident_re = re(&format!(r"\b{}\b", esc_str(&tmp)));
        let all_uses: Vec<_> = finditer(&ident_re, clean, body_start, body_end)
            .into_iter()
            .filter(|m| m[0].is_some_and(|pos| !is_member_access(clean, pos)))
            .collect();
        // Need at least: 1 decl + 1 assign + 1 field store + 1 null check = 4 uses.
        if all_uses.len() < 4 {
            continue;
        }
        // Make sure `tmp` is not also a parameter name.
        if finditer(&ident_re, clean, p_start, p_end)
            .into_iter()
            .any(|m| m[0].is_some_and(|pos| !is_member_access(clean, pos)))
        {
            continue;
        }

        // Find the single assignment `tmp = rhs;`
        let mut matching_assigns = Vec::new();
        for am in finditer(&assign_re, clean, d_end, body_end) {
            if to_string(group(clean, &am, 2)) == tmp {
                matching_assigns.push(am);
            }
        }
        if matching_assigns.len() != 1 {
            continue;
        }
        let am = &matching_assigns[0];
        let (Some(a_start), Some(a_end)) = (am[0], am[1]) else {
            continue;
        };
        let rhs = to_string(group(clean, am, 3)).trim().to_string();
        if !is_pure_rhs(&rhs) || contains_ident(&rhs, &tmp) {
            continue;
        }

        // Find the single struct field store `base->field = tmp;` after the assignment.
        let mut matching_stores = Vec::new();
        for sm in finditer(&field_store_re, clean, a_end, body_end) {
            if to_string(group(clean, &sm, 4)) == tmp {
                matching_stores.push(sm);
            }
        }
        if matching_stores.len() != 1 {
            continue;
        }
        let sm = &matching_stores[0];
        let (Some(s_start), Some(s_end)) = (sm[0], sm[1]) else {
            continue;
        };
        let s_indent = to_string(group(clean, sm, 1));
        let base = to_string(group(clean, sm, 2));
        let field = to_string(group(clean, sm, 3));
        if base == tmp || contains_ident(&rhs, &base) {
            continue;
        }
        let (Some(val_start), Some(val_end)) = (sm[8], sm[9]) else {
            continue;
        };

        // Find null/zero checks on `tmp` after the field store:
        // `if (tmp != NULL)`, `if (tmp == NULL)`, `if (tmp != 0)`, `if (tmp == 0)`,
        // `if (tmp)`, `if (!tmp)`.
        let guard_re = re(&format!(
            r"\bif\s*\(\s*!?\s*({})\s*(?:(?:!=|==)\s*(?:NULL|0)\s*)?\)",
            esc_str(&tmp)
        ));
        let guards = finditer(&guard_re, clean, s_end, body_end);
        if guards.is_empty() {
            continue;
        }

        // Verify EVERY occurrence of `tmp` in the body is accounted for by:
        // - decl (d_start..d_end)
        // - assign (a_start..a_end)
        // - field store RHS (val_start..val_end)
        // - one of the null/zero guard conditions
        let mut guard_spans: Vec<(usize, usize)> = Vec::new();
        for gm in &guards {
            if let (Some(gs), Some(ge)) = (gm[2], gm[3]) {
                guard_spans.push((gs, ge));
            }
        }
        let expected_uses = 3 + guard_spans.len();
        if all_uses.len() != expected_uses {
            continue;
        }
        let mut all_accounted = true;
        for u in &all_uses {
            let (Some(us), Some(ue)) = (u[0], u[1]) else {
                all_accounted = false;
                break;
            };
            let in_decl = us >= d_start && ue <= d_end;
            let in_assign = us >= a_start && ue <= a_end;
            let in_store = us == val_start && ue == val_end;
            let in_guard = guard_spans.iter().any(|&(gs, ge)| us == gs && ue == ge);
            if !(in_decl || in_assign || in_store || in_guard) {
                all_accounted = false;
                break;
            }
        }
        if !all_accounted {
            continue;
        }

        // Ensure `base->field` is not overwritten between the store and the last guard.
        let last_guard_start = guard_spans.last().map(|&(gs, _)| gs).unwrap_or(s_end);
        let overwrite_re = re(&format!(
            r"\b{}\s*->\s*{}\s*=[^=]",
            esc_str(&base),
            esc_str(&field)
        ));
        if !finditer(&overwrite_re, clean, s_end, last_guard_start).is_empty() {
            continue;
        }

        // Ensure no control-flow split between `tmp = rhs;` and `base->field = tmp;`
        let between_assign_store = to_string(&clean[a_end..s_start]);
        if between_assign_store.contains('{') || between_assign_store.contains('}') {
            continue;
        }

        let (dl_start, dl_end) = line_bounds(clean, d_start, d_end);
        let (al_start, al_end) = line_bounds(clean, a_start, a_end);
        if !is_whitespace_only(&clean[dl_start..d_start])
            || !is_whitespace_only(&clean[al_start..a_start])
        {
            continue;
        }
        let field_expr = format!("{base}->{field}");

        // Variant 1: plain inline (remove decl + assign, inline rhs into store, test base->field).
        let mut edits_plain: Vec<(usize, usize, Vec<char>)> = Vec::new();
        edits_plain.push((dl_start, dl_end, vec![]));
        edits_plain.push((al_start, al_end, vec![]));
        edits_plain.push((val_start, val_end, cs(&rhs)));
        for &(gs, ge) in &guard_spans {
            edits_plain.push((gs, ge, cs(&field_expr)));
        }
        edits_plain.sort_by_key(|e| e.0);
        let cand_plain = edit(source, &edits_plain);
        if cand_plain != source {
            out.push((cs(FAMILY_PLAIN), cand_plain));
        }

        // Variant 2: also hoist `base->field = rhs;` above an immediately preceding
        // independent `base->other = val;` store on the previous line.
        if out.len() < MAX_CHILDREN {
            let (sl_start, sl_end) = line_bounds(clean, s_start, s_end);
            if sl_start > al_end {
                let mut pl_start = sl_start - 1;
                while pl_start > 0 && clean[pl_start - 1] != '\n' {
                    pl_start -= 1;
                }
                let prev_line_chars = &clean[pl_start..sl_start];
                if let Some(pm) = prev_store_re.match_at(prev_line_chars, 0) {
                    let prev_base = to_string(group(prev_line_chars, &pm, 2));
                    let prev_field = to_string(group(prev_line_chars, &pm, 3));
                    let prev_val = to_string(group(prev_line_chars, &pm, 4)).trim().to_string();
                    if prev_base == base
                        && prev_field != field
                        && is_pure_rhs(&prev_val)
                        && !contains_ident(&prev_val, &base)
                        && !contains_ident(&prev_val, &tmp)
                    {
                        let prev_line_str = to_string(prev_line_chars);
                        let new_store_line = format!("{s_indent}{base}->{field} = {rhs};\n");
                        let swapped = format!("{new_store_line}{prev_line_str}");
                        let mut edits_hoist: Vec<(usize, usize, Vec<char>)> = Vec::new();
                        edits_hoist.push((dl_start, dl_end, vec![]));
                        edits_hoist.push((al_start, al_end, vec![]));
                        edits_hoist.push((pl_start, sl_end, cs(&swapped)));
                        for &(gs, ge) in &guard_spans {
                            edits_hoist.push((gs, ge, cs(&field_expr)));
                        }
                        edits_hoist.sort_by_key(|e| e.0);
                        let cand_hoist = edit(source, &edits_hoist);
                        if cand_hoist != source {
                            out.push((cs(FAMILY_HOIST), cand_hoist));
                        }
                    }
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_field_null_check_inline.variants" => {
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
    fn inlines_stored_field_temp_and_hoists_above_prev_store() {
        let src = cs(
            "typedef struct Blk { s16 magic; s16 used; u32 size; struct Blk *next; struct Blk *prev; } Blk;\n\
             void func_802C64A0(Blk **arg0);\n\
             void *func_802C65D8(Blk **arg0, u32 arg1) {\n\
                 Blk *b;\n\
                 Blk *newBlk;\n\
                 Blk *next;\n\
                 void *ret;\n\
                 arg1 = (arg1 + 0xF) & ~0xF;\n\
                 ret = NULL;\n\
                 func_802C64A0(arg0);\n\
                 b = *arg0;\n\
                 while (b != NULL) {\n\
                     if (b->used != 0 && (arg1 + 0x10) < b->size) {\n\
                         next = b->next;\n\
                         newBlk = (Blk *)((u8 *)b + arg1 + 0x10);\n\
                         newBlk->prev = b;\n\
                         newBlk->next = next;\n\
                         newBlk->size = b->size - arg1 - 0x10;\n\
                         newBlk->used = 1;\n\
                         newBlk->magic = 0x7373;\n\
                         if (next != NULL) {\n\
                             newBlk->next->prev = newBlk;\n\
                         }\n\
                         b->next = newBlk;\n\
                         b->size = arg1;\n\
                         b->used = 0;\n\
                         ret = b + 1;\n\
                         break;\n\
                     }\n\
                     b = b->next;\n\
                 }\n\
                 return ret;\n\
             }\n",
        );
        let res = variants(&src, &cs("func_802C65D8"));
        assert_eq!(res.len(), 2);
        assert_eq!(to_string(&res[0].0), FAMILY_PLAIN);
        assert_eq!(to_string(&res[1].0), FAMILY_HOIST);

        let plain = to_string(&res[0].1);
        assert!(!plain.contains("    Blk *next;"));
        assert!(!plain.contains("    next = b->next;"));
        assert!(plain.contains("newBlk->next = b->next;"));
        assert!(plain.contains("if (newBlk->next != NULL)"));

        let hoist = to_string(&res[1].1);
        let idx_next = hoist.find("newBlk->next = b->next;").unwrap();
        let idx_prev = hoist.find("newBlk->prev = b;").unwrap();
        assert!(idx_next < idx_prev);
        assert!(hoist.contains("if (newBlk->next != NULL)"));
    }

    #[test]
    fn skips_when_temp_has_extra_use_or_impure_rhs() {
        let extra_use = cs(
            "void f(Blk *b, Blk *n) {\n\
                 Blk *next;\n\
                 next = b->next;\n\
                 n->next = next;\n\
                 if (next != NULL) {\n\
                     next->prev = n;\n\
                 }\n\
             }\n",
        );
        assert!(variants(&extra_use, &cs("f")).is_empty());

        let call_rhs = cs(
            "void f(Blk *b, Blk *n) {\n\
                 Blk *next;\n\
                 next = get_next(b);\n\
                 n->next = next;\n\
                 if (next != NULL) {\n\
                     n->next->prev = n;\n\
                 }\n\
             }\n",
        );
        assert!(variants(&call_rhs, &cs("f")).is_empty());
    }
}
