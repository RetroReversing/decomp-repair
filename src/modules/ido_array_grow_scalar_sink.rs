//! Rust-only repair: grow an undersized 4-byte-element local stack array (e.g. `f32 sp38[15]` ->
//! `f32 sp38[16]` for a 4x4 matrix where element 15 is unread) and sink a scalar declared before
//! it into candidate declaration positions below the array.
//!
//! ```text
//! f32 sp24;                        f32 sp38[16];
//! f32 sp38[15];                    f32 temp_fa0;
//! f32 temp_fa0;                    f32 temp_fa1;
//! f32 temp_fa1;        ->          f32 sp2C;
//! f32 sp2C;                        f32 sp34;
//! f32 sp34;                        f32 sp24;
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2`, `func_802CEF48` in Aero Fighters Assault, score 3 -> 0):
//! When a function only reads elements `0..14` of a 4x4 `f32[4][4]` matrix (such as its translation
//! column `sp38[12..14]`), m2c sizes the local array to `f32 sp38[15]` (0x3C bytes instead of 0x40),
//! leaving a 4-byte gap at the top of the frame (`0x74($sp)`). If a spilled scalar like `f32 sp24;`
//! is declared before the array, IDO's top-down stack allocator places `sp24` in that `0x74($sp)`
//! slot instead of `0x24($sp)`. Growing the array to `[16]` alone shifts `sp38` down by 4 bytes
//! (score 3 -> 16), and moving `sp24` below `sp38[15]` alone leaves the array undersized (score 7).
//! Growing the array and sinking the preceding scalar into the declaration slots below it in one
//! combined step reproduces the exact `0x78` frame and `0x24($sp)` spill offset.
use std::collections::HashSet;

use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_array_grow_scalar_sink";
const LIMIT: usize = 24;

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
        "f32" | "float" | "s32" | "u32" | "int" | "unsigned" | "unsigned int"
    )
}

#[derive(Clone, Debug)]
struct UndersizedArray {
    decl_idx: usize,
    indent: String,
    ty: String,
    name: String,
    count: usize,
    sp_off: Option<usize>,
}

/// Parse a local 1-D array declaration `T name[N];` where `T` is a 4-byte scalar type and
/// `N` is an undersized multiple-of-4-minus-1 count (`3`, `7`, `11`, `15`).
fn parse_undersized_array(decl_idx: usize, line: &str) -> Option<UndersizedArray> {
    let trimmed = line.trim();
    if !trimmed.ends_with(';')
        || trimmed.contains('=')
        || trimmed.contains(',')
        || trimmed.contains('(')
    {
        return None;
    }
    let body = trimmed[..trimmed.len() - 1].trim();
    let open = body.find('[')?;
    let close = body.rfind(']')?;
    if close + 1 != body.len() || body[open + 1..close].contains('[') {
        return None;
    }
    let count_str = body[open + 1..close].trim();
    let count = if let Some(hex) = count_str
        .strip_prefix("0x")
        .or_else(|| count_str.strip_prefix("0X"))
    {
        usize::from_str_radix(hex, 16).ok()?
    } else {
        count_str.parse::<usize>().ok()?
    };
    if count > 15 || count % 4 != 3 {
        return None;
    }
    let prefix = body[..open].trim();
    let name_start = prefix
        .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .map_or(0, |i| i + 1);
    let name = &prefix[name_start..];
    if !is_ident(name) {
        return None;
    }
    let ty = prefix[..name_start].trim();
    if !is_word_scalar_type(ty) {
        return None;
    }
    let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    Some(UndersizedArray {
        decl_idx,
        indent,
        ty: ty.to_string(),
        name: name.to_string(),
        count,
        sp_off: sp_offset(name),
    })
}

/// Parse a single-variable scalar declaration `T name;` (no array, no initializer).
fn parse_scalar_name(line: &str) -> Option<String> {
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
    let ty = body[..name_start].trim();
    if !ty.is_empty() && is_ident(name) {
        Some(name.to_string())
    } else {
        None
    }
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
    if decl_lines.len() < 2 {
        return vec![];
    }

    let arrays: Vec<UndersizedArray> = decl_lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| parse_undersized_array(i, line))
        .collect();
    if arrays.is_empty() {
        return vec![];
    }

    let prefix_lines = &lines[..a];
    let suffix_lines = &lines[b..];
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let build_cand = |new_decls: &[String]| -> String {
        let mut all = String::with_capacity(body.len() + 16);
        for l in prefix_lines {
            all.push_str(l);
        }
        for l in new_decls {
            all.push_str(l);
        }
        for l in suffix_lines {
            all.push_str(l);
        }
        all
    };

    for arr in &arrays {
        let trailing_nl = if decl_lines[arr.decl_idx].ends_with('\n') {
            "\n"
        } else {
            ""
        };
        let grown_line = format!(
            "{}{} {}[{}];{}",
            arr.indent,
            arr.ty,
            arr.name,
            arr.count + 1,
            trailing_nl
        );

        // Find scalar declarations placed before this undersized array.
        // Prefer scalars with a lower `spXX` offset than the array, falling back to any scalar
        // declared before it.
        let mut preceding_scalars: Vec<usize> = Vec::new();
        for (i, line) in decl_lines[..arr.decl_idx].iter().enumerate() {
            let Some(sc_name) = parse_scalar_name(line) else {
                continue;
            };
            if let (Some(a_off), Some(s_off)) = (arr.sp_off, sp_offset(&sc_name)) {
                if s_off < a_off {
                    preceding_scalars.push(i);
                }
            } else {
                preceding_scalars.push(i);
            }
        }

        // 1. For each preceding scalar, grow the array AND sink the scalar to every position
        //    after the array in the declaration block.
        for &sc_idx in &preceding_scalars {
            let base: Vec<String> = decl_lines
                .iter()
                .enumerate()
                .filter(|&(i, _)| i != sc_idx)
                .map(|(i, l)| {
                    if i == arr.decl_idx {
                        grown_line.clone()
                    } else {
                        l.clone()
                    }
                })
                .collect();
            let new_arr_idx = arr.decl_idx - 1;
            let sc_line = decl_lines[sc_idx].clone();

            for insert_pos in (new_arr_idx + 1)..=base.len() {
                let mut reordered = base.clone();
                reordered.insert(insert_pos, sc_line.clone());
                let new_body = build_cand(&reordered);
                if new_body != body && seen.insert(new_body.clone()) {
                    let mut t: Vec<char> = source[..s].to_vec();
                    t.extend(new_body.chars());
                    t.extend_from_slice(&source[e..]);
                    out.push((cs(FAMILY), t));
                    if out.len() >= LIMIT {
                        return out;
                    }
                }
            }
        }

        // 2. Also emit the plain array-grow variant (no scalar move) in case the array is already
        //    at the top or preceding scalars genuinely live above it.
        let mut plain_grown: Vec<String> = decl_lines.to_vec();
        plain_grown[arr.decl_idx] = grown_line;
        let new_body = build_cand(&plain_grown);
        if new_body != body && seen.insert(new_body.clone()) {
            let mut t: Vec<char> = source[..s].to_vec();
            t.extend(new_body.chars());
            t.extend_from_slice(&source[e..]);
            out.push((cs(FAMILY), t));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_array_grow_scalar_sink.variants" => {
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
    fn grows_undersized_matrix_and_sinks_preceding_scalar() {
        let src = "\
void func_802CEF48(s32 arg0, f32 arg1, f32 arg2, f32 arg3, f32 *arg4, f32 *arg5) {
    f32 sp24;
    f32 sp38[15];
    f32 temp_fa0;
    f32 temp_fa1;
    f32 sp2C;
    f32 sp34;
    f32 sp30;
    f32 temp_fv1;
    f32 temp_fv1_2;

    func_8020664C(arg0, 1, sp38);
    temp_fa0 = sp38[12] - arg1;
    sp34 = temp_fa0;
    temp_fa1 = sp38[13] - arg2;
    sp30 = temp_fa1;
    sp2C = sp38[14] - arg3;
    sp24 = func_8022ADA8(temp_fa0, temp_fa1);
    temp_fv1 = 1.0f / func_802D054C(sp34, temp_fa1, sp2C);
    *arg5 = D_80342A10 - func_8022AE1C(sp2C * temp_fv1, sp24 * temp_fv1);
    temp_fv1_2 = 1.0f / sp24;
    *arg4 = func_8022AE1C(sp30 * temp_fv1_2, sp34 * temp_fv1_2) + D_80342A14;
}
";
        let res = variants(&cs(src), &cs("func_802CEF48"));
        assert!(!res.is_empty());
        assert!(res.iter().all(|(f, _)| f.iter().collect::<String>() == FAMILY));

        let target_decls = "\
    f32 sp38[16];
    f32 temp_fa0;
    f32 temp_fa1;
    f32 sp2C;
    f32 sp34;
    f32 sp24;
    f32 sp30;";
        assert!(
            res.iter()
                .any(|(_, cand)| cand.iter().collect::<String>().contains(target_decls)),
            "expected grown sp38[16] with sp24 sunk after sp34"
        );
    }

    #[test]
    fn ignores_already_aligned_array() {
        let src = "\
void f(void) {
    f32 sp24;
    f32 sp38[16];

    g(sp38);
}
";
        let res = variants(&cs(src), &cs("f"));
        assert!(res.is_empty());
    }
}
