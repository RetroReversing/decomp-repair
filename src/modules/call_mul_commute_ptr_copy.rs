//! Rust-only repair:
//! 1. Commute a call-bearing factor with a pure memory load across `*`:
//!    `(func() - 0.5f) * *(f32 *)(arg0 + 0x188C)` <-> `*(f32 *)(arg0 + 0x188C) * (func() - 0.5f)`.
//!    Existing `commuted_factor` requires both operands to be pure (skipping calls) and
//!    `float_mul_operand_swap` matches only simple atoms. Under IDO `-O2`, operand order
//!    around a call decides which float temporary register holds the `sub.s`/`add.s` versus
//!    the `lwc1` load.
//! 2. Stage a pre-increment pointer copy before a call-fed store in a loop:
//!    `*(T *)ptr = ...call()...; ... ptr += K;` -> `dst = ptr; *(T *)dst = ...call()...; ... ptr += K;`.
//!    Under IDO `-O2`, storing directly through an induction pointer incremented at the loop
//!    latch folds into `swc1 ..., -K(ptr)`; copying `ptr` before the call forces `move $s0, ptr`
//!    and `swc1 ..., ($s0)` in the branch delay slot.
//!
//! Measured on an N64 IDO 7.1 `-O2` function (135 instructions, `func_80289BDC` in
//! `aero-fighters-assaul`): saved best 300 -> 0 in one combined step.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_mul_commute_ptr_copy",
    families: &["call_mul_commute_ptr_copy"],
    needs: &["source", "name"],
    order: 1525,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_mul_commute_ptr_copy";
const MAX_CHILDREN: usize = 12;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && it.all(is_ident_char)
}

fn word_positions(text: &str, word: &str) -> Vec<usize> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        if !before.is_some_and(is_ident_char) && !after.is_some_and(is_ident_char) {
            out.push(at);
        }
        from = at + word.len();
    }
    out
}

fn mentions(text: &str, word: &str) -> bool {
    !word_positions(text, word).is_empty()
}

fn contains_call(s: &str) -> bool {
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'(' && i > 0 && is_ident_char(bytes[i - 1] as char) {
            let mut start = i;
            while start > 0 && is_ident_char(bytes[start - 1] as char) {
                start -= 1;
            }
            let ident = &s[start..i];
            if !["if", "while", "for", "switch", "return", "sizeof", "M2C_FIELD"].contains(&ident)
                && is_ident(ident)
            {
                return true;
            }
        }
    }
    false
}

