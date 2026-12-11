//! spill_copy_slot_promote: fold a single-assignment copy `dst = src;` into `src` and promote
//! `src`'s declaration to `dst`'s declaration position.
//!
//! IDO 7.1 (N64, `-O2 -mips2 -G 0`): IDO assigns stack home slots to local variables from the top
//! of the frame downward in declaration order. When m2c splits a spilled scalar into a stack-named
//! copy declared above an array (`f32 sp84; char sp44[0x40]; f32 var_fv0; ... sp84 = var_fv0;
//! call1(sp44); call2(sp44, sp84);`), IDO copy-propagates `var_fv0` and spills it to `var_fv0`'s
//! own lower home slot (`0x40($sp)`) instead of `sp84`'s higher slot (`0x84($sp)`), while keeping
//! `0x84($sp)` reserved for `sp84`. Moving `var_fv0`'s declaration up alone leaves both locals
//! above the array (shifting `sp44`), and merging `sp84` into `var_fv0` alone keeps `var_fv0`
//! below the array (leaving the spill at `0x40($sp)`). Doing both together (dropping `sp84 =
//! var_fv0;` and moving `var_fv0`'s declaration into `sp84`'s slot) restores the exact stack
//! layout (score 2 -> 0 on a 71-instruction IDO 7.1 function).
use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "spill_copy_slot_promote";
const LIMIT: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 162,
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

/// Parse a single-variable scalar declaration line (e.g. `f32 sp84;` or `u8 *ptr;`) into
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
    // Split trailing identifier from type prefix (including any pointer `*`s).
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
    // Normalize whitespace in type (preserving `*` tokens).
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
    Some((ty.trim().to_string(), name.to_string()))
}

