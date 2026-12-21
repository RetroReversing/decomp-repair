//! Pack 2..=4 consecutive 4-byte word loads passed to a callee (staged through
//! a local `s32 tmp[N]` array, loaded inline in the argument list, or unpacked
//! as `dst.f[0], ..., dst.f[k-1]` from a local struct / staged struct copy)
//! into a by-value struct argument, updating the callee's file-scope prototype
//! when present.
//!
//! Under MIPS O32 (IDO), passing an 8..16-byte struct by value copies its words
//! into the caller's outgoing argument area (`4($sp)`, `8($sp)`, `0xC($sp)`, ...)
//! and loads `$a1..$a3` from there without allocating a local stack array.
//! Rewriting a decompiler/agent `tmp[3]` + 3-word call back into a by-value
//! struct argument eliminates the extra stack frame slots and matches the
//! outgoing copy sequence.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

const FAMILY: &str = "byval_struct_call_arg";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 122,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn line_start(buf: &[char], idx: usize) -> usize {
    let mut i = idx;
    while i > 0 && buf[i - 1] != '\n' {
        i -= 1;
    }
    i
}

fn func_def_line_start(clean: &[char], name: &[char], opening: usize) -> Option<usize> {
    let name_str = to_string(name);
    let prefix = to_string(&clean[..opening]);
    let pos = prefix.rfind(&name_str)?;
    Some(line_start(clean, pos))
}

fn parse_c_int(s: &str) -> Option<i64> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else if let Some(neg_hex) = t.strip_prefix("-0x").or_else(|| t.strip_prefix("-0X")) {
        i64::from_str_radix(neg_hex, 16).ok().map(|v| -v)
    } else {
        t.parse::<i64>().ok()
    }
}