/// Find the matching closing `)` for `(` at byte index `open`.
fn match_paren(s: &str, open: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    let mut depth = 0i32;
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

/// Parse a pure load operand starting at byte index `start` in `s`.
/// Recognizes:
/// - `*(type *)(expr)`
/// - `M2C_FIELD(...)`
/// - `ident->field` / `ident.field`
/// Returns the end byte index (exclusive).
fn parse_load_operand(s: &str, start: usize) -> Option<usize> {
    let rest = &s[start..];
    if rest.starts_with("*(") {
        // `*(type *)(expr)` or `*(expr)`
        let close1 = match_paren(s, start + 1)?;
        let after1 = close1 + 1;
        let ws = s[after1..].len() - s[after1..].trim_start().len();
        let next = after1 + ws;
        if s.as_bytes().get(next) == Some(&b'(') {
            let close2 = match_paren(s, next)?;
            let slice = &s[start..=close2];
            if !contains_call(slice) {
                return Some(close2 + 1);
            }
        } else {
            // `*(type *)ident`
            let tail = &s[next..];
            let id_len = tail.chars().take_while(|&c| is_ident_char(c)).map(char::len_utf8).sum::<usize>();
            if id_len > 0 {
                let end = next + id_len;
                if !contains_call(&s[start..end]) {
                    return Some(end);
                }
            }
        }
        return None;
    }
    if rest.starts_with("M2C_FIELD(") {
        let close = match_paren(s, start + "M2C_FIELD".len())?;
        let slice = &s[start..=close];
        if !contains_call(slice) {
            return Some(close + 1);
        }
        return None;
    }
    // `ident->field` or `ident.field`
    let mut end = start;
    let id1 = s[end..].chars().take_while(|&c| is_ident_char(c)).map(char::len_utf8).sum::<usize>();
    if id1 == 0 || !is_ident(&s[end..end + id1]) {
        return None;
    }
    end += id1;
    let mut has_member = false;
    loop {
        if s[end..].starts_with("->") {
            end += 2;
        } else if s[end..].starts_with('.') {
            end += 1;
        } else {
            break;
        }
        let id = s[end..].chars().take_while(|&c| is_ident_char(c)).map(char::len_utf8).sum::<usize>();
        if id == 0 {
            return None;
        }
        end += id;
        has_member = true;
    }
    if has_member && !contains_call(&s[start..end]) {
        Some(end)
    } else {
        None
    }
}

/// Find `(call_expr) * load_expr` spans on a single line.
/// Returns `(span_start, span_end, call_expr, load_expr)`.
fn find_call_mul_load_on_line(line: &str) -> Vec<(usize, usize, String, String)> {
    let mut out = vec![];
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'(' {
            if let Some(close) = match_paren(line, i) {
                let call_part = &line[i..=close];
                if contains_call(call_part) {
                    let after = close + 1;
                    let after_trim = line[after..].trim_start();
                    if let Some(after_star) = after_trim.strip_prefix('*') {
                        // Make sure `*` is binary multiplication, not `*=`
                        if !after_star.starts_with('=') {
                            let rhs_trim = after_star.trim_start();
                            let rhs_start = line.len() - rhs_trim.len();
                            if let Some(rhs_end) = parse_load_operand(line, rhs_start) {
                                // Ensure left of `(` is not preceded by `/` or `%`
                                let before_trim = line[..i].trim_end();
                                if !before_trim.ends_with('/') && !before_trim.ends_with('%') {
                                    out.push((
                                        i,
                                        rhs_end,
                                        call_part.to_string(),
                                        line[rhs_start..rhs_end].to_string(),
                                    ));
                                    i = rhs_end;
                                    continue;
                                }
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// Swap all `(call_expr) * load_expr` on `lines` -> `load_expr * (call_expr)`.
/// Returns `(all_swapped, individual_swaps)`.
fn swap_call_mul_loads(lines: &[String]) -> (Option<Vec<String>>, Vec<Vec<String>>) {
    let mut sites: Vec<(usize, usize, usize, String, String)> = vec![];
    for (idx, line) in lines.iter().enumerate() {
        for (s, e, call_part, load_part) in find_call_mul_load_on_line(line) {
            sites.push((idx, s, e, call_part, load_part));
        }
    }
    if sites.is_empty() {
        return (None, vec![]);
    }
    let apply = |chosen: &[(usize, usize, usize, String, String)]| -> Vec<String> {
        let mut new_lines = lines.to_vec();
        // Apply from right to left within each line
        let mut by_line: std::collections::BTreeMap<usize, Vec<(usize, usize, &str, &str)>> =
            std::collections::BTreeMap::new();
        for (idx, s, e, call_part, load_part) in chosen {
            by_line.entry(*idx).or_default().push((*s, *e, call_part.as_str(), load_part.as_str()));
        }
        for (idx, mut spans) in by_line {
            spans.sort_by(|a, b| b.0.cmp(&a.0));
            let mut l = new_lines[idx].clone();
            for (s, e, call_part, load_part) in spans {
                l.replace_range(s..e, &format!("{load_part} * {call_part}"));
            }
            new_lines[idx] = l;
        }
        new_lines
    };
    let all = Some(apply(&sites));
    let mut singles = vec![];
    if sites.len() > 1 {
        for site in &sites {
            singles.push(apply(std::slice::from_ref(site)));
        }
    }
    (all, singles)
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn is_step(line: &str, ptr: &str) -> bool {
    let s = squash(line);
    let Some(body) = s.strip_suffix(';') else {
        return false;
    };
    if body.contains(';') {
        return false;
    }
    if body == format!("{ptr}++") || body == format!("++{ptr}") {
        return true;
    }
    for op in ["+=", "-="] {
        if let Some(k) = body.strip_prefix(&format!("{ptr}{op}")) {
            return !k.is_empty() && !mentions(k, ptr) && !k.contains('=');
        }
    }
    false
}

/// Match `<indent>*(<ty> *)<ptr> = <rhs>;` where `<rhs>` contains a call.
/// Returns `(indent, cast_prefix, ptr, rhs)`.
fn parse_call_ptr_store(line: &str) -> Option<(&str, String, String, String)> {
    let indent = &line[..line.len() - line.trim_start().len()];
    let stmt = line.trim();
    let body = stmt.strip_suffix(';')?;
    let (lhs, rhs) = body.split_once('=')?;
    if rhs.starts_with('=') || !contains_call(rhs) {
        return None;
    }
    let lhs = lhs.trim();
    if let Some(rest) = lhs.strip_prefix("*(") {
        let close = rest.find(')')?;
        let cast_inner = rest[..close].trim();
        let ptr = rest[close + 1..].trim();
        if cast_inner.ends_with('*') && is_ident(ptr) {
            return Some((
                indent,
                format!("*({cast_inner})"),
                ptr.to_string(),
                rhs.trim().to_string(),
            ));
        }
    } else if let Some(ptr) = lhs.strip_prefix('*') {
        let ptr = ptr.trim();
        if is_ident(ptr) {
            return Some((indent, "*".to_string(), ptr.to_string(), rhs.trim().to_string()));
        }
    }
    None
}

/// Find pointer local declarations `[register] <type> *<name>;` in `lines`.
/// Returns `(line_idx, base_type_with_star, name)`.
fn pointer_decls(lines: &[String]) -> Vec<(usize, String, String)> {
    let mut out = vec![];
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        let Some(decl) = t.strip_suffix(';') else {
            continue;
        };
        if decl.contains(['=', '(', '[', ',']) {
            continue;
        }
        let decl = decl.trim_end();
        let Some(nm) = decl.rsplit(|c: char| !is_ident_char(c)).next() else {
            continue;
        };
        if !is_ident(nm) {
            continue;
        }
        let ty = decl[..decl.len() - nm.len()].trim();
        if !ty.ends_with('*') {
            continue;
        }
        let first = ty.split_whitespace().next().unwrap_or("");
        if ["return", "goto", "case", "else", "do"].contains(&first) {
            continue;
        }
        let clean_ty = ty.strip_prefix("register").map(str::trim).unwrap_or(ty);
        out.push((i, clean_ty.to_string(), nm.to_string()));
    }
    out
}

/// For each loop (`do { ... } while` / `for` / `while`) containing a call-fed store through a
/// pointer `ptr` that is stepped later in the same loop block, stage `dst = ptr; *(T *)dst = rhs;`.
fn stage_preinc_ptr_copies(lines: &[String]) -> Vec<Vec<String>> {
    let decls = pointer_decls(lines);
    let mut out = vec![];

    // Find loop blocks by matching `{` on a line containing `do`, `while`, or `for`.
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim();
        let is_loop_head = (t.starts_with("do ") || t == "do{" || t == "do {" || t.starts_with("for (") || t.starts_with("while ("))
            && t.contains('{');
        if !is_loop_head {
            i += 1;
            continue;
        }
        // Find matching `}`
        let mut depth = 0i32;
        let mut end = None;
        for (j, l) in lines.iter().enumerate().skip(i) {
            for c in l.chars() {
                if c == '{' {
                    depth += 1;
                } else if c == '}' {
                    depth -= 1;
                }
            }
            if depth == 0 {
                end = Some(j);
                break;
            }
        }
        let Some(loop_end) = end else {
            i += 1;
            continue;
        };

        // Look for call-fed pointer stores inside (i+1..loop_end) whose pointer is stepped before loop_end.
        // Prefer the last such store in the loop (closest to the latch / branch delay slot).
        let mut candidates = vec![];
        for j in (i + 1)..loop_end {
            let Some((indent, cast_prefix, ptr, rhs)) = parse_call_ptr_store(&lines[j]) else {
                continue;
            };
            // Check if `ptr` is stepped later in this loop block with no other use of `ptr` in between.
            let mut stepped_at = None;
            let mut clean_between = true;
            for k in (j + 1)..loop_end {
                if is_step(&lines[k], &ptr) {
                    stepped_at = Some(k);
                    break;
                }
                if mentions(&lines[k], &ptr) {
                    clean_between = false;
                    break;
                }
            }
            if !clean_between || stepped_at.is_none() {
                continue;
            }
            // Skip if the line just above already copies `ptr` (`x = ptr;`)
            if j > i + 1 && lines[j - 1].trim().ends_with(&format!("= {ptr};")) {
                continue;
            }
            candidates.push((j, indent.to_string(), cast_prefix, ptr, rhs));
        }

        // Order candidates from last store in loop first.
        candidates.reverse();
        for (store_idx, indent, cast_prefix, ptr, rhs) in candidates {
            let ptr_ty = decls
                .iter()
                .find(|(_, _, nm)| nm == &ptr)
                .map(|(_, ty, _)| ty.clone())
                .unwrap_or_else(|| "u8 *".to_string());

            // Reuse an existing pointer local of the same type if unused in this loop block;
            // otherwise declare a fresh local.
            let loop_text = lines[i..=loop_end].join("\n");
            let reuse = decls.iter().find(|(_, ty, nm)| {
                nm != &ptr && ty == &ptr_ty && !mentions(&loop_text, nm)
            });

            let mut new_lines = lines.to_vec();
            let dst_name = if let Some((_, _, nm)) = reuse {
                nm.clone()
            } else {
                let mut cand_nm = "dst".to_string();
                let all_text = lines.join("\n");
                if mentions(&all_text, &cand_nm) {
                    cand_nm = "__repair_ptr_dst".to_string();
                }
                let insert_at = decls
                    .last()
                    .map(|(idx, _, _)| idx + 1)
                    .unwrap_or(0);
                let decl_indent = if insert_at < new_lines.len() && !new_lines[insert_at].trim().is_empty() {
                    let l = &new_lines[insert_at];
                    l[..l.len() - l.trim_start().len()].to_string()
                } else {
                    "    ".to_string()
                };
                new_lines.insert(insert_at, format!("{decl_indent}{ptr_ty}{cand_nm};"));
                // Adjust store_idx since we inserted a line before it
                let adj_idx = store_idx + usize::from(insert_at <= store_idx);
                new_lines[adj_idx] = format!("{indent}{cast_prefix}{cand_nm} = {rhs};");
                new_lines.insert(adj_idx, format!("{indent}{cand_nm} = {ptr};"));
                out.push(new_lines);
                continue;
            };

            new_lines[store_idx] = format!("{indent}{cast_prefix}{dst_name} = {rhs};");
            new_lines.insert(store_idx, format!("{indent}{dst_name} = {ptr};"));
            out.push(new_lines);
        }

        i = loop_end + 1;
    }

    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = super::csource::find(source, name) else {
        return vec![];
    };
    let clean = super::csource::blank(source);
    let end = end.min(clean.len());
    let Some(open) = (start..end).find(|&i| clean[i] == '{') else {
        return vec![];
    };
    let Some(close) = (open..end).rev().find(|&i| clean[i] == '}') else {
        return vec![];
    };

    let head: String = source[..open + 1].iter().collect();
    let inner: String = source[open + 1..close].iter().collect();
    let tail: String = source[close..].iter().collect();
    let lines: Vec<String> = inner.split('\n').map(str::to_string).collect();
    let orig: String = source.iter().collect();

    let (all_swapped, single_swaps) = swap_call_mul_loads(&lines);
    let ptr_copies = stage_preinc_ptr_copies(&lines);

    let mut texts: Vec<String> = vec![];
    let join = |ls: &[String]| format!("{head}{}{tail}", ls.join("\n"));

    // 1. Combined: all call-mul swaps + pre-increment pointer copy (first)
    if let Some(ref swapped) = all_swapped {
        for combined in stage_preinc_ptr_copies(swapped) {
            texts.push(join(&combined));
        }
        texts.push(join(swapped));
    }
    // 2. Pre-increment pointer copy alone
    for pc in ptr_copies {
        texts.push(join(&pc));
    }
    // 3. Individual call-mul swaps
    for s in single_swaps {
        texts.push(join(&s));
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for t in texts {
        if t != orig && !out.iter().any(|(_, c)| c.iter().copied().eq(t.chars())) {
            out.push((cs(FAMILY), cs(&t)));
            if out.len() >= MAX_CHILDREN {
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_mul_commute_ptr_copy.variants" => {
            if a.len() < 2 {
                return None;
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
f32 func_8023499C();
void func_80289BDC(u8 *arg0, f32 arg1) {
    s32 i;
    u8 *s4;
    u8 *s5;
    u8 *s6;
    u8 *dst;

    s4 = arg0 + 0x17D4;
    s5 = arg0 + 0x17D8;
    s6 = arg0 + 0x17DC;
    i = 0;
    do {
        *(f32 *)s4 = (func_8023499C() - 0.5f) * *(f32 *)(arg0 + 0x188C) * 0.5f;
        *(f32 *)s5 = (func_8023499C() - 0.5f) * *(f32 *)(arg0 + 0x188C) * 0.5f;
        *(f32 *)s6 = (func_8023499C() + 0.5f) * *(f32 *)(arg0 + 0x188C) * 0.5f;
        s4 += 0xC;
        s5 += 0xC;
        s6 += 0xC;
        i += 0xC;
    } while (i < 0x3C);

    i = 0;
    s4 = arg0 + 0x184C;
    s5 = arg0 + 0x1850;
    s6 = arg0 + 0x1854;
    do {
        *(f32 *)s4 = (func_8023499C() - 0.5f) * *(f32 *)(arg0 + 0x188C);
        *(f32 *)s5 = (func_8023499C() - 0.5f) * *(f32 *)(arg0 + 0x188C);
        dst = s6;
        *(f32 *)dst = (*(f32 *)(arg0 + 0x188C)) * func_8023499C();
        s4 += 0xC;
        s5 += 0xC;
        s6 += 0xC;
        i += 0x258;
    } while (i != 0xBB8);
}
";

    fn kids(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(_, t)| t.into_iter().collect())
            .collect()
    }

    #[test]
    fn combined_child_swaps_all_call_muls_and_copies_last_loop_ptr() {
        let out = kids(SAMPLE, "func_80289BDC");
        let first = out.first().expect("expected combined child");
        assert!(
            first.contains("*(f32 *)s4 = *(f32 *)(arg0 + 0x188C) * (func_8023499C() - 0.5f) * 0.5f;"),
            "{first}"
        );
        assert!(
            first.contains("dst = s6;\n        *(f32 *)dst = *(f32 *)(arg0 + 0x188C) * (func_8023499C() + 0.5f) * 0.5f;"),
            "{first}"
        );
        assert!(
            first.contains("*(f32 *)s5 = *(f32 *)(arg0 + 0x188C) * (func_8023499C() - 0.5f);"),
            "{first}"
        );
    }

    #[test]
    fn declares_fresh_dst_when_none_exists() {
        let src = "\
f32 get_val();
void f(u8 *arg0) {
    u8 *p;
    s32 i;
    p = arg0;
    i = 0;
    do {
        *(f32 *)p = (get_val() - 0.5f) * *(f32 *)(arg0 + 0x10);
        p += 4;
        i += 1;
    } while (i < 4);
}
";
        let out = kids(src, "f");
        assert!(
            out.iter().any(|c| c.contains("u8 *dst;") && c.contains("dst = p;\n        *(f32 *)dst = *(f32 *)(arg0 + 0x10) * (get_val() - 0.5f);")),
            "{out:#?}"
        );
    }

    #[test]
    fn skips_non_call_muls_and_unstepped_pointers() {
        let src = "\
void f(u8 *arg0) {
    u8 *p = arg0;
    *(f32 *)p = (1.0f - 0.5f) * *(f32 *)(arg0 + 0x10);
}
";
        assert!(kids(src, "f").is_empty());
    }
}
