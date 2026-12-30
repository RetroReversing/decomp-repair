//! write_only_slot_promote: drop write-only (dead-store) scalar locals and promote a later
//! same-type scalar declaration into the vacated declaration slot.
//!
//! IDO 7.1 (N64, `-O2 -mips2 -G 0`): IDO assigns stack home slots to local variables from the top
//! of the frame downward in declaration order, and write-only locals (`sp24 = var_fv0;`,
//! `sp20 = var_fv1;`, never read) still reserve 4-byte frame slots. When m2c emits such a
//! write-only local above another spilled local (`f32 var_fv0; f32 sp24; f32 sp1C; f32 var_fv1;`),
//! dropping the write-only locals alone shifts `sp1C` up into `sp24`'s slot (regressing the score),
//! while reordering declarations without dropping them leaves the dead stores and has too many
//! pairs for `priority_tie_declaration_order`. Doing both together — dropping all write-only
//! scalar locals and promoting a later same-type scalar local into a vacated slot — restores the
//! exact IDO 7.1 spill offset in one step (score 12 -> 0 on a 291-instruction IDO 7.1 function).
use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "write_only_slot_promote";
const LIMIT: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 163,
    lanes: &["draft", "beam", "local"],
    archs: &[],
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

/// Parse a single-variable scalar declaration line (e.g. `f32 sp24;` or `u8 *ptr;`) into
/// `(normalized_type, var_name)`. Rejects arrays, multi-variable declarations, initialisers, and
/// function pointers.
fn parse_scalar_decl(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    if !t.ends_with(';')
        || t.contains('[')
        || t.contains(',')
        || t.contains('=')
        || t.contains('(')
        || t.contains('{')
        || t.contains('}')
    {
        return None;
    }
    let body = t[..t.len() - 1].trim();
    let name_start = body
        .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .map_or(0, |i| i + 1);
    let name = &body[name_start..];
    if !is_ident(name) {
        return None;
    }
    let ty_raw = body[..name_start].trim();
    if ty_raw.is_empty() {
        return None;
    }
    let mut ty = String::new();
    let mut prev_space = false;
    for ch in ty_raw.chars() {
        if ch.is_whitespace() {
            if !prev_space && !ty.is_empty() {
                ty.push(' ');
                prev_space = true;
            }
        } else {
            ty.push(ch);
            prev_space = false;
        }
    }
    let ty = ty.trim().to_string();
    if matches!(
        ty.as_str(),
        "return" | "goto" | "break" | "continue" | "case" | "default" | "else"
    ) {
        return None;
    }
    Some((ty, name.to_string()))
}

/// Return byte offsets of whole-identifier occurrences of `ident` in `line`, ignoring member
/// accesses (`.ident` or `->ident`).
fn ident_positions(line: &str, ident: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let ib = ident.as_bytes();
    if ib.is_empty() || bytes.len() < ib.len() {
        return out;
    }
    let mut i = 0;
    while i + ib.len() <= bytes.len() {
        if &bytes[i..i + ib.len()] == ib {
            let left_ok = i == 0 || !is_ident_char(bytes[i - 1]);
            let right_ok = i + ib.len() == bytes.len() || !is_ident_char(bytes[i + ib.len()]);
            if left_ok && right_ok {
                let mut prev = i;
                while prev > 0 && bytes[prev - 1].is_ascii_whitespace() {
                    prev -= 1;
                }
                let is_member = (prev > 0 && bytes[prev - 1] == b'.')
                    || (prev >= 2 && bytes[prev - 2] == b'-' && bytes[prev - 1] == b'>');
                if !is_member {
                    out.push(i);
                }
            }
            i += ib.len();
        } else {
            i += 1;
        }
    }
    out
}

/// A right-hand side with no side effects: no call (other than `sizeof`), no `++`/`--`, no nested
/// assignment.
fn is_pure_rhs(expr: &str) -> bool {
    if expr.is_empty() || expr.contains("++") || expr.contains("--") {
        return false;
    }
    let cleaned = expr
        .replace("==", "")
        .replace("!=", "")
        .replace("<=", "")
        .replace(">=", "");
    if cleaned.contains('=') {
        return false;
    }
    // Reject calls: `<ident> (` unless the identifier is `sizeof`.
    let bytes = cleaned.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && is_ident_char(bytes[i]) {
                i += 1;
            }
            let word = &cleaned[start..i];
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'(' && word != "sizeof" {
                return false;
            }
        } else {
            i += 1;
        }
    }
    true
}