/// Parse a standalone copy statement line `dst = src;` into `(dst, src)`.
fn parse_plain_copy(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    if !t.ends_with(';') {
        return None;
    }
    let inner = t[..t.len() - 1].trim();
    let eq = inner.find('=')?;
    // Reject `==`, `!=`, `<=`, `>=`, `+=`, etc.
    if inner[eq..].starts_with("==") {
        return None;
    }
    let lhs = inner[..eq].trim();
    let rhs = inner[eq + 1..].trim();
    if is_ident(lhs) && is_ident(rhs) && lhs != rhs {
        Some((lhs, rhs))
    } else {
        None
    }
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
                // Skip member accesses `.ident` or `->ident`.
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

fn has_address_of(line: &str, ident: &str) -> bool {
    let bytes = line.as_bytes();
    for pos in ident_positions(line, ident) {
        let mut p = pos;
        while p > 0 && bytes[p - 1].is_ascii_whitespace() {
            p -= 1;
        }
        if p > 0 && bytes[p - 1] == b'&' && (p < 2 || bytes[p - 2] != b'&') {
            return true;
        }
    }
    false
}

/// Check whether `ident` is written (assigned or incremented/decremented) on `line`.
fn is_written_on_line(line: &str, ident: &str) -> bool {
    let bytes = line.as_bytes();
    for pos in ident_positions(line, ident) {
        // Check prefix `++ident` or `--ident`.
        let mut p = pos;
        while p > 0 && bytes[p - 1].is_ascii_whitespace() {
            p -= 1;
        }
        if p >= 2
            && ((bytes[p - 2] == b'+' && bytes[p - 1] == b'+')
                || (bytes[p - 2] == b'-' && bytes[p - 1] == b'-'))
        {
            return true;
        }
        // Check suffix `ident++`, `ident--`, `ident =`, `ident +=`, etc.
        let mut q = pos + ident.len();
        while q < bytes.len() && bytes[q].is_ascii_whitespace() {
            q += 1;
        }
        if q >= bytes.len() {
            continue;
        }
        if q + 1 < bytes.len()
            && ((bytes[q] == b'+' && bytes[q + 1] == b'+')
                || (bytes[q] == b'-' && bytes[q + 1] == b'-'))
        {
            return true;
        }
        if bytes[q] == b'=' && (q + 1 >= bytes.len() || bytes[q + 1] != b'=') {
            return true;
        }
        if q + 1 < bytes.len()
            && matches!(
                bytes[q],
                b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^'
            )
            && bytes[q + 1] == b'='
        {
            return true;
        }
        if q + 2 < bytes.len()
            && ((bytes[q] == b'<' && bytes[q + 1] == b'<')
                || (bytes[q] == b'>' && bytes[q + 1] == b'>'))
            && bytes[q + 2] == b'='
        {
            return true;
        }
    }
    false
}

fn replace_ident(line: &str, from: &str, to: &str) -> String {
    let positions = ident_positions(line, from);
    if positions.is_empty() {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len());
    let mut last = 0;
    for pos in positions {
        out.push_str(&line[last..pos]);
        out.push_str(to);
        last = pos + from.len();
    }
    out.push_str(&line[last..]);
    out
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

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for copy_idx in b..lines.len() {
        if out.len() >= LIMIT {
            break;
        }
        let Some((dst, src)) = parse_plain_copy(&lines[copy_idx]) else {
            continue;
        };
        let Some(&(dst_idx, ref dst_ty, _)) = decls.iter().find(|(_, _, n)| n == dst) else {
            continue;
        };
        let Some(&(src_idx, ref src_ty, _)) = decls.iter().find(|(_, _, n)| n == src) else {
            continue;
        };
        // Only promote when dst is declared earlier than src and they have the same scalar type.
        if dst_idx >= src_idx || dst_ty != src_ty {
            continue;
        }

        // Neither variable may have its address taken anywhere in the body.
        if (b..lines.len()).any(|i| has_address_of(&lines[i], dst) || has_address_of(&lines[i], src))
        {
            continue;
        }

        // `dst` must not be mentioned before the copy line.
        if (b..copy_idx).any(|i| !ident_positions(&lines[i], dst).is_empty()) {
            continue;
        }

        // `dst` must be read at least once after the copy line and never written again.
        let mut last_dst_use = None;
        let mut dst_written_again = false;
        for i in (copy_idx + 1)..lines.len() {
            if !ident_positions(&lines[i], dst).is_empty() {
                last_dst_use = Some(i);
                if is_written_on_line(&lines[i], dst) {
                    dst_written_again = true;
                    break;
                }
            }
        }
        let Some(last_use) = last_dst_use else {
            continue;
        };
        if dst_written_again {
            continue;
        }

        // `src` must not be overwritten between the copy and the last use of `dst`.
        if ((copy_idx + 1)..=last_use).any(|i| is_written_on_line(&lines[i], src)) {
            continue;
        }

        // Build the transformed function body:
        // 1. Move `src`'s declaration line into `dst`'s declaration slot.
        // 2. Drop `src`'s original declaration line and the `dst = src;` copy line.
        // 3. Replace remaining occurrences of `dst` with `src`.
        let mut new_lines: Vec<String> = Vec::with_capacity(lines.len() - 2);
        for (i, line) in lines.iter().enumerate() {
            if i == dst_idx {
                new_lines.push(lines[src_idx].clone());
            } else if i == src_idx || i == copy_idx {
                continue;
            } else if i > copy_idx {
                new_lines.push(replace_ident(line, dst, src));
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
        "spill_copy_slot_promote.variants" => {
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
    fn folds_spill_copy_and_promotes_source_declaration_above_array() {
        let src = "\
void f(void *arg0) {
    f32 sp84;
    char sp44[0x40];
    f32 var_fv0;

    if (1) {
        var_fv0 = 2.5f;
    } else {
        var_fv0 = -2.5f;
    }
    sp84 = var_fv0;
    call1(arg0, sp44);
    call2(sp44, sp84);
}
";
        let out = all(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    f32 var_fv0;\n    char sp44[0x40];\n"));
        assert!(!out[0].contains("sp84"));
        assert!(out[0].contains("call2(sp44, var_fv0);"));
    }

    #[test]
    fn skips_when_source_is_reassigned_before_last_dst_use() {
        let src = "\
void f(void) {
    s32 sp20;
    char buf[0x20];
    s32 tmp;

    tmp = 1;
    sp20 = tmp;
    tmp = 2;
    call(buf, sp20, tmp);
}
";
        assert!(all(src).is_empty());
    }

    #[test]
    fn skips_when_address_taken_or_already_ordered() {
        let addr_taken = "\
void f(void) {
    f32 sp20;
    char buf[0x20];
    f32 x;

    x = 1.0f;
    sp20 = x;
    call(&sp20, buf);
}
";
        assert!(all(addr_taken).is_empty());

        let already_ordered = "\
void f(void) {
    f32 x;
    char buf[0x20];
    f32 sp20;

    x = 1.0f;
    sp20 = x;
    call(buf, sp20);
}
";
        assert!(all(already_ordered).is_empty());
    }
}
