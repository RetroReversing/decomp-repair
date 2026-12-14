//! frame_array_resplit: an unused frame array split in two around the array the code uses, sized from the measured
//! difference, when the frame is the only thing left.
//!
//! A look-at matrix function (SN64 GCC 2.8.1 `-O2 -mfp32`, 81 instructions) was exact apart from its frame: the draft's
//! `s32 spA[0x2A]` (never read) sat below the matrix `sp68[16]`, so the matrix landed at `0xd0` where the target's
//! `addiu $s0, $sp, 0x68` has it, and the target's frame was `0x18` bigger. GCC lays arrays out in declaration order
//! from the outgoing-argument area up, so the bytes below the matrix are `0x68 - 0x28 = 0x40` and the rest of the frame
//! (`0xa8 + 0x18 - 0x40 = 0x80`) lies above it: `s32 spA[16]; s32 sp68[16]; s32 spB[32];` was exact (9 -> 0).
//! `frame_gap_scaffold` only adds a pad at one place, so it can grow the frame but never move the used array.
//!
//! Reads the rows: the frame size (`addiu $sp, $sp, -X`, target and candidate) and one frame address the two compute
//! differently (`addiu $r, $sp, T` against `addiu $r', $sp, C`).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::wave6m_util::decode_rows;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
type Row = (Text, Text, Text);
const FAMILY: &str = "frame_array_resplit";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "rows"],
    order: 181,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn number(t: &[char]) -> Option<i64> {
    let s: String = t.iter().collect();
    let s = s.trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

/// The frame sizes and the differing frame addresses the rows show: `(target frame, candidate frame, [(T, C)])`.
fn measure(rows: &[Row]) -> Option<(i64, i64, Vec<(i64, i64)>)> {
    let frame = re(r"^\s*addiu \$sp, \$sp, -(0x[0-9a-fA-F]+|\d+)\s*$");
    let address = re(r"^\s*addiu \$\w+, \$sp, (0x[0-9a-fA-F]+|\d+)\s*$");
    let mut frames = None;
    let mut moved = vec![];
    for (_, t, c) in rows {
        if let (Some(a), Some(b)) = (frame.search(t, 0), frame.search(c, 0)) {
            frames.get_or_insert((number(group(t, &a, 1))?, number(group(c, &b, 1))?));
        } else if let (Some(a), Some(b)) = (address.search(t, 0), address.search(c, 0)) {
            let pair = (number(group(t, &a, 1))?, number(group(c, &b, 1))?);
            if pair.0 != pair.1 && !moved.contains(&pair) {
                moved.push(pair);
            }
        }
    }
    let (w, h) = frames.unwrap_or((0, 0));
    if moved.is_empty() {
        return None;
    }
    Some((w, h, moved))
}

fn element(ty: &[char]) -> Option<i64> {
    let t: String = ty.iter().collect();
    Some(match t.trim() {
        "s8" | "u8" | "char" | "unsigned char" | "signed char" => 1,
        "s16" | "u16" | "short" | "unsigned short" => 2,
        "s32" | "u32" | "int" | "unsigned int" | "f32" | "float" | "long" => 4,
        "s64" | "u64" | "f64" | "double" => 8,
        _ => return None,
    })
}

pub fn variants(source: &[char], name: &[char], rows: &[Row]) -> Vec<(Text, Text)> {
    let Some((w, h, moved)) = measure(rows) else { return vec![] };
    let grow = w - h;
    if grow < 0 || grow % 8 != 0 {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    if re_m(r"^\s*#").search(body, 0).is_some() {
        return vec![];
    }
    let decl = re_m(r"^([ \t]*)((?:unsigned |signed )?[A-Za-z_]\w*)[ \t]+([A-Za-z_]\w*)\[(0x[0-9a-fA-F]+|\d+)\];[ \t]*\n");
    let arrays: Vec<_> = finditer(&decl, clean, part.opening + 1, part.end).into_iter().collect();
    let mut out = vec![];
    for (k, m) in arrays.iter().enumerate() {
        let ty = group(clean, m, 2);
        let var = group(clean, m, 3);
        let Some(e) = element(ty) else { continue };
        let Some(n) = number(group(clean, m, 4)) else { continue };
        let var_s: String = var.iter().collect();
        let uses = re(&format!(r"\b{var_s}\b")).find_all(body).len();
        if uses != 1 {
            continue;
        }
        let Some(next) = arrays.get(k + 1) else { continue };
        let size = n * e;
        let hi_name: String = format!("{var_s}_hi");
        if re(&format!(r"\b{hi_name}\b")).search(clean, 0).is_some() {
            continue;
        }
        for &(t, c) in &moved {
            // The used array starts right after `var` in the candidate: `var` starts at `c - size`.
            let low = t - (c - size);
            let high = size + grow - low;
            if low <= 0 || high <= 0 || low % e != 0 || high % e != 0 {
                continue;
            }
            let indent = group(clean, m, 1).to_vec();
            let ty_src: Text = ty.to_vec();
            let mut first = indent.clone();
            first.extend_from_slice(&ty_src);
            first.push(' ');
            first.extend_from_slice(var);
            first.extend(format!("[{}];\n", low / e).chars());
            let mut second = indent.clone();
            second.extend_from_slice(&ty_src);
            second.push(' ');
            second.extend(format!("{hi_name}[{}];\n", high / e).chars());
            let edits = vec![(m[0].unwrap(), m[1].unwrap(), first), (next[1].unwrap(), next[1].unwrap(), second)];
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "frame_array_resplit.variants" {
        return None;
    }
    if a.len() < 3 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &decode_rows(a[2]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(m: &str, t: &str, c: &str) -> Row {
        (cs(m), cs(t), cs(c))
    }

    const SOURCE: &str = "void f(void *arg0) {\n    s32 spA[0x2A];\n    s32 sp68[16];\n    f32 x;\n\n    g(sp68, arg0);\n}\n";

    #[test]
    fn splits_the_unused_array_around_the_used_one() {
        let rows = vec![
            row("s", "addiu $sp, $sp, -0x138", "addiu $sp, $sp, -0x120"),
            row("s", "addiu $s0, $sp, 0x68", "addiu $s0, $sp, 0xd0"),
        ];
        let out = variants(&cs(SOURCE), &cs("f"), &rows);
        assert_eq!(out.len(), 1);
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("    s32 spA[16];\n    s32 sp68[16];\n    s32 spA_hi[32];\n    f32 x;\n"), "{text}");
    }

    #[test]
    fn needs_a_moved_frame_address() {
        let rows = vec![row("s", "addiu $sp, $sp, -0x138", "addiu $sp, $sp, -0x120")];
        assert!(variants(&cs(SOURCE), &cs("f"), &rows).is_empty());
    }

    #[test]
    fn leaves_used_arrays_alone() {
        let source = SOURCE.replace("g(sp68, arg0);", "g(sp68, spA);");
        let rows = vec![
            row("s", "addiu $sp, $sp, -0x138", "addiu $sp, $sp, -0x120"),
            row("s", "addiu $s0, $sp, 0x68", "addiu $s0, $sp, 0xd0"),
        ];
        assert!(variants(&cs(&source), &cs("f"), &rows).is_empty());
    }
}