/// If `line` is a standalone plain assignment `ident = expr;` with a pure `expr` that does not
/// mention `ident`, return `Some(rhs)`.
fn parse_pure_assign_to<'a>(line: &'a str, ident: &str) -> Option<&'a str> {
    let t = line.trim();
    if !t.ends_with(';') {
        return None;
    }
    let inner = t[..t.len() - 1].trim();
    let eq = inner.find('=')?;
    if inner[eq..].starts_with("==") {
        return None;
    }
    let lhs = inner[..eq].trim();
    let rhs = inner[eq + 1..].trim();
    if lhs != ident || !is_pure_rhs(rhs) || !ident_positions(rhs, ident).is_empty() {
        return None;
    }
    Some(rhs)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else {
        return vec![];
    };
    let body: String = source[s..e].iter().collect();
    let Some((lines, a, b)) = declaration_block(&body) else {
        return vec![];
    };
    if b <= a + 1 {
        return vec![];
    }

    let mut decls: Vec<(usize, String, String)> = Vec::new();
    for idx in a..b {
        if let Some((ty, var)) = parse_scalar_decl(&lines[idx]) {
            decls.push((idx, ty, var));
        }
    }
    if decls.len() < 2 {
        return vec![];
    }

    // Find all write-only scalar locals: every body line mentioning `var` is a pure standalone
    // assignment `var = expr;`, with at least one such assignment.
    let mut write_only: Vec<(usize, String, String, Vec<usize>)> = Vec::new();
    let mut rhs_idents: Vec<String> = Vec::new();
    for (decl_idx, ty, var) in &decls {
        let mut assign_lines = Vec::new();
        let mut ok = true;
        for line_idx in b..lines.len() {
            if ident_positions(&lines[line_idx], var).is_empty() {
                continue;
            }
            if let Some(rhs) = parse_pure_assign_to(&lines[line_idx], var) {
                assign_lines.push(line_idx);
                if is_ident(rhs) && !rhs_idents.iter().any(|x| x == rhs) {
                    rhs_idents.push(rhs.to_string());
                }
            } else {
                ok = false;
                break;
            }
        }
        let code: Vec<char> = lines[b..].concat().chars().collect();
        if ok && !assign_lines.is_empty() && !super::mirror_local_drop::reached_by_address(&code, &cs(var)) {
            write_only.push((*decl_idx, ty.clone(), var.clone(), assign_lines));
        }
    }
    if write_only.is_empty() {
        return vec![];
    }

    let mut drop_lines: Vec<bool> = vec![false; lines.len()];
    for (decl_idx, _, _, assign_lines) in &write_only {
        drop_lines[*decl_idx] = true;
        for &li in assign_lines {
            drop_lines[li] = true;
        }
    }

    // Collect (priority, w_decl_idx, r_decl_idx) pairs where promoting `r` into `w`'s vacated
    // declaration slot actually changes the relative declaration order of remaining locals.
    let mut candidates: Vec<(usize, usize, usize)> = Vec::new();
    for (w_idx, w_ty, _, _) in &write_only {
        for (r_idx, r_ty, r_var) in &decls {
            if *r_idx <= *w_idx || drop_lines[*r_idx] || r_ty != w_ty {
                continue;
            }
            let has_intervening = ((*w_idx + 1)..*r_idx).any(|i| !drop_lines[i]);
            if !has_intervening {
                continue;
            }
            // Prioritize locals that appear as the RHS of a dead-store local (e.g. `sp20 = var_fv1;`).
            let prio = if rhs_idents.iter().any(|x| x == r_var) {
                0
            } else {
                1
            };
            candidates.push((prio, *w_idx, *r_idx));
        }
    }
    candidates.sort_by_key(|&(prio, w_idx, r_idx)| (prio, w_idx, r_idx));

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for (_, w_idx, r_idx) in candidates {
        if out.len() >= LIMIT {
            break;
        }
        let mut new_lines: Vec<String> = Vec::with_capacity(lines.len());
        for (i, line) in lines.iter().enumerate() {
            if i == w_idx {
                new_lines.push(lines[r_idx].clone());
            } else if i == r_idx || drop_lines[i] {
                continue;
            } else {
                new_lines.push(line.clone());
            }
        }
        let text: String = new_lines.concat();
        let mut t: Vec<char> = source[..s].to_vec();
        t.extend(text.chars());
        t.extend_from_slice(&source[e..]);
        if t != source && !out.iter().any(|(_, existing)| existing == &t) {
            out.push((cs(FAMILY), t));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "write_only_slot_promote.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn drops_write_only_locals_and_promotes_spilled_float_into_vacated_slot() {
        let src = "\
void f(void *arg0, void *arg1, void *arg2) {
    f32 var_fv0;
    f32 sp24;
    f32 sp1C;
    f32 var_fv1;
    f32 sp20;

    var_fv0 = *(f32 *)((char *)arg0 + 0x14);
    var_fv1 = *(f32 *)((char *)arg0 + 8);
    sp1C = *(f32 *)((char *)arg2 + 8);
    if (sp1C <= var_fv1) {
        sp20 = var_fv1;
        g(arg1, var_fv1, arg2);
    }
    if (var_fv0 <= sp1C) {
        sp24 = var_fv0;
        g(arg1, var_fv0, arg2);
    }
}
";
        let out = all(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    f32 var_fv0;\n    f32 var_fv1;\n    f32 sp1C;\n\n"));
        assert!(!out[0].contains("sp24"));
        assert!(!out[0].contains("sp20"));
    }

    #[test]
    fn ignores_read_locals_and_impure_assignments() {
        let read_src = "\
void f(void) {
    f32 a;
    f32 b;
    f32 c;
    a = 1.0f;
    b = a;
    c = b;
    g(c);
}
";
        assert!(all(read_src).is_empty());

        let impure_src = "\
void f(void) {
    f32 sp24;
    f32 sp1C;
    f32 var_fv1;
    sp24 = h();
    sp1C = 1.0f;
    var_fv1 = 2.0f;
    g(sp1C, var_fv1);
}
";
        assert!(all(impure_src).is_empty());
    }
    #[test]
    fn a_store_read_through_a_lower_slots_address_stays() {
        let body = |used: &str| format!("void f(s32 a) {{\n    s32 sp24;\n    s32 sp20;\n    s32 v;\n    s32 w;\n\n    sp24 = a;\n    v = g({used});\n    w = v;\n    h(w);\n}}\n");
        let made = |used: &str| variants(&cs(&body(used)), &cs("f")).len();
        assert_eq!(made("&sp20"), 0);
        assert!(made("sp20") > 0);
    }
}
