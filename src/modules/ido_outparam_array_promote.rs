//! Rust-only repair: promote an address-taken 4-byte out-param scalar (`M2C_UNK sp30;` passed only
//! as `&sp30`) into an array sized to the `sp`-offset gap, while simultaneously stripping
//! `__repair_unused_frame_*` fillers and folding redundant IDO frame-consuming locals.
//!
//! ```text
//! s32 arg0;                       // folded param copy (arg0_in -> arg0)
//! s32 __repair_unused_frame_1..7; // stripped frame fillers
//! void *sp70;                     u8 *sp70;
//! M2C_UNK sp30;           ->      M2C_UNK sp30[16];
//! s32 sp28; s32 sp24;             // inlined pure-expr / relay temps
//! u8 *__base_SYM;                 // inlined &SYM pointer local
//! ... f(&sp30);                   ... f(sp30);
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2`, `func_803169EC` in Aero Fighters Assault, score 5 -> 0):
//! When a function allocates a local struct/matrix buffer (e.g. 0x40 bytes at `0x30($sp)`) and
//! only passes its address to callees without indexing it directly, m2c declares it as a 4-byte
//! scalar (`M2C_UNK sp30;`). Earlier passes fill the missing frame bytes with
//! `__repair_unused_frame_*` locals, shifting `sp70` from `0x70($sp)` to `0x50($sp)` and `sp30`
//! to `0x4C($sp)`. Growing `sp30` to `sp30[16]` alone inflates the frame from `0x78` to `0xB0`
//! (score 5 -> 25), and stripping the fillers/redundant locals alone shrinks the frame (score 5 ->
//! 17). Doing both in one combined step (plus an optional `LHS != SYM` -> `SYM != LHS` flip when
//! inlining `(*__base_SYM)` restores the target's `beql` register order) reproduces the exact
//! `0x78` frame and all stack offsets in a single child.
use std::collections::{HashMap, HashSet};

use super::csource::find;
use super::declaration_front::is_declaration;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_outparam_array_promote";
const LIMIT: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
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

fn sp_offset(ident: &str) -> Option<usize> {
    let hex = ident.strip_prefix("sp")?;
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    usize::from_str_radix(hex, 16).ok()
}

fn is_word_scalar_type(ty: &str) -> bool {
    matches!(
        ty.trim(),
        "M2C_UNK"
            | "M2C_UNK32"
            | "s32"
            | "u32"
            | "f32"
            | "int"
            | "unsigned"
            | "unsigned int"
            | "long"
            | "unsigned long"
            | "float"
    )
}

#[derive(Clone, Debug)]
struct Decl {
    idx: usize,
    indent: String,
    ty: String,
    name: String,
    is_ptr: bool,
    is_array: bool,
    sp_off: Option<usize>,
}

fn parse_decl(idx: usize, line: &str) -> Option<Decl> {
    let trimmed = line.trim();
    if trimmed.is_empty()
        || !trimmed.ends_with(';')
        || trimmed.contains('=')
        || trimmed.contains(',')
        || trimmed.contains('(')
    {
        return None;
    }
    let indent_len = line.len() - line.trim_start().len();
    let indent = line[..indent_len].to_string();
    let body = trimmed[..trimmed.len() - 1].trim();
    let (body_no_arr, is_array) = if let Some(br) = body.find('[') {
        (&body[..br], true)
    } else {
        (body, false)
    };
    let bytes = body_no_arr.as_bytes();
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && is_ident_char(bytes[start - 1]) {
        start -= 1;
    }
    if start == end {
        return None;
    }
    let name = body_no_arr[start..end].to_string();
    if !is_ident(&name) {
        return None;
    }
    let ty = body_no_arr[..start].trim().to_string();
    if ty.is_empty() {
        return None;
    }
    let is_ptr = ty.contains('*');
    let sp_off = sp_offset(&name);
    Some(Decl {
        idx,
        indent,
        ty,
        name,
        is_ptr,
        is_array,
        sp_off,
    })
}

/// Find all whole-word byte offsets of `ident` in `haystack` (excluding `.ident` / `->ident`).
fn find_ident_positions(haystack: &str, ident: &str) -> Vec<usize> {
    let hb = haystack.as_bytes();
    let nb = ident.as_bytes();
    if nb.is_empty() || hb.len() < nb.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i + nb.len() <= hb.len() {
        if &hb[i..i + nb.len()] == nb {
            let left_ok = i == 0 || !is_ident_char(hb[i - 1]);
            let right_ok = i + nb.len() == hb.len() || !is_ident_char(hb[i + nb.len()]);
            if left_ok && right_ok {
                let mut p = i;
                while p > 0 && hb[p - 1].is_ascii_whitespace() {
                    p -= 1;
                }
                let is_member = p > 0
                    && (hb[p - 1] == b'.' || (hb[p - 1] == b'>' && p > 1 && hb[p - 2] == b'-'));
                if !is_member {
                    out.push(i);
                }
                i += nb.len();
                continue;
            }
        }
        i += 1;
    }
    out
}

/// True when `ident` appears at least once in `code` and every occurrence is `&ident` (not `&&`).
fn is_only_address_taken(code: &str, ident: &str) -> bool {
    let pos = find_ident_positions(code, ident);
    if pos.is_empty() {
        return false;
    }
    let hb = code.as_bytes();
    for p in pos {
        let mut q = p;
        while q > 0 && hb[q - 1].is_ascii_whitespace() {
            q -= 1;
        }
        if q == 0 || hb[q - 1] != b'&' {
            return false;
        }
        if q >= 2 && hb[q - 2] == b'&' {
            return false;
        }
    }
    true
}

/// Replace `&ident` with `ident` (for promoting scalar `ident` to array `ident[N]`).
fn strip_address_of(code: &str, ident: &str) -> String {
    let pos = find_ident_positions(code, ident);
    if pos.is_empty() {
        return code.to_string();
    }
    let hb = code.as_bytes();
    let mut out = String::with_capacity(code.len());
    let mut last = 0;
    for p in pos {
        let mut q = p;
        while q > 0 && hb[q - 1].is_ascii_whitespace() {
            q -= 1;
        }
        if q > 0 && hb[q - 1] == b'&' && !(q >= 2 && hb[q - 2] == b'&') {
            out.push_str(&code[last..q - 1]);
            out.push_str(ident);
            last = p + ident.len();
        }
    }
    out.push_str(&code[last..]);
    out
}

/// Replace whole-word `ident` with `replacement` in `code`.
fn replace_ident(code: &str, ident: &str, replacement: &str) -> String {
    let pos = find_ident_positions(code, ident);
    if pos.is_empty() {
        return code.to_string();
    }
    let mut out = String::with_capacity(code.len() + pos.len() * replacement.len());
    let mut last = 0;
    for p in pos {
        out.push_str(&code[last..p]);
        out.push_str(replacement);
        last = p + ident.len();
    }
    out.push_str(&code[last..]);
    out
}

/// Parse a simple standalone assignment line `lhs = rhs;`.
fn parse_assign_line(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    if !t.ends_with(';') {
        return None;
    }
    let inner = &t[..t.len() - 1];
    let bytes = inner.as_bytes();
    let mut depth = 0i32;
    let mut eq_idx = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { b' ' };
                let next = bytes.get(i + 1).copied().unwrap_or(b' ');
                if next == b'=' || b"=!<>+-*/%&|^".contains(&prev) {
                    continue;
                }
                eq_idx = Some(i);
                break;
            }
            _ => {}
        }
    }
    let eq = eq_idx?;
    let lhs = inner[..eq].trim();
    let rhs = inner[eq + 1..].trim();
    if !is_ident(lhs) || rhs.is_empty() {
        return None;
    }
    Some((lhs, rhs))
}

/// Parse a single-line `do { lhs = rhs; } while (0);` assignment.
fn parse_do_while_assign(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    let rest = t.strip_prefix("do")?.trim_start();
    let rest = rest.strip_prefix('{')?;
    let brace = rest.rfind('}')?;
    let tail = rest[brace + 1..].trim();
    if tail != "while (0);" && tail != "while(0);" {
        return None;
    }
    parse_assign_line(rest[..brace].trim())
}

/// Parse `<any_lhs> = <ident>;` where `<any_lhs>` may be a deref/field store like `(*(s32 *)...)`.
fn parse_store_of_ident(line: &str, ident: &str) -> Option<String> {
    let t = line.trim();
    if !t.ends_with(';') {
        return None;
    }
    let inner = &t[..t.len() - 1];
    let bytes = inner.as_bytes();
    let mut depth = 0i32;
    let mut eq_idx = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { b' ' };
                let next = bytes.get(i + 1).copied().unwrap_or(b' ');
                if next == b'=' || b"=!<>+-*/%&|^".contains(&prev) {
                    continue;
                }
                eq_idx = Some(i);
                break;
            }
            _ => {}
        }
    }
    let eq = eq_idx?;
    let lhs = inner[..eq].trim();
    let rhs = inner[eq + 1..].trim();
    if rhs == ident && !lhs.is_empty() && find_ident_positions(lhs, ident).is_empty() {
        Some(lhs.to_string())
    } else {
        None
    }
}

/// True when `rhs` is a pure `ident + CONST` expression whose base `ident` is never written in `code`.
fn pure_ident_plus_const(rhs: &str, code: &str) -> Option<String> {
    let rhs_stripped = rhs
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim();
    let (a, b) = rhs_stripped.split_once('+')?;
    let a = a.trim();
    let b = b.trim();
    if is_ident(a)
        && !b.is_empty()
        && (b.starts_with("0x")
            || b.starts_with("0X")
            || b.chars().all(|c| c.is_ascii_digit()))
        && count_writes(code, a) == 0
    {
        Some(rhs_stripped.to_string())
    } else {
        None
    }
}

/// Count how many times `ident` is written in `code`: the LHS of an assignment, a compound assignment or `++`/`--`.
/// A pointer a loop steps (`p += 0x194;`) is not one value: inlined, it wrote `arg0 + 0x2CC += 0x194;`.
fn count_writes(code: &str, ident: &str) -> usize {
    let mut count = 0;
    for line in code.lines() {
        if let Some((lhs, _)) = parse_assign_line(line).or_else(|| parse_do_while_assign(line)) {
            if lhs == ident {
                count += 1;
            }
        }
        for at in find_ident_positions(line, ident) {
            let after = line[at + ident.len()..].trim_start();
            let before = line[..at].trim_end();
            let compound = ["++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="];
            if compound.iter().any(|op| after.starts_with(op)) || before.ends_with("++") || before.ends_with("--") {
                count += 1;
            }
        }
    }
    count
}

/// The words from the highest slot at `off` to the top of the target's frame, when nothing the prologue saves lies
/// above it: the size of the buffer no later local bounds (a matrix `spD0` in a `-0x110` frame is 16 words).
fn words_to_the_frame_top(asm: &str, off: usize) -> Option<usize> {
    let number = |text: &str| {
        let text = text.trim();
        match text.strip_prefix("0x") {
            Some(hex) => usize::from_str_radix(hex, 16).ok(),
            None => text.parse().ok(),
        }
    };
    let words = |line: &str| line.rsplit("*/").next().unwrap_or(line).replace(',', " ").split_whitespace().map(str::to_string).collect::<Vec<_>>();
    let frame = asm.lines().find_map(|line| match words(line).as_slice() {
        [op, rd, rs, imm] if op == "addiu" && rd == "$sp" && rs == "$sp" => number(imm.strip_prefix('-')?),
        _ => None,
    })?;
    let saved = asm.lines().any(|line| match words(line).as_slice() {
        [op, reg, place] if matches!(op.as_str(), "sw" | "sdc1" | "swc1" | "sd") => {
            let kept = reg.starts_with("$s") || reg == "$ra" || reg == "$fp" || reg.starts_with("$f2") || reg == "$f30";
            kept && place.strip_suffix("($sp)").and_then(number).is_some_and(|at| at > off && at < frame)
        }
        _ => false,
    });
    let diff = frame.checked_sub(off)?;
    (!saved && diff > 4 && diff % 4 == 0 && diff <= 256).then_some(diff / 4)
}

/// Extract parameter identifiers from the function header before `{`.
fn parse_param_names(header: &str) -> Vec<String> {
    let Some(open) = header.find('(') else {
        return Vec::new();
    };
    let Some(close) = header.rfind(')') else {
        return Vec::new();
    };
    if close <= open {
        return Vec::new();
    }
    let mut out = Vec::new();
    for part in header[open + 1..close].split(',') {
        let p = part.trim();
        if p.is_empty() || p == "void" {
            continue;
        }
        let bytes = p.as_bytes();
        let mut end = bytes.len();
        while end > 0 && bytes[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        let mut start = end;
        while start > 0 && is_ident_char(bytes[start - 1]) {
            start -= 1;
        }
        if start < end {
            let name = &p[start..end];
            if is_ident(name) {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// Clean redundant IDO frame locals (`__repair_unused_frame_*`, one-way param copies,
/// `__base_SYM = &SYM`, relay temps, single-def pure/call temps).
/// Returns `(new_header, new_decl_lines, new_stmt_code, inlined_base_syms)`.
fn clean_ido_locals(
    header: &str,
    decl_lines: &[String],
    stmt_code: &str,
    keep_names: &HashSet<String>,
    inline_multi_use_temps: bool,
) -> (String, Vec<String>, String, Vec<String>) {
    let mut new_header = header.to_string();
    let mut decls: Vec<(Option<Decl>, String)> = decl_lines
        .iter()
        .enumerate()
        .map(|(i, l)| (parse_decl(i, l), l.clone()))
        .collect();
    let mut removed_decls: HashSet<String> = HashSet::new();
    let mut code = stmt_code.to_string();
    let mut inlined_base_syms: Vec<String> = Vec::new();

    // 1. Strip __repair_unused_frame_* fillers.
    for (d, _) in &decls {
        if let Some(decl) = d {
            if decl.name.starts_with("__repair_unused_frame_") {
                removed_decls.insert(decl.name.clone());
            }
        }
    }

    // 2. Fold one-way parameter copy: local `p` assigned once as `p = param_in;` where `param_in`
    //    only appears in that assignment.
    let params: HashSet<String> = parse_param_names(&new_header).into_iter().collect();
    for (d, _) in &decls {
        let Some(decl) = d else { continue };
        if removed_decls.contains(&decl.name) || keep_names.contains(&decl.name) {
            continue;
        }
        if count_writes(&code, &decl.name) != 1 {
            continue;
        }
        let mut matched_param: Option<String> = None;
        let mut new_lines = Vec::new();
        for line in code.split_inclusive('\n') {
            if matched_param.is_none() {
                if let Some((lhs, rhs)) = parse_assign_line(line) {
                    if lhs == decl.name
                        && is_ident(rhs)
                        && params.contains(rhs)
                        && find_ident_positions(&code, rhs).len() == 1
                    {
                        matched_param = Some(rhs.to_string());
                        continue;
                    }
                }
            }
            new_lines.push(line);
        }
        if let Some(param_in) = matched_param {
            code = new_lines.concat();
            new_header = replace_ident(&new_header, &param_in, &decl.name);
            removed_decls.insert(decl.name.clone());
        }
    }

    // 3. Inline `__base_SYM = &SYM;` locals: replace `(*__base_SYM)` and `*__base_SYM` with `SYM`.
    for (d, _) in &decls {
        let Some(decl) = d else { continue };
        if removed_decls.contains(&decl.name) || !decl.name.starts_with("__base_") {
            continue;
        }
        if count_writes(&code, &decl.name) != 1 {
            continue;
        }
        let mut sym_name: Option<String> = None;
        let mut kept_lines = Vec::new();
        for line in code.split_inclusive('\n') {
            if sym_name.is_none() {
                if let Some((lhs, rhs)) = parse_assign_line(line) {
                    if lhs == decl.name {
                        if let Some(rest) = rhs.strip_prefix('&') {
                            let sym = rest.trim();
                            if is_ident(sym) {
                                sym_name = Some(sym.to_string());
                                continue;
                            }
                        }
                    }
                }
            }
            kept_lines.push(line);
        }
        if let Some(sym) = sym_name {
            let candidate_code = kept_lines.concat();
            let paren_deref = format!("(*{})", decl.name);
            let bare_deref = format!("*{}", decl.name);
            let replaced = candidate_code
                .replace(&paren_deref, &sym)
                .replace(&bare_deref, &sym);
            if find_ident_positions(&replaced, &decl.name).is_empty() {
                code = replaced;
                removed_decls.insert(decl.name.clone());
                inlined_base_syms.push(sym);
            }
        }
    }

    // Build lookup of current local types.
    let mut local_types: HashMap<String, String> = HashMap::new();
    for (d, _) in &decls {
        if let Some(decl) = d {
            if !removed_decls.contains(&decl.name) {
                local_types.insert(decl.name.clone(), decl.ty.clone());
            }
        }
    }

    // 4. Relay fold: `tmp = expr; dst = tmp;` where `tmp` is a single-write local and `dst` is a
    //    local not reassigned before `tmp`'s last use. If `dst` is `void *` and `tmp` is `T *`,
    //    upgrade `dst`'s declaration type to `T *` so pointer arithmetic remains valid under IDO.
    loop {
        let mut changed = false;
        let lines: Vec<String> = code.split_inclusive('\n').map(|s| s.to_string()).collect();
        'outer: for i in 0..lines.len().saturating_sub(1) {
            let Some((t_lhs, t_rhs)) = parse_assign_line(&lines[i]) else {
                continue;
            };
            if removed_decls.contains(t_lhs)
                || keep_names.contains(t_lhs)
                || !local_types.contains_key(t_lhs)
                || count_writes(&code, t_lhs) != 1
            {
                continue;
            }
            // Look at the next non-blank line for `dst = tmp;`.
            let mut j = i + 1;
            while j < lines.len() && lines[j].trim().is_empty() {
                j += 1;
            }
            if j >= lines.len() {
                continue;
            }
            let Some((d_lhs, d_rhs)) = parse_assign_line(&lines[j]) else {
                continue;
            };
            if d_rhs != t_lhs
                || d_lhs == t_lhs
                || !local_types.contains_key(d_lhs)
                || count_writes(&code, d_lhs) != 1
            {
                continue;
            }
            let t_name = t_lhs.to_string();
            let d_name = d_lhs.to_string();
            let indent_len = lines[i].len() - lines[i].trim_start().len();
            let indent = &lines[i][..indent_len];
            let nl = if lines[i].ends_with('\n') { "\n" } else { "" };
            let merged_stmt = format!("{}{} = {};{}", indent, d_name, t_rhs, nl);

            let mut rebuilt = String::with_capacity(code.len());
            for (k, l) in lines.iter().enumerate() {
                if k == i {
                    rebuilt.push_str(&merged_stmt);
                } else if k == j {
                    continue;
                } else {
                    rebuilt.push_str(l);
                }
            }
            let rebuilt = replace_ident(&rebuilt, &t_name, &d_name);
            if find_ident_positions(&rebuilt, &t_name).is_empty() {
                // Upgrade `void *dst` to `tmp`'s pointer type if needed for pointer arithmetic.
                if let (Some(d_ty), Some(t_ty)) =
                    (local_types.get(&d_name).cloned(), local_types.get(&t_name).cloned())
                {
                    if d_ty.replace(' ', "") == "void*"
                        && t_ty.contains('*')
                        && t_ty.replace(' ', "") != "void*"
                    {
                        for (d, line) in &mut decls {
                            if let Some(decl) = d {
                                if decl.name == d_name {
                                    let nl = if line.ends_with('\n') { "\n" } else { "" };
                                    let sep = if t_ty.ends_with('*') { "" } else { " " };
                                    *line = format!("{}{}{}{};{}", decl.indent, t_ty, sep, decl.name, nl);
                                    decl.ty = t_ty.clone();
                                }
                            }
                        }
                        local_types.insert(d_name.clone(), t_ty);
                    }
                }
                code = rebuilt;
                removed_decls.insert(t_name.clone());
                local_types.remove(&t_name);
                changed = true;
                break 'outer;
            }
        }
        if !changed {
            break;
        }
    }

    // 5. Inline single-write locals whose RHS is a pure `ident + CONST` expression (where `ident`
    //    is not modified after that line) or a single-use call result (used on the next statement).
    loop {
        let mut changed = false;
        let lines: Vec<String> = code.split_inclusive('\n').map(|s| s.to_string()).collect();
        for i in 0..lines.len() {
            let Some((lhs, rhs)) = parse_assign_line(&lines[i]) else {
                continue;
            };
            if removed_decls.contains(lhs)
                || keep_names.contains(lhs)
                || !local_types.contains_key(lhs)
                || count_writes(&code, lhs) != 1
                || find_ident_positions(rhs, lhs).len() > 0
            {
                continue;
            }
            let rest: String = lines[i + 1..].concat();
            let rest_uses = find_ident_positions(&rest, lhs).len();
            if rest_uses == 0 {
                continue;
            }

            let rhs_stripped = rhs
                .trim()
                .trim_start_matches('(')
                .trim_end_matches(')')
                .trim();
            let is_simple_add = rhs_stripped
                .split_once('+')
                .map(|(a, b)| {
                    let a = a.trim();
                    let b = b.trim();
                    is_ident(a)
                        && (b.starts_with("0x")
                            || b.starts_with("0X")
                            || b.chars().all(|c| c.is_ascii_digit()))
                        && count_writes(&rest, a) == 0
                })
                .unwrap_or(false);

            // Single-use expression used on the immediately following non-blank line.
            let mut next_idx = i + 1;
            while next_idx < lines.len() && lines[next_idx].trim().is_empty() {
                next_idx += 1;
            }
            let used_only_on_next_line = next_idx < lines.len()
                && find_ident_positions(&lines[next_idx], lhs).len() == rest_uses;

            let can_inline = is_simple_add
                || (rest_uses == 1 && used_only_on_next_line)
                || (inline_multi_use_temps
                    && used_only_on_next_line
                    && !rhs.contains('(')
                        || (inline_multi_use_temps
                            && used_only_on_next_line
                            && rhs.starts_with("M2C_FIELD(")));

            if !can_inline {
                continue;
            }

            let lhs_name = lhs.to_string();
            let replacement = if is_simple_add {
                rhs_stripped.to_string()
            } else {
                rhs.to_string()
            };
            let mut rebuilt = String::with_capacity(code.len());
            for (k, l) in lines.iter().enumerate() {
                if k == i {
                    continue;
                } else if k > i {
                    rebuilt.push_str(&replace_ident(l, &lhs_name, &replacement));
                } else {
                    rebuilt.push_str(l);
                }
            }
            if find_ident_positions(&rebuilt, &lhs_name).is_empty() {
                code = rebuilt;
                removed_decls.insert(lhs_name.clone());
                local_types.remove(&lhs_name);
                changed = true;
                break;
            }
        }
        if !changed {
            break;
        }
    }

    if inline_multi_use_temps {
        // 5b. Inline multi-write spill locals whose every write is a straight-line pure
        //     `ident + CONST` expression (e.g. m2c's reused `sp24 = arg0 + 0x1A4; ... sp24 = arg0 + 0x364;`).
        let multi_candidates: Vec<String> = local_types.keys().cloned().collect();
        for name in multi_candidates {
            if removed_decls.contains(&name)
                || keep_names.contains(&name)
                || count_writes(&code, &name) < 2
            {
                continue;
            }
            // Must never be address-taken.
            if code.contains(&format!("&{}", name)) {
                continue;
            }
            let lines: Vec<String> = code.split_inclusive('\n').map(|s| s.to_string()).collect();
            let mut depth = 0i32;
            let mut active_expr: Option<String> = None;
            let mut ok = true;
            let mut rebuilt = String::with_capacity(code.len());
            for l in &lines {
                if let Some((lhs, rhs)) = parse_assign_line(l) {
                    if lhs == name {
                        if depth != 0 {
                            ok = false;
                            break;
                        }
                        if let Some(expr) = pure_ident_plus_const(rhs, &code) {
                            active_expr = Some(expr);
                            continue;
                        } else {
                            ok = false;
                            break;
                        }
                    }
                }
                let uses = find_ident_positions(l, &name);
                if !uses.is_empty() {
                    if let Some(ref expr) = active_expr {
                        // Guard against compound/increment writes like `sp24 += ...` or `sp24++`.
                        if l.contains(&format!("{}++", name))
                            || l.contains(&format!("{}--", name))
                            || l.contains(&format!("{} +=", name))
                            || l.contains(&format!("{} -=", name))
                        {
                            ok = false;
                            break;
                        }
                        rebuilt.push_str(&replace_ident(l, &name, expr));
                    } else {
                        ok = false;
                        break;
                    }
                } else {
                    rebuilt.push_str(l);
                }
                for ch in l.chars() {
                    if ch == '{' {
                        depth += 1;
                    } else if ch == '}' {
                        depth -= 1;
                    }
                }
            }
            if ok && find_ident_positions(&rebuilt, &name).is_empty() {
                code = rebuilt;
                removed_decls.insert(name.clone());
                local_types.remove(&name);
            }
        }

        // 5c. Fold `tmp = rhs; STORE = tmp; if (tmp <op> ...)` -> `if ((STORE = rhs) <op> ...)`
        //     when `tmp` has no other uses.
        loop {
            let mut changed = false;
            let lines: Vec<String> = code.split_inclusive('\n').map(|s| s.to_string()).collect();
            for i in 0..lines.len() {
                let Some((lhs, rhs)) = parse_assign_line(&lines[i]) else {
                    continue;
                };
                if removed_decls.contains(lhs)
                    || keep_names.contains(lhs)
                    || !local_types.contains_key(lhs)
                    || count_writes(&code, lhs) != 1
                    || !find_ident_positions(rhs, lhs).is_empty()
                {
                    continue;
                }
                let mut j = i + 1;
                while j < lines.len() && lines[j].trim().is_empty() {
                    j += 1;
                }
                if j >= lines.len() {
                    continue;
                }
                let Some(store_lhs) = parse_store_of_ident(&lines[j], lhs) else {
                    continue;
                };
                let mut k = j + 1;
                while k < lines.len() && lines[k].trim().is_empty() {
                    k += 1;
                }
                if k >= lines.len() || !lines[k].trim_start().starts_with("if (") {
                    continue;
                }
                if find_ident_positions(&lines[k], lhs).len() != 1 {
                    continue;
                }
                let rest: String = lines[i + 1..].concat();
                if find_ident_positions(&rest, lhs).len() != 2 {
                    continue;
                }
                let lhs_name = lhs.to_string();
                let replacement = format!("({} = {})", store_lhs, rhs);
                let mut rebuilt = String::with_capacity(code.len());
                for (idx, l) in lines.iter().enumerate() {
                    if idx == i || idx == j {
                        continue;
                    } else if idx == k {
                        rebuilt.push_str(&replace_ident(l, &lhs_name, &replacement));
                    } else {
                        rebuilt.push_str(l);
                    }
                }
                if find_ident_positions(&rebuilt, &lhs_name).is_empty() {
                    code = rebuilt;
                    removed_decls.insert(lhs_name.clone());
                    local_types.remove(&lhs_name);
                    changed = true;
                    break;
                }
            }
            if !changed {
                break;
            }
        }

        // 5d. Inline single-def `do { tmp = rhs; } while (0);` locals whose uses all appear on a
        //     single nearby line (within 3 lines, with no calls between def and use), preserving
        //     any `do { ... } while (0);` wrapper on the use line.
        loop {
            let mut changed = false;
            let lines: Vec<String> = code.split_inclusive('\n').map(|s| s.to_string()).collect();
            for i in 0..lines.len() {
                let Some((lhs, rhs)) = parse_do_while_assign(&lines[i]) else {
                    continue;
                };
                if removed_decls.contains(lhs)
                    || keep_names.contains(lhs)
                    || !local_types.contains_key(lhs)
                    || count_writes(&code, lhs) != 1
                    || !find_ident_positions(rhs, lhs).is_empty()
                {
                    continue;
                }
                let rest: String = lines[i + 1..].concat();
                let rest_uses = find_ident_positions(&rest, lhs).len();
                if rest_uses == 0 {
                    continue;
                }
                let mut use_line = None;
                let max_u = (i + 3).min(lines.len().saturating_sub(1));
                for u in (i + 1)..=max_u {
                    if find_ident_positions(&lines[u], lhs).len() == rest_uses {
                        use_line = Some(u);
                        break;
                    }
                }
                let Some(u) = use_line else { continue };
                let lhs_name = lhs.to_string();
                let rhs_str = rhs.to_string();
                let mut rebuilt = String::with_capacity(code.len());
                for (idx, l) in lines.iter().enumerate() {
                    if idx == i {
                        continue;
                    } else if idx == u {
                        rebuilt.push_str(&replace_ident(l, &lhs_name, &rhs_str));
                    } else {
                        rebuilt.push_str(l);
                    }
                }
                if find_ident_positions(&rebuilt, &lhs_name).is_empty() {
                    code = rebuilt;
                    removed_decls.insert(lhs_name.clone());
                    local_types.remove(&lhs_name);
                    changed = true;
                    break;
                }
            }
            if !changed {
                break;
            }
        }
    }

    let final_decls: Vec<String> = decls
        .into_iter()
        .filter(|(d, _)| match d {
            Some(decl) => !removed_decls.contains(&decl.name),
            None => true,
        })
        .map(|(_, line)| line)
        .collect();

    (new_header, final_decls, code, inlined_base_syms)
}

/// Swap `(IDENT != SYM)` -> `(SYM != IDENT)` and `(IDENT == SYM)` -> `(SYM == IDENT)`.
fn swap_sym_compare(code: &str, sym: &str) -> Option<String> {
    let mut out = code.to_string();
    let mut changed = false;
    for op in [" != ", " == "] {
        let needle = format!("{}{}", op, sym);
        let mut search_from = 0;
        while let Some(rel) = out[search_from..].find(&needle) {
            let pos = search_from + rel;
            let after = pos + needle.len();
            if after < out.len() && is_ident_char(out.as_bytes()[after]) {
                search_from = after;
                continue;
            }
            // Scan left for the identifier before `op`.
            let bytes = out.as_bytes();
            let mut end = pos;
            while end > 0 && bytes[end - 1].is_ascii_whitespace() {
                end -= 1;
            }
            let mut start = end;
            while start > 0 && is_ident_char(bytes[start - 1]) {
                start -= 1;
            }
            if start < end {
                let lhs = &out[start..end];
                if is_ident(lhs) {
                    let swapped = format!("{}{}{}", sym, op, lhs);
                    out.replace_range(start..after, &swapped);
                    changed = true;
                    search_from = start + swapped.len();
                    continue;
                }
            }
            search_from = after;
        }
    }
    if changed {
        Some(out)
    } else {
        None
    }
}

/// Split a function body into `(lines, decl_start_line, decl_end_line)`, tolerating blank lines
/// within the leading declaration block.
fn scan_declaration_block(body: &str) -> Option<(Vec<String>, usize, usize)> {
    let lines: Vec<String> = body.split_inclusive('\n').map(|l| l.to_string()).collect();
    let open = lines.iter().position(|l| l.contains('{'))?;
    let mut a = open + 1;
    while a < lines.len() && lines[a].trim().is_empty() {
        a += 1;
    }
    let mut b = a;
    let mut last_decl = a;
    while b < lines.len() {
        if lines[b].trim().is_empty() {
            b += 1;
            continue;
        }
        if is_declaration(&lines[b]) {
            b += 1;
            last_decl = b;
        } else {
            break;
        }
    }
    if last_decl == a {
        return None;
    }
    Some((lines, a, last_decl))
}

/// Merge non-overlapping same-type straight-line non-`sp` locals (`b` defined strictly after
/// `a`'s last use in the same flat statement region) to drop redundant IDO frame slots.
fn merge_non_overlapping_locals(
    decl_lines: &[String],
    stmt_code: &str,
    keep_names: &HashSet<String>,
) -> (Vec<String>, String) {
    let mut decls: Vec<(Option<Decl>, String)> = decl_lines
        .iter()
        .enumerate()
        .map(|(i, l)| (parse_decl(i, l), l.clone()))
        .collect();
    let mut removed: HashSet<String> = HashSet::new();
    let mut code = stmt_code.to_string();

    loop {
        let lines: Vec<String> = code.split_inclusive('\n').map(|s| s.to_string()).collect();
        let mut ranges: Vec<(String, String, usize, usize)> = Vec::new();
        for (d, _) in &decls {
            let Some(decl) = d else { continue };
            if removed.contains(&decl.name)
                || keep_names.contains(&decl.name)
                || decl.is_array
                || decl.sp_off.is_some()
                || count_writes(&code, &decl.name) != 1
                || code.contains(&format!("&{}", decl.name))
            {
                continue;
            }
            let mut def_line = None;
            let mut first_use = None;
            let mut last_use = None;
            for (idx, line) in lines.iter().enumerate() {
                if !find_ident_positions(line, &decl.name).is_empty() {
                    if first_use.is_none() {
                        first_use = Some(idx);
                    }
                    last_use = Some(idx);
                }
                if def_line.is_none() {
                    if let Some((lhs, _)) = parse_assign_line(line) {
                        if lhs == decl.name {
                            def_line = Some(idx);
                        }
                    }
                }
            }
            if let (Some(def_i), Some(first_i), Some(last_i)) = (def_line, first_use, last_use) {
                if first_i == def_i {
                    ranges.push((decl.name.clone(), decl.ty.clone(), def_i, last_i));
                }
            }
        }

        let is_flat_span = |lo: usize, hi: usize| -> bool {
            for l in &lines[lo..=hi] {
                let t = l.trim();
                if t.contains('{')
                    || t.contains('}')
                    || t.starts_with("case ")
                    || t.starts_with("default:")
                    || t.starts_with("goto ")
                    || t.starts_with("for ")
                    || t.starts_with("for(")
                    || t.starts_with("while ")
                    || t.starts_with("while(")
                    || t.starts_with("if ")
                    || t.starts_with("if(")
                    || t.starts_with("else")
                    || t.starts_with("switch ")
                    || t.starts_with("switch(")
                {
                    return false;
                }
            }
            true
        };

        let mut merged_pair: Option<(String, String)> = None;
        'pair: for i in 0..ranges.len() {
            for j in 0..ranges.len() {
                if i == j {
                    continue;
                }
                let (ref a_name, ref a_ty, a_def, a_last) = ranges[i];
                let (ref b_name, ref b_ty, b_def, b_last) = ranges[j];
                if a_ty == b_ty && a_last < b_def && is_flat_span(a_def, b_last) {
                    merged_pair = Some((a_name.clone(), b_name.clone()));
                    break 'pair;
                }
            }
        }

        let Some((keep_name, drop_name)) = merged_pair else {
            break;
        };
        code = replace_ident(&code, &drop_name, &keep_name);
        removed.insert(drop_name);
    }

    let final_decls: Vec<String> = decls
        .into_iter()
        .filter(|(d, _)| match d {
            Some(decl) => !removed.contains(&decl.name),
            None => true,
        })
        .map(|(_, line)| line)
        .collect();
    (final_decls, code)
}

/// Reorder `spXX` declarations descending by `sp_off`, placing `leading_non_sp` non-`sp`
/// declarations above the `spXX` block and the remaining non-`sp` declarations below it.
fn order_sp_decls_top_down(decl_lines: &[String], leading_non_sp: usize) -> Vec<String> {
    let mut sp_decls: Vec<(usize, String)> = Vec::new();
    let mut other_decls: Vec<String> = Vec::new();
    for (i, line) in decl_lines.iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(d) = parse_decl(i, line) {
            if let Some(off) = d.sp_off {
                sp_decls.push((off, line.clone()));
                continue;
            }
        }
        other_decls.push(line.clone());
    }
    sp_decls.sort_by(|a, b| b.0.cmp(&a.0));
    let split = leading_non_sp.min(other_decls.len());
    let mut out = Vec::with_capacity(other_decls.len() + sp_decls.len());
    out.extend_from_slice(&other_decls[..split]);
    for (_, line) in sp_decls {
        out.push(line);
    }
    out.extend_from_slice(&other_decls[split..]);
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let asm: String = asm.iter().collect();
    let Some((s, e)) = find(source, name) else {
        return Vec::new();
    };
    let body: String = source[s..e].iter().collect();
    let Some((all_lines, decl_start, decl_end)) = scan_declaration_block(&body) else {
        return Vec::new();
    };

    let header: String = all_lines[..decl_start].concat();
    let decl_lines: Vec<String> = all_lines[decl_start..decl_end].to_vec();
    let stmt_code: String = all_lines[decl_end..].concat();

    let parsed: Vec<Decl> = decl_lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| parse_decl(i, l))
        .collect();

    // Collect all `spXX` offsets to infer the gap above an address-taken scalar `spXX`.
    let all_sp_offsets: Vec<usize> = parsed.iter().filter_map(|d| d.sp_off).collect();
    let has_unused_fillers = parsed
        .iter()
        .any(|d| d.name.starts_with("__repair_unused_frame_"));

    // Candidate address-taken 4-byte scalar locals (`spXX` used ONLY as `&spXX`).
    let mut raw_targets: Vec<(Decl, Vec<usize>)> = Vec::new();
    let mut sibling_sizes: Vec<usize> = Vec::new();
    for d in &parsed {
        if d.is_array || d.is_ptr || !is_word_scalar_type(&d.ty) {
            continue;
        }
        let Some(off) = d.sp_off else { continue };
        if !is_only_address_taken(&stmt_code, &d.name) {
            continue;
        }
        let next_off = all_sp_offsets
            .iter()
            .copied()
            .filter(|&o| o > off)
            .min();
        let mut sizes: Vec<usize> = Vec::new();
        if next_off.is_none() {
            sizes.extend(words_to_the_frame_top(&asm, off));
        }
        if let Some(hi) = next_off {
            let diff = hi - off;
            if diff > 4 && diff % 4 == 0 && diff <= 256 {
                let words = diff / 4;
                sizes.push(words);
                if !sibling_sizes.contains(&words) {
                    sibling_sizes.push(words);
                }
            }
        }
        raw_targets.push((d.clone(), sizes));
    }

    let mut targets: Vec<(Decl, Vec<usize>)> = Vec::new();
    for (d, mut sizes) in raw_targets {
        if sizes.is_empty() {
            if !sibling_sizes.is_empty() {
                sizes.extend_from_slice(&sibling_sizes);
            } else if has_unused_fillers {
                sizes.extend([16, 12, 8, 4, 3]);
            }
        }
        if !sizes.is_empty() {
            targets.push((d, sizes));
        }
    }

    if targets.is_empty() {
        return Vec::new();
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_cand = |new_body: String| -> bool {
        if new_body != body && seen.insert(new_body.clone()) {
            let mut t: Vec<char> = source[..s].to_vec();
            t.extend(new_body.chars());
            t.extend_from_slice(&source[e..]);
            out.push((cs(FAMILY), t));
        }
        out.len() >= LIMIT
    };

    // When 2+ address-taken `spXX` scalars exist, promote all of them together first, clean
    // redundant/non-overlapping locals, and sort `spXX` declarations top-down by offset.
    if targets.len() >= 2 {
        let mut keep_names: HashSet<String> = parsed
            .iter()
            .filter(|d| d.sp_off.is_some())
            .map(|d| d.name.clone())
            .collect();
        let mut promoted_stmt = stmt_code.clone();
        let mut promoted_decls = decl_lines.clone();
        for (target, sizes) in &targets {
            keep_names.insert(target.name.clone());
            promoted_stmt = strip_address_of(&promoted_stmt, &target.name);
            let nl = if promoted_decls[target.idx].ends_with('\n') {
                "\n"
            } else {
                ""
            };
            promoted_decls[target.idx] = format!(
                "{}{} {}[{}];{}",
                target.indent, target.ty, target.name, sizes[0], nl
            );
        }

        for inline_multi in [true, false] {
            let (new_hdr, cleaned_decls, cleaned_stmt, _) = clean_ido_locals(
                &header,
                &promoted_decls,
                &promoted_stmt,
                &keep_names,
                inline_multi,
            );
            let (merged_decls, merged_stmt) =
                merge_non_overlapping_locals(&cleaned_decls, &cleaned_stmt, &keep_names);

            let non_sp_count = merged_decls
                .iter()
                .enumerate()
                .filter(|(i, l)| {
                    !l.trim().is_empty()
                        && parse_decl(*i, l).map(|d| d.sp_off.is_none()).unwrap_or(true)
                })
                .count();
            for leading in 0..=non_sp_count.min(3) {
                let ordered = order_sp_decls_top_down(&merged_decls, leading);
                let decl_block: String = ordered.concat();
                let new_body = format!("{}{}{}", new_hdr, decl_block, merged_stmt);
                if push_cand(new_body) {
                    return out;
                }
            }
        }
    }

    for (target, sizes) in targets {
        let mut keep_names = HashSet::new();
        keep_names.insert(target.name.clone());

        for &count in &sizes {
            let promoted_stmt = strip_address_of(&stmt_code, &target.name);
            let mut promoted_decls = decl_lines.clone();
            let nl = if promoted_decls[target.idx].ends_with('\n') {
                "\n"
            } else {
                ""
            };
            promoted_decls[target.idx] = format!(
                "{}{} {}[{}];{}",
                target.indent, target.ty, target.name, count, nl
            );

            for inline_multi in [true, false] {
                let (new_hdr, cleaned_decls, cleaned_stmt, base_syms) = clean_ido_locals(
                    &header,
                    &promoted_decls,
                    &promoted_stmt,
                    &keep_names,
                    inline_multi,
                );
                let decl_block: String = cleaned_decls.concat();
                let new_body = format!("{}{}{}", new_hdr, decl_block, cleaned_stmt);
                if push_cand(new_body) {
                    return out;
                }

                // If we inlined `(*__base_SYM)` -> `SYM`, also emit a variant flipping
                // `LHS != SYM` -> `SYM != LHS` to preserve IDO's `beql`/`bnel` register order.
                for sym in &base_syms {
                    if let Some(swapped_stmt) = swap_sym_compare(&cleaned_stmt, sym) {
                        let swapped_body = format!("{}{}{}", new_hdr, decl_block, swapped_stmt);
                        if push_cand(swapped_body) {
                            return out;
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
        "ido_outparam_array_promote.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promotes_sp30_outparam_and_cleans_ido_frame_locals() {
        let src = "\
void func_803169EC(s32 arg0_in, u8 arg1) {
  s32 sp74;
    s32 arg0;
    s32 __repair_unused_frame_1;
    s32 __repair_unused_frame_2;
    s32 __repair_unused_frame_3;
    s32 __repair_unused_frame_4;
    s32 __repair_unused_frame_5;
    s32 __repair_unused_frame_6;
    s32 __repair_unused_frame_7;
    void *sp70;
    M2C_UNK sp30;
    s32 sp28;
    s32 sp24;
    s32 temp_a0;
    s32 temp_a1;
    s32 temp_v0_2;
    u8 *temp_v0;
    void *temp_v1;
    u8 *__base_D_8032B704;
  arg0 = arg0_in;

    __base_D_8032B704 = &D_8032B704;

    sp74 = D_8032AA74;
    temp_v0 = func_802AEDD4(D_8032AA74, 1);
    sp70 = temp_v0;
    temp_v1 = M2C_FIELD(temp_v0, M2C_UNK **, 0x1A0);
    M2C_FIELD(temp_v1, M2C_UNK (**)(void *, M2C_UNK *), 0x64)(M2C_FIELD(temp_v1, s16 *, 0x60) + temp_v0, &sp30);
    if ((func_80317D90(sp70) != 0) && (func_803173BC(sp70) == 0) && (arg1 != (*__base_D_8032B704))) {
        if (arg1 != 0) {
            temp_v0_2 = func_80305E10(0x12C, 0);
            temp_a0 = (sp74 + 0x8F4);
            temp_a1 = arg0 + 0x1B8;
            sp24 = temp_a1;
            sp28 = temp_a0;
            if (func_803021B8(temp_a0, temp_a1, 0x29, temp_v0_2, 8) != 0) {
                func_803025AC(temp_a0, sp24, 0x3F4CCCCD);
                func_803026EC(sp28, sp24, 0);
            }
            func_80302558(sp28, sp24, &sp30);
        } else {
            func_80302394(sp74 + 0x8F4, arg0 + 0x1B8);
        }
        (*__base_D_8032B704) = arg1;
    }
}
";
        let res = variants(&cs(src), &cs("func_803169EC"), &[]);
        assert!(!res.is_empty());
        assert!(res.iter().all(|(f, _)| f.iter().collect::<String>() == FAMILY));

        let has_exact_shape = res.iter().any(|(_, cand)| {
            let s: String = cand.iter().collect();
            s.contains("void func_803169EC(s32 arg0, u8 arg1)")
                && s.contains("u8 *sp70;")
                && s.contains("M2C_UNK sp30[16];")
                && !s.contains("__repair_unused_frame_")
                && !s.contains("__base_D_8032B704")
                && !s.contains("&sp30")
                && s.contains("D_8032B704 != arg1")
                && !s.contains("temp_v1")
                && !s.contains("sp28")
                && !s.contains("sp24")
        });
        assert!(
            has_exact_shape,
            "expected promoted sp30[16], cleaned IDO locals, and swapped compare operand"
        );
    }

    #[test]
    fn promotes_sp30_and_cleans_multi_write_spill_store_if_and_do_while_temp() {
        let src = "\
void func_802BD30C(u8 *arg0) {
    f32 sp30;
    s32 __repair_unused_frame_0;
    void *sp24;
    s32 temp_v0;
    void *temp_a0;
    void *temp_v0_2;
    void *temp_v1;

    temp_v0 = func_8021BA90();
    (*(s32 *)((s8 *)arg0 + 4)) = temp_v0;
    if (temp_v0 == 0xFFFF) {
        func_80231A24();
    }
    do { temp_v0_2 = (*(s32 **)((s8 *)arg0 + 0x27C)); } while (0);
    temp_v1 = arg0 + 0x1A4;
    (*(s32 **)((s8 *)arg0 + 0xC)) = temp_v1;
    sp24 = temp_v1;
    do { (*(s32 (**)(void *, s32))((s8 *)temp_v0_2 + 0x24))((*(s16 *)((s8 *)temp_v0_2 + 0x20)) + arg0 + 0x1A4, 1); } while (0);
    func_802D2774(sp24, 1U);
    math_mtx4Identity(&sp30);
    temp_a0 = arg0 + 0x364;
    sp24 = temp_a0;
    func_802C49A0((arg0 + 0x364), 0x2E, &sp30, 5);
    func_802C578C(sp24, 120.0f);
}
";
        let res = variants(&cs(src), &cs("func_802BD30C"), &[]);
        assert!(!res.is_empty());
        let has_exact_shape = res.iter().any(|(_, cand)| {
            let s: String = cand.iter().collect();
            s.contains("f32 sp30[16];")
                && !s.contains("__repair_unused_frame_")
                && !s.contains("sp24")
                && !s.contains("temp_v0")
                && !s.contains("temp_a0")
                && !s.contains("temp_v1")
                && !s.contains("&sp30")
                && s.contains("if (((*(s32 *)((s8 *)arg0 + 4)) = func_8021BA90()) == 0xFFFF)")
                && s.contains("func_802D2774(arg0 + 0x1A4, 1U);")
                && s.contains("func_802C578C(arg0 + 0x364, 120.0f);")
        });
        assert!(
            has_exact_shape,
            "expected sp30[16] with sp24, temp_v0, and temp_v0_2 eliminated"
        );
    }

    #[test]
    fn promotes_multiple_outparam_buffers_merges_locals_and_orders_sp_decls() {
        let src = "\
void f(void *arg0, s32 arg1, void *arg2) {
    void *temp_v0;
    f32 sp34;
    u32 sp78;
    f32 sp30;
    f32 temp_fa0;
    long sp38;

    u8 *temp_v0_3;
    register u8 *temp_v1;
    u8 *temp_v1_2;
    register void *temp_v1_3;

    switch (arg1) {
    case 5:
        if ((*(u16 *)((char *)(arg0) + 0x10)) != 2) {
            do { temp_v1 = (*(s32 **)((char *)(arg0) + 0xC)); } while (0);
            temp_v0 = (*(s32 **)((char *)(temp_v1) + 0xD8));
            temp_fa0 = -(*(f32 (**)(void *))((char *)(temp_v0) + 0x6C))((*(s16 *)((char *)(temp_v0) + 0x68)) + temp_v1) * 0.5f;
            sp34 = temp_fa0;
            sp30 = h(temp_fa0) * 8.0f;
            k(arg2, sp30, -42.56f, h(sp34 + g_val) * 8.0f);
            return;
        }
        return;
    case 9:
        temp_v1_2 = (*(s32 **)((char *)(arg0) + 0xC));
        temp_v0 = (*(s32 **)((char *)(temp_v1_2) + 0xD8));
        (*(s32 (**)(void *, s32 *))((char *)(temp_v0) + 0x14))((*(s16 *)((char *)(temp_v0) + 0x10)) + temp_v1_2, &sp78);
        temp_v0_3 = m((*(s32 **)((char *)(arg0) + 0xE8)));
        temp_v1_3 = (*(s32 **)((char *)(temp_v0_3) + 0xD8));
        (*(s32 (**)(void *, s32 *))((char *)(temp_v1_3) + 0x14))((*(s16 *)((char *)(temp_v1_3) + 0x10)) + temp_v0_3, &sp38);
        n(arg2, &sp78, &sp38);
    default:
        return;
    }
}
";
        let res = variants(&cs(src), &cs("f"), &[]);
        assert!(!res.is_empty());
        let has_exact_shape = res.iter().any(|(_, cand)| {
            let s: String = cand.iter().collect();
            let pos_sp78 = s.find("u32 sp78[16];");
            let pos_sp38 = s.find("long sp38[16];");
            let pos_sp34 = s.find("f32 sp34;");
            let pos_sp30 = s.find("f32 sp30;");
            let pos_v0 = s.find("void *temp_v0;");
            let pos_v1 = s.find("register u8 *temp_v1;");
            let pos_v1_2 = s.find("u8 *temp_v1_2;");
            let pos_v1_3 = s.find("register void *temp_v1_3;");
            matches!(
                (pos_v0, pos_v1, pos_sp78, pos_sp38, pos_sp34, pos_sp30, pos_v1_2, pos_v1_3),
                (Some(a), Some(b), Some(c), Some(d), Some(e), Some(f), Some(g), Some(h))
                    if a < b && b < c && c < d && d < e && e < f && f < g && g < h
            ) && !s.contains("temp_fa0")
                && !s.contains("temp_v0_3")
                && !s.contains("&sp78")
                && !s.contains("&sp38")
                && s.contains("n(arg2, sp78, sp38);")
        });
        assert!(
            has_exact_shape,
            "expected combined sp78[16]+sp38[16] promotion, relay+non-overlapping local merge, and top-down sp ordering"
        );
    }

    #[test]
    fn ignores_scalar_used_directly() {
        let src = "\
void f(void) {
    s32 sp70;
    s32 sp30;

    sp30 = 1;
    g(&sp30);
}
";
        let res = variants(&cs(src), &cs("f"), &[]);
        assert!(res.is_empty());
    }

    #[test]
    fn a_stepped_pointer_stays_and_the_top_slot_reaches_the_frame_top() {
        let src = "\
void probe(u8 *arg0) {
    f32 spD0;
    u8 *var_s0;
    s32 var_s1;

    var_s0 = arg0 + 0x2CC;
    var_s1 = 0;
    do {
        f(var_s0, &spD0);
        var_s0 += 0x194;
        var_s1++;
    } while (var_s1 != 4);
}
";
        let asm = "addiu $sp, $sp, -0x110\nsw $ra, 0x2C($sp)\nsw $s0, 0x18($sp)\n";
        let out = variants(&cs(src), &cs("probe"), &cs(asm));
        assert!(!out.is_empty());
        for (_, child) in &out {
            let child: String = child.iter().collect();
            assert!(child.contains("f32 spD0[16];"), "{child}");
            assert!(child.contains("var_s0 += 0x194;"), "{child}");
        }
    }
}