/// Strip matching outer parentheses from a slice.
fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (i, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 < t.len() {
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

/// Parse a 4-byte word dereference of the form:
///   `*(volatile? (s32|u32|f32|int) *)((s8|u8|char *)<base> + <off>)`
/// or `*(volatile? (s32|u32|f32|int) *)<base>` (offset 0).
/// Returns `(base_expr, offset)`.
fn parse_word_deref(expr: &str) -> Option<(String, i64)> {
    let s = strip_outer_parens(expr);
    let deref_pat = re(r"^\*\s*\(\s*(?:volatile\s+)?(?:s32|u32|f32|int|unsigned\s+int)\s*\*\s*\)\s*(.+)$");
    let chars = cs(s);
    let m = deref_pat.search(&chars, 0)?;
    let inner_raw = to_string(group(&chars, &m, 1));
    let inner = strip_outer_parens(&inner_raw);
    // Try `((s8|u8|char *)<base> + <off>)`
    let add_pat = re(r"^(?:\(\s*(?:s8|u8|char)\s*\*\s*\)\s*)?(.+?)\s*\+\s*((?:0[xX][0-9a-fA-F]+|\d+))$");
    let ic = cs(inner);
    if let Some(am) = add_pat.search(&ic, 0) {
        let base_raw = to_string(group(&ic, &am, 1));
        let base = strip_outer_parens(&base_raw).to_string();
        let off = parse_c_int(&to_string(group(&ic, &am, 2)))?;
        if !base.is_empty() {
            return Some((base, off));
        }
    }
    // Plain base (offset 0)
    let cast_pat = re(r"^(?:\(\s*(?:s8|u8|char)\s*\*\s*\)\s*)?([A-Za-z_][A-Za-z0-9_]*)$");
    if let Some(cm) = cast_pat.search(&ic, 0) {
        let base = to_string(group(&ic, &cm, 1));
        return Some((base, 0));
    }
    None
}

/// Split a top-level comma-separated argument/parameter list into `(start, end)` byte/char spans
/// relative to `buf`, starting right after `(` at `lparen` and ending at `rparen`.
fn split_top_level(buf: &[char], lparen: usize, rparen: usize) -> Vec<(usize, usize)> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = lparen + 1;
    for i in (lparen + 1)..rparen {
        match buf[i] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < rparen || !parts.is_empty() {
        parts.push((start, rparen));
    }
    parts
}

/// Find the matching `)` for `(` at `lparen`.
fn find_matching_paren(buf: &[char], lparen: usize, limit: usize) -> Option<usize> {
    let mut depth = 0i32;
    for i in lparen..limit {
        match buf[i] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn struct_typedef(struct_name: &str, count: usize) -> String {
    let mut fields = String::new();
    for i in 0..count {
        if i > 0 {
            fields.push(' ');
        }
        fields.push_str(&format!("s32 w{i};"));
    }
    format!("typedef struct {{ {fields} }} {struct_name};\n")
}

/// Locate a file-scope prototype for `callee` before `def_start` with `expected_arity`
/// parameters, and return `(proto_line_start, param_replace_start, param_replace_end)`
/// covering parameters `[arg_start..arg_start + count]`.
fn find_callee_proto_edit(
    source: &[char],
    clean: &[char],
    def_start: usize,
    callee: &str,
    expected_arity: usize,
    arg_start: usize,
    count: usize,
    struct_name: &str,
) -> Option<(usize, Edit)> {
    let pat = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?(?:void|s8|u8|s16|u16|s32|u32|f32|f64|int|char|short|long|{IDENT})(?:[ \t]*\*)*[ \t]+{callee}[ \t]*\("
    ));
    for m in finditer(&pat, clean, 0, def_start) {
        let (m0, m1) = span(&m, 0);
        let lparen = m1 - 1;
        let Some(rparen) = find_matching_paren(clean, lparen, def_start) else {
            continue;
        };
        // Must end with `;` (prototype, not definition)
        let mut k = rparen + 1;
        while k < def_start && (clean[k] == ' ' || clean[k] == '\t') {
            k += 1;
        }
        if k >= def_start || clean[k] != ';' {
            continue;
        }
        let params = split_top_level(clean, lparen, rparen);
        if params.len() != expected_arity || arg_start + count > params.len() {
            continue;
        }
        let mut rep_start = params[arg_start].0;
        while rep_start < params[arg_start].1 && (clean[rep_start] == ' ' || clean[rep_start] == '\t') {
            rep_start += 1;
        }
        let rep_end = params[arg_start + count - 1].1;
        if clean[rep_start..rep_end] != source[rep_start..rep_end] {
            continue;
        }
        let proto_ls = line_start(clean, m0);
        return Some((proto_ls, (rep_start, rep_end, cs(struct_name))));
    }
    None
}

fn format_struct_deref(struct_name: &str, base: &str, off: i64) -> String {
    if off == 0 {
        format!("(*({struct_name} *)({base}))")
    } else if off > 0 {
        format!("(*({struct_name} *)((s8 *)({base}) + 0x{off:X}))")
    } else {
        format!("(*({struct_name} *)((s8 *)({base}) - 0x{:X}))", -off)
    }
}

fn non_overlapping(edits: &[Edit]) -> bool {
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|e| (e.0, e.1));
    for w in sorted.windows(2) {
        if w[0].1 > w[1].0 {
            return false;
        }
    }
    true
}

/// Pattern 1: local `s32 arr[N];` (`N` in 2..=4) filled from consecutive +4 offsets
/// of one base pointer and passed as `N` consecutive arguments `arr[0], ..., arr[N-1]`.
fn tmp_array_variants(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
    def_start: usize,
) -> Vec<Vec<Edit>> {
    let mut results = Vec::new();
    let decl_pat = re_m(&format!(
        r"^[ \t]*(?:s32|u32|int|unsigned[ \t]+int)[ \t]+({IDENT})[ \t]*\[[ \t]*([234])[ \t]*\][ \t]*;[ \t]*\r?\n"
    ));
    let call_pat = re(&format!(r"\b({IDENT})\s*\("));

    for dm in finditer(&decl_pat, clean, opening + 1, end) {
        let (d0, d1) = span(&dm, 0);
        if clean[d0..d1] != source[d0..d1] {
            continue;
        }
        let arr = to_string(group(clean, &dm, 1));
        let count: usize = match to_string(group(clean, &dm, 2)).parse() {
            Ok(n) => n,
            Err(_) => continue,
        };

        // Match all lines `arr[k] = <rhs>;`
        let assign_pat = re_m(&format!(
            r"^[ \t]*{arr}[ \t]*\[[ \t]*(\d+)[ \t]*\][ \t]*=[ \t]*([^;\n]+);[ \t]*\r?\n"
        ));
        let mut assigns: Vec<(usize, usize, usize, String, i64)> = Vec::new();
        for am in finditer(&assign_pat, clean, d1, end) {
            let (a0, a1) = span(&am, 0);
            if clean[a0..a1] != source[a0..a1] {
                continue;
            }
            let idx: usize = match to_string(group(clean, &am, 1)).parse() {
                Ok(v) => v,
                Err(_) => continue,
            };
            let rhs = to_string(group(clean, &am, 2));
            if let Some((base, off)) = parse_word_deref(&rhs) {
                assigns.push((a0, a1, idx, base, off));
            }
        }
        if assigns.len() != count {
            continue;
        }
        // Check indices 0..count, same base, consecutive +4 offsets.
        let base = assigns[0].3.clone();
        let off0 = assigns[0].4;
        let mut ok = true;
        for (k, item) in assigns.iter().enumerate() {
            if item.2 != k || item.3 != base || item.4 != off0 + (k as i64) * 4 {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }

        // Verify total occurrences of `arr` in function body == 1 (decl) + count (assigns) + count (call args).
        let total_occ = re(&format!(r"\b{arr}\b"))
            .find_all(&clean[opening..end])
            .len();
        if total_occ != 1 + count * 2 {
            continue;
        }

        // Find the call that passes `arr[0], ..., arr[count-1]` consecutively.
        let last_assign_end = assigns[count - 1].1;
        for cm in finditer(&call_pat, clean, last_assign_end, end) {
            let (c0, c1) = span(&cm, 0);
            let callee = to_string(group(clean, &cm, 1));
            if matches!(callee.as_str(), "if" | "while" | "for" | "switch" | "return") {
                continue;
            }
            let lparen = c1 - 1;
            let Some(rparen) = find_matching_paren(clean, lparen, end) else {
                continue;
            };
            let args = split_top_level(clean, lparen, rparen);
            if args.len() < count {
                continue;
            }
            let mut matched_start = None;
            for start in 0..=(args.len() - count) {
                let mut all_match = true;
                for k in 0..count {
                    let arg_txt = to_string(&clean[args[start + k].0..args[start + k].1]);
                    let expected = format!("{arr}[{k}]");
                    if arg_txt.trim() != expected {
                        all_match = false;
                        break;
                    }
                }
                if all_match {
                    matched_start = Some(start);
                    break;
                }
            }
            let Some(arg_start) = matched_start else {
                continue;
            };
            let _ = c0;
            let mut rep_start = args[arg_start].0;
            while rep_start < args[arg_start].1 && (clean[rep_start] == ' ' || clean[rep_start] == '\t') {
                rep_start += 1;
            }
            let rep_end = args[arg_start + count - 1].1;
            if clean[rep_start..rep_end] != source[rep_start..rep_end] {
                continue;
            }

            let struct_name = format!("__repair_byval_arg_{count}");
            let deref_expr = format_struct_deref(&struct_name, &base, off0);
            let mut edits: Vec<Edit> = Vec::new();
            let typedef_pos = if let Some((proto_ls, proto_edit)) = find_callee_proto_edit(
                source,
                clean,
                def_start,
                &callee,
                args.len(),
                arg_start,
                count,
                &struct_name,
            ) {
                edits.push(proto_edit);
                proto_ls
            } else {
                def_start
            };
            edits.push((typedef_pos, typedef_pos, cs(&struct_typedef(&struct_name, count))));
            edits.push((d0, d1, vec![]));
            for a in &assigns {
                edits.push((a.0, a.1, vec![]));
            }
            edits.push((rep_start, rep_end, cs(&deref_expr)));
            results.push(edits);
            break;
        }
    }
    results
}

/// Pattern 2: inline consecutive word loads passed directly as `N` (`2..=4`) consecutive
/// arguments in a call: `callee(..., *(s32 *)((s8 *)p + off), *(s32 *)((s8 *)p + off+4), ...)`.
fn inline_args_variants(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
    def_start: usize,
) -> Vec<Vec<Edit>> {
    let mut results = Vec::new();
    let call_pat = re(&format!(r"\b({IDENT})\s*\("));
    for cm in finditer(&call_pat, clean, opening + 1, end) {
        let (_c0, c1) = span(&cm, 0);
        let callee = to_string(group(clean, &cm, 1));
        if matches!(callee.as_str(), "if" | "while" | "for" | "switch" | "return") {
            continue;
        }
        let lparen = c1 - 1;
        let Some(rparen) = find_matching_paren(clean, lparen, end) else {
            continue;
        };
        let args = split_top_level(clean, lparen, rparen);
        if args.len() < 2 {
            continue;
        }
        let parsed: Vec<Option<(String, i64)>> = args
            .iter()
            .map(|&(s, e)| parse_word_deref(&to_string(&clean[s..e])))
            .collect();

        let mut i = 0;
        while i + 1 < parsed.len() {
            let Some((ref base, off0)) = parsed[i] else {
                i += 1;
                continue;
            };
            let mut run = 1usize;
            while i + run < parsed.len() && run < 4 {
                if let Some((ref b2, off2)) = parsed[i + run] {
                    if b2 == base && off2 == off0 + (run as i64) * 4 {
                        run += 1;
                        continue;
                    }
                }
                break;
            }
            if run >= 2 {
                let mut rep_start = args[i].0;
                while rep_start < args[i].1 && (clean[rep_start] == ' ' || clean[rep_start] == '\t') {
                    rep_start += 1;
                }
                let rep_end = args[i + run - 1].1;
                if clean[rep_start..rep_end] == source[rep_start..rep_end] {
                    let struct_name = format!("__repair_byval_arg_{run}");
                    let deref_expr = format_struct_deref(&struct_name, base, off0);
                    let mut edits: Vec<Edit> = Vec::new();
                    let typedef_pos = if let Some((proto_ls, proto_edit)) = find_callee_proto_edit(
                        source,
                        clean,
                        def_start,
                        &callee,
                        args.len(),
                        i,
                        run,
                        &struct_name,
                    ) {
                        edits.push(proto_edit);
                        proto_ls
                    } else {
                        def_start
                    };
                    edits.push((
                        typedef_pos,
                        typedef_pos,
                        cs(&struct_typedef(&struct_name, run)),
                    ));
                    edits.push((rep_start, rep_end, cs(&deref_expr)));
                    results.push(edits);
                }
                i += run;
            } else {
                i += 1;
            }
        }
    }
    results
}

/// Parse `<var>.<field>[<idx>]` (stripping outer parens/whitespace).
/// Returns `(field_name, index)`.
fn parse_struct_array_field(expr: &str, var: &str) -> Option<(String, usize)> {
    let s = strip_outer_parens(expr);
    let pat = re(&format!(r"^{var}\.({IDENT})\s*\[\s*(\d+)\s*\]$"));
    let chars = cs(s);
    let m = pat.search(&chars, 0)?;
    let field = to_string(group(&chars, &m, 1));
    let idx: usize = to_string(group(&chars, &m, 2)).parse().ok()?;
    Some((field, idx))
}

fn is_primitive_or_keyword_type(ty: &str) -> bool {
    matches!(
        ty,
        "void"
            | "s8"
            | "u8"
            | "s16"
            | "u16"
            | "s32"
            | "u32"
            | "s64"
            | "u64"
            | "f32"
            | "f64"
            | "int"
            | "char"
            | "short"
            | "long"
            | "float"
            | "double"
            | "unsigned"
            | "signed"
            | "return"
            | "goto"
            | "typedef"
            | "extern"
            | "static"
            | "register"
            | "volatile"
            | "const"
    )
}

/// Find a file-scope `typedef struct/union { ... } <ty>;` definition occurring
/// strictly after `proto_ls` and before `def_start`, returning its `(start, end)`
/// char span so it can be hoisted above the callee prototype.
fn find_typedef_after(
    source: &[char],
    clean: &[char],
    proto_ls: usize,
    def_start: usize,
    ty: &str,
) -> Option<(usize, usize)> {
    let ty_trim = ty.trim();
    if ty_trim.is_empty()
        || ty_trim.starts_with("struct ")
        || ty_trim.starts_with("union ")
        || ty_trim.contains(char::is_whitespace)
    {
        return None;
    }
    let head_pat = re_m(r"^[ \t]*typedef[ \t]+(?:struct|union)\b[^{;]*\{");
    let tail_pat = re(&format!(r"^\s*{ty_trim}\s*;[ \t]*\r?\n?"));
    for m in finditer(&head_pat, clean, proto_ls, def_start) {
        let (m0, m1) = span(&m, 0);
        let lbrace = m1 - 1;
        let mut depth = 0i32;
        let mut rbrace = None;
        for i in lbrace..def_start {
            match clean[i] {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        rbrace = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(rb) = rbrace else {
            continue;
        };
        let after = rb + 1;
        if let Some(tm) = tail_pat.match_at(&clean[after..def_start], 0) {
            let td0 = line_start(clean, m0);
            let td1 = after + tm[1].unwrap();
            if td0 > proto_ls && td1 <= def_start && clean[td0..td1] == source[td0..td1] {
                return Some((td0, td1));
            }
        }
    }
    None
}

/// Pattern 3: local struct variable `T dst;` (optionally staged via `dst = src;`)
/// whose first `2..=4` array-field words `dst.f[0], ..., dst.f[k-1]` are passed as
/// consecutive arguments to a callee. Rewrites the call to pass `src` (removing
/// the staging local and assignment) or `dst` directly by value, and updates the
/// callee's file-scope prototype with `T`.
fn staged_struct_copy_variants(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
    def_start: usize,
) -> Vec<Vec<Edit>> {
    let mut results = Vec::new();
    let decl_pat = re_m(&format!(
        r"^[ \t]*((?:struct[ \t]+)?{IDENT})[ \t]+({IDENT})[ \t]*;[ \t]*\r?\n"
    ));
    let call_pat = re(&format!(r"\b({IDENT})\s*\("));

    for dm in finditer(&decl_pat, clean, opening + 1, end) {
        let (d0, d1) = span(&dm, 0);
        if clean[d0..d1] != source[d0..d1] {
            continue;
        }
        let ty = to_string(group(clean, &dm, 1));
        if is_primitive_or_keyword_type(ty.trim()) {
            continue;
        }
        let var = to_string(group(clean, &dm, 2));

        let assign_pat = re_m(&format!(
            r"^[ \t]*{var}[ \t]*=[ \t]*([^;\n]+);[ \t]*\r?\n"
        ));
        let mut assigns: Vec<(usize, usize, String)> = Vec::new();
        for am in finditer(&assign_pat, clean, d1, end) {
            let (a0, a1) = span(&am, 0);
            if clean[a0..a1] != source[a0..a1] {
                continue;
            }
            let rhs = to_string(group(clean, &am, 1)).trim().to_string();
            if !rhs.is_empty() {
                assigns.push((a0, a1, rhs));
            }
        }

        let total_occ = re(&format!(r"\b{var}\b"))
            .find_all(&clean[opening..end])
            .len();

        for cm in finditer(&call_pat, clean, d1, end) {
            let (c0, c1) = span(&cm, 0);
            let callee = to_string(group(clean, &cm, 1));
            if matches!(callee.as_str(), "if" | "while" | "for" | "switch" | "return") {
                continue;
            }
            let lparen = c1 - 1;
            let Some(rparen) = find_matching_paren(clean, lparen, end) else {
                continue;
            };
            let args = split_top_level(clean, lparen, rparen);
            if args.len() < 2 {
                continue;
            }
            let parsed: Vec<Option<(String, usize)>> = args
                .iter()
                .map(|&(s, e)| parse_struct_array_field(&to_string(&clean[s..e]), &var))
                .collect();

            let mut i = 0;
            while i + 1 < parsed.len() {
                let Some((ref field, idx0)) = parsed[i] else {
                    i += 1;
                    continue;
                };
                if idx0 != 0 {
                    i += 1;
                    continue;
                }
                let mut run = 1usize;
                while i + run < parsed.len() && run < 4 {
                    if let Some((ref f2, idx2)) = parsed[i + run] {
                        if f2 == field && idx2 == run {
                            run += 1;
                            continue;
                        }
                    }
                    break;
                }
                if run >= 2 {
                    let mut rep_start = args[i].0;
                    while rep_start < args[i].1
                        && (clean[rep_start] == ' ' || clean[rep_start] == '\t')
                    {
                        rep_start += 1;
                    }
                    let rep_end = args[i + run - 1].1;
                    if clean[rep_start..rep_end] == source[rep_start..rep_end] {
                        let mut edits: Vec<Edit> = Vec::new();
                        if let Some((proto_ls, proto_edit)) = find_callee_proto_edit(
                            source,
                            clean,
                            def_start,
                            &callee,
                            args.len(),
                            i,
                            run,
                            &ty,
                        ) {
                            if let Some((td0, td1)) =
                                find_typedef_after(source, clean, proto_ls, def_start, ty.trim())
                            {
                                let mut td_text = source[td0..td1].to_vec();
                                if !td_text.ends_with(&['\n']) {
                                    td_text.push('\n');
                                }
                                edits.push((proto_ls, proto_ls, td_text));
                                edits.push((td0, td1, vec![]));
                            }
                            edits.push(proto_edit);
                        }

                        // If `var` is a pure staging copy `var = rhs;` before this call,
                        // remove both the local declaration and the staging copy, passing `rhs`.
                        let staged = assigns.len() == 1
                            && assigns[0].1 <= c0
                            && total_occ == 1 + 1 + run;
                        if staged {
                            let (a0, a1, ref rhs) = assigns[0];
                            edits.push((d0, d1, vec![]));
                            edits.push((a0, a1, vec![]));
                            edits.push((rep_start, rep_end, cs(rhs)));
                        } else {
                            edits.push((rep_start, rep_end, cs(&var)));
                        }
                        results.push(edits);
                    }
                    i += run;
                } else {
                    i += 1;
                }
            }
        }
    }
    results
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(def_start) = func_def_line_start(clean, name, part.opening) else {
        return vec![];
    };

    let mut edit_sets = tmp_array_variants(source, clean, part.opening, part.end, def_start);
    edit_sets.extend(inline_args_variants(source, clean, part.opening, part.end, def_start));
    edit_sets.extend(staged_struct_copy_variants(source, clean, part.opening, part.end, def_start));

    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut seen: HashSet<Text> = HashSet::new();
    for mut edits in edit_sets {
        if out.len() >= 6 || !non_overlapping(&edits) {
            continue;
        }
        edits.sort_by_key(|e| (e.0, e.1));
        let cand = edit(source, &edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byval_struct_call_arg.variants" => {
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
    fn packs_tmp_array_three_word_call_arg() {
        let src = cs(
            "s32 callee(void *, s32, s32, s32);\n\
void caller(void *arg0) {\n\
    s32 tmp[3];\n\
    s8 *p;\n\
    p = (s8 *)arg0 + 0x10;\n\
    tmp[0] = (*(volatile s32 *)((s8 *)p + 0x138));\n\
    tmp[1] = (*(volatile s32 *)((s8 *)p + 0x13C));\n\
    tmp[2] = (*(s32 *)((s8 *)p + 0x140));\n\
    callee(arg0, tmp[0], tmp[1], tmp[2]);\n\
}\n",
        );
        let res = variants(&src, &cs("caller"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("typedef struct { s32 w0; s32 w1; s32 w2; } __repair_byval_arg_3;"));
        assert!(out.contains("s32 callee(void *, __repair_byval_arg_3);"));
        assert!(out.contains("callee(arg0, (*(__repair_byval_arg_3 *)((s8 *)(p) + 0x138)));"));
        assert!(!out.contains("s32 tmp[3];"));
        assert!(!out.contains("tmp[0]"));
    }

    #[test]
    fn packs_inline_consecutive_word_call_args() {
        let src = cs(
            "void callee(void *, s32, s32);\n\
void caller(void *arg0) {\n\
    callee(arg0, *(s32 *)((s8 *)arg0 + 0x20), *(s32 *)((s8 *)arg0 + 0x24));\n\
}\n",
        );
        let res = variants(&src, &cs("caller"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("typedef struct { s32 w0; s32 w1; } __repair_byval_arg_2;"));
        assert!(out.contains("void callee(void *, __repair_byval_arg_2);"));
        assert!(out.contains("callee(arg0, (*(__repair_byval_arg_2 *)((s8 *)(arg0) + 0x20)));"));
    }

    #[test]
    fn skips_non_consecutive_offsets() {
        let src = cs(
            "void callee(void *, s32, s32);\n\
void caller(void *arg0) {\n\
    callee(arg0, *(s32 *)((s8 *)arg0 + 0x20), *(s32 *)((s8 *)arg0 + 0x28));\n\
}\n",
        );
        let res = variants(&src, &cs("caller"));
        assert!(res.is_empty());
    }

    #[test]
    fn packs_staged_struct_copy_byval_arg() {
        let src = cs(
            "typedef struct { s32 f[16]; } Blk;\n\
s32 func_802208B4(s32, s32, s32, s32);\n\
void func_80221B2C(s32 arg0)\n\
{\n\
    Blk dst;\n\
    Blk sp48;\n\
    Blk sp88;\n\
\n\
    func_802291F8(&sp48, &sp88);\n\
    dst = sp48;\n\
    func_802208B4(dst.f[0], dst.f[1], dst.f[2], dst.f[3]);\n\
}\n",
        );
        let res = variants(&src, &cs("func_80221B2C"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("s32 func_802208B4(Blk);"));
        assert!(out.contains("func_802208B4(sp48);"));
        assert!(!out.contains("Blk dst;"));
        assert!(!out.contains("dst = sp48;"));
    }

    #[test]
    fn packs_direct_struct_array_fields_byval_arg() {
        let src = cs(
            "typedef struct { s32 f[16]; } Blk;\n\
void callee(s32, s32, s32, s32);\n\
void caller(void)\n\
{\n\
    Blk sp48;\n\
    init(&sp48);\n\
    callee(sp48.f[0], sp48.f[1], sp48.f[2], sp48.f[3]);\n\
}\n",
        );
        let res = variants(&src, &cs("caller"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("void callee(Blk);"));
        assert!(out.contains("Blk sp48;"));
        assert!(out.contains("callee(sp48);"));
    }

    #[test]
    fn hoists_typedef_when_callee_proto_precedes_it() {
        let src = cs(
            "void func_802207E8(s32, s32, s32, s32);\n\
extern s32 gFlag;\n\
\n\
typedef struct {\n\
    s32 w[16];\n\
} Blk;\n\
\n\
void func_80220340(void)\n\
{\n\
    Blk sp;\n\
    Blk sp58;\n\
    func_8022975C(&sp58);\n\
    sp = sp58;\n\
    func_802207E8(sp.w[0], sp.w[1], sp.w[2], sp.w[3]);\n\
}\n",
        );
        let res = variants(&src, &cs("func_80220340"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        let td_pos = out.find("typedef struct {").expect("typedef present");
        let proto_pos = out
            .find("void func_802207E8(Blk);")
            .expect("updated proto present");
        assert!(td_pos < proto_pos, "typedef must be hoisted above proto:\n{out}");
        assert_eq!(out.matches("typedef struct {").count(), 1);
        assert!(out.contains("func_802207E8(sp58);"));
        assert!(!out.contains("Blk sp;"));
        assert!(!out.contains("sp = sp58;"));
    }
}
