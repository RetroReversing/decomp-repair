//! Rust-only repair: reorder top-level local declarations for IDO 7.1 top-down stack allocation
//! using `spXX` hex offsets encoded in m2c local names, placing non-`spXX` scalar locals into the
//! inter-`spXX` gaps and above/below the `spXX` block.
//!
//! ```text
//! u16 f(f32 arg0, f32 arg1, void *arg2, ...) {     u16 f(f32 arg0, f32 arg1, void *arg2, ...) {
//!   s16 sp50;                                        f32 hx;
//!   s16 sp4E;                                        f32 hy;
//!   u16 sp52;                                        f32 sp58[4];
//!   f32 sp58[4];                              ->     f32 t;
//!   f32 hx;                                          u16 sp52;
//!   f32 hy;                                          s16 sp50;
//!   f32 t;                                           s16 sp4E;
//!   ...                                              ...
//! }                                                }
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, a 74-instruction bounds/grid helper in an N64 flight-combat
//! game, score 13 -> 0):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): under IDO 7.1 `-O2`, top-level
//! locals are allocated top-down from the top of the local frame in declaration order, and
//! register-kept scalars still reserve 4-byte stack slots in that order. When m2c or an earlier
//! edit declares `spXX` locals before register-kept temps (`hx`, `hy`, `t`), the `spXX` locals
//! land at the top of the frame (`0x6A..0x6E`) instead of their target offsets (`0x4E..0x52`,
//! with `sp58[4]` at `0x58..0x64` and a 4-byte gap at `0x54..0x57`). Single-declaration moves
//! (`array_declaration_depth`, `declaration_front`) cannot simultaneously sort `spXX` locals
//! descending and place `hx, hy` above `sp58[4]` and `t` in the `0x54..0x57` gap.
use std::collections::HashSet;

use super::csource::find;
use super::declaration_front::declaration_block_of;
use super::ido_sp_frame_gaps::{frame_line, frameless};
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_sp_declaration_order";
const LIMIT: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 160,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone, Debug)]
struct LocalDecl {
    line: String,
    sp_offset: Option<usize>,
    byte_size: Option<usize>,
    slot_size: usize,
}

fn parse_sp_hex(name: &str) -> Option<usize> {
    let hex = name.strip_prefix("sp")?;
    if hex.is_empty() || hex.len() > 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    usize::from_str_radix(hex, 16).ok()
}

fn parse_c_int(s: &str) -> Option<usize> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<usize>().ok()
    }
}

fn scalar_type_size(ty: &str) -> Option<usize> {
    let trimmed = ty.trim();
    if trimmed.contains('*') {
        return Some(4);
    }
    // Strip leading qualifiers like `volatile` / `const` / `register` / `signed`.
    let norm: Vec<&str> = trimmed
        .split_whitespace()
        .filter(|w| !matches!(*w, "const" | "volatile" | "register" | "signed"))
        .collect();
    match norm.as_slice() {
        ["M2C_UNK"] | ["M2C_UNK32"] => Some(4),
        ["M2C_UNK16"] => Some(2),
        ["M2C_UNK8"] => Some(1),
        ["s8"] | ["u8"] | ["char"] | ["unsigned", "char"] => Some(1),
        ["s16"] | ["u16"] | ["short"] | ["unsigned", "short"] | ["short", "int"]
        | ["unsigned", "short", "int"] => Some(2),
        ["s32"] | ["u32"] | ["f32"] | ["int"] | ["float"] | ["long"] | ["unsigned"]
        | ["unsigned", "int"] | ["unsigned", "long"] | ["long", "int"]
        | ["unsigned", "long", "int"] => Some(4),
        ["s64"] | ["u64"] | ["f64"] | ["double"] | ["long", "long"]
        | ["unsigned", "long", "long"] | ["long", "long", "int"]
        | ["unsigned", "long", "long", "int"] => Some(8),
        _ => None,
    }
}

/// A line without its comments (`u16 sp154;   /* compiler-managed */`, as m2c's own drafts write a local): what the
/// declaration says. A comment that does not end on the line is left, so the line reads as no declaration.
fn uncommented(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    loop {
        match (rest.find("/*"), rest.find("//")) {
            (Some(a), b) if b.is_none_or(|b| a < b) => {
                let Some(close) = rest[a + 2..].find("*/") else { break };
                out.push_str(&rest[..a]);
                rest = &rest[a + 2 + close + 2..];
            }
            (_, Some(b)) => {
                out.push_str(&rest[..b]);
                rest = &rest[rest.trim_end_matches(['\n', '\r']).len()..];
                break;
            }
            _ => break,
        }
    }
    out.push_str(rest);
    out
}

/// Parse a single plain uninitialized local declaration line (`TYPE name;` or `TYPE name[N];`). The line is kept as
/// it is written, its comment included.
fn parse_local_decl(line: &str) -> Option<LocalDecl> {
    let code = uncommented(line);
    let trimmed = code.trim();
    let body = trimmed.strip_suffix(';')?;
    if body.contains("(*") && !body.contains(['=', '{', '}']) && frame_line(&code) {
        return Some(LocalDecl { line: line.to_string(), sp_offset: None, byte_size: Some(4), slot_size: 4 });
    }
    if body.contains('=')
        || body.contains(',')
        || body.contains('(')
        || body.contains('{')
        || body.contains('}')
        || body.starts_with("static ")
        || body.starts_with("extern ")
        || body.starts_with("typedef ")
    {
        return None;
    }

    // Split off any trailing array dimensions `[N][M]...`.
    let (before_arr, arr_part) = match body.find('[') {
        Some(pos) => (&body[..pos], Some(&body[pos..])),
        None => (body, None),
    };

    let mut array_elems: usize = 1;
    if let Some(mut rest) = arr_part {
        while !rest.is_empty() {
            let inner = rest.strip_prefix('[')?;
            let close = inner.find(']')?;
            let dim = parse_c_int(&inner[..close])?;
            array_elems = array_elems.checked_mul(dim)?;
            rest = inner[close + 1..].trim_start();
        }
    }

    let before_arr = before_arr.trim_end();
    let name_start = before_arr
        .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .map_or(0, |i| i + 1);
    let var_name = &before_arr[name_start..];
    if var_name.is_empty()
        || !var_name
            .as_bytes()
            .first()
            .is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_')
    {
        return None;
    }

    let ty = before_arr[..name_start].trim();
    if ty.is_empty() {
        return None;
    }

    let elem_size = scalar_type_size(ty);
    let byte_size = elem_size.and_then(|sz| sz.checked_mul(array_elems));
    // Under IDO 7.1, non-array scalars keep at least a 4-byte stack slot (8 for 64-bit).
    let slot_size = match byte_size {
        Some(sz) if arr_part.is_none() => sz.max(4),
        Some(sz) => sz,
        None => 4,
    };

    Some(LocalDecl {
        line: line.to_string(),
        sp_offset: parse_sp_hex(var_name),
        byte_size,
        slot_size,
    })
}

/// A declaration line with a list of plain declarators as one line a declarator; any other line as it is.
fn one_a_line(line: &str) -> Vec<String> {
    let kept = vec![line.to_string()];
    let trimmed = line.trim();
    let Some(body) = trimmed.strip_suffix(';') else { return kept };
    if !body.contains(',') || body.contains(['=', '(', '{', '}']) {
        return kept;
    }
    let mut parts = body.split(',').map(str::trim);
    let first = parts.next().unwrap_or("");
    let head = first.split('[').next().unwrap_or("").trim_end();
    let name = head.rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_').map_or(0, |i| i + 1);
    let ty = head[..name].trim_end_matches(|c: char| c == '*' || c.is_whitespace());
    if ty.is_empty() {
        return kept;
    }
    let indent = &line[..line.len() - line.trim_start().len()];
    let newline = if line.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out: Vec<String> = std::iter::once(first[ty.len()..].trim())
        .chain(parts)
        .map(|declarator| format!("{indent}{ty} {declarator};{newline}"))
        .collect();
    // blank lines the block finder joined to this line stay after the last one
    let rest = &line[line.trim_end().len()..];
    if let Some(last) = out.last_mut() {
        last.truncate(last.len() - newline.len());
        last.push_str(rest);
    }
    out
}

/// The function with each `spXX` local of an inner block moved to the function's declarations, when its name is
/// declared once: IDO `-O1` gives those homes below the outer ones, so their order is one list's. `None`: none.
fn hoisted(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let (first, last) = (part.opening + 1, part.end.checked_sub(1)?);
    let clean: String = part.clean.get(first..last)?.iter().collect();
    let original: Vec<char> = source.get(first..last)?.to_vec();
    let lines: Vec<&str> = clean.split_inclusive('\n').collect();
    let mut declared: Vec<String> = vec![];
    let mut inner: Vec<(usize, usize, String)> = vec![];
    let (mut depth, mut at) = (0i32, 0usize);
    for line in &lines {
        let length = line.chars().count();
        if let Some(d) = parse_local_decl(line) {
            if d.sp_offset.is_some() && d.byte_size.is_some() {
                let body = line.trim().trim_end_matches(';').split('[').next().unwrap_or("").trim_end();
                let local = body.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("").to_string();
                if depth > 0 {
                    inner.push((at, at + length, local.clone()));
                }
                declared.push(local);
            }
        }
        depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
        at += length;
    }
    inner.retain(|(_, _, local)| declared.iter().filter(|d| *d == local).count() == 1);
    if inner.is_empty() {
        return None;
    }
    let mut moved: Vec<char> = vec![];
    let mut rest: Vec<char> = vec![];
    let mut from = 0;
    for (start, end, _) in &inner {
        let text: String = original[*start..*end].iter().collect();
        moved.extend(format!("  {}\n", text.trim()).chars());
        rest.extend_from_slice(&original[from..*start]);
        from = *end;
    }
    rest.extend_from_slice(&original[from..]);
    // after the line the opening brace ends
    let split = rest.iter().position(|&c| c == '\n').map_or(0, |i| i + 1);
    let mut out: Vec<char> = source[..first].to_vec();
    out.extend_from_slice(&rest[..split]);
    out.extend(moved);
    out.extend_from_slice(&rest[split..]);
    out.extend_from_slice(&source[last..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = sorted(source, name);
    // The whole frame layout at once: inner `spXX` locals hoisted, and each record of a passed address made
    // before sorting, since each half alone is worse (the members' scalar homes overlap the record's).
    // An 843-instruction N64 loader went 1846 -> 2345 by the order alone and to 1695 with its `sp60` record.
    let lifted = hoisted(source, name);
    let base = lifted.clone().unwrap_or_else(|| source.to_vec());
    let mut frames: Vec<Vec<char>> = super::addressed_frame_record::variants(&base, name).into_iter().map(|(_, c)| c).collect();
    frames.extend(lifted);
    for frame in frames.iter().take(LIMIT) {
        if let Some(child) = sorted(frame, name).into_iter().next() {
            if !out.contains(&child) {
                out.push(child);
            }
        }
    }
    out
}

fn sorted(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else {
        return vec![];
    };
    let body: String = source[start..end].iter().collect();
    let Some((lines, decl_start, decl_end)) = declaration_block_of(&body, |line| frame_line(&uncommented(line))) else {
        return vec![];
    };
    // `f32 sp34, sp38;` is two locals: each gets a line of its own before sorting (a 116-instruction N64 rotation
    // matrix builder declared its homes in one list, and no child at all was offered; one a line, 8 -> 0).
    // A `static` among them has no home in the frame: it stays first, out of the order.
    let (statics, block): (Vec<String>, Vec<String>) =
        lines[decl_start..decl_end].iter().flat_map(|line| one_a_line(line)).partition(|line| frameless(&uncommented(line)));
    if block.len() < 2 {
        return vec![];
    }

    let mut decls: Vec<LocalDecl> = Vec::with_capacity(block.len());
    for line in &block {
        let Some(d) = parse_local_decl(line) else {
            return vec![];
        };
        decls.push(d);
    }

    let mut sp_decls: Vec<LocalDecl> = Vec::new();
    let mut other_decls: Vec<LocalDecl> = Vec::new();
    for d in decls {
        if d.sp_offset.is_some() {
            sp_decls.push(d);
        } else {
            other_decls.push(d);
        }
    }

    if sp_decls.len() < 2 {
        return vec![];
    }

    // Sort `spXX` locals by descending offset (IDO allocates top-down in declaration order).
    sp_decls.sort_by(|a, b| b.sp_offset.unwrap().cmp(&a.sp_offset.unwrap()));

    // Bail out if duplicate `spXX` offsets exist.
    if sp_decls
        .windows(2)
        .any(|w| w[0].sp_offset == w[1].sp_offset)
    {
        return vec![];
    }

    // Compute inter-`spXX` byte gaps: gap[i] sits between sp_decls[i] (higher) and sp_decls[i+1] (lower).
    let mut gap_bytes: Vec<usize> = Vec::with_capacity(sp_decls.len() - 1);
    for w in sp_decls.windows(2) {
        let hi_off = w[0].sp_offset.unwrap();
        let lo_off = w[1].sp_offset.unwrap();
        let lo_end = w[1].byte_size.map(|sz| lo_off + sz).unwrap_or(hi_off);
        let gap = hi_off.saturating_sub(lo_end);
        gap_bytes.push(gap);
    }

    // Count how many 4-byte-equivalent slots from `other_decls` are needed to fill internal gaps.
    // We greedily assign `other_decls` from the back for gaps (keeping earlier `other_decls` at the top)
    // and also test all splits of remaining `other_decls` between top (above highest spXX) and bottom.
    let mut gap_counts: Vec<usize> = Vec::with_capacity(gap_bytes.len());
    let mut total_gap_slots: usize = 0;
    for &g in &gap_bytes {
        let slots = g / 4;
        gap_counts.push(slots);
        total_gap_slots += slots;
    }

    let prefix: String = source[..start].iter().collect();
    let suffix: String = source[end..].iter().collect();
    let head: String = lines[..decl_start].concat() + &statics.concat();
    let tail: String = lines[decl_end..].concat();
    let orig_decl_block: String = lines[decl_start..decl_end].concat();

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(orig_decl_block);

    let fam = cs(FAMILY);
    let mut push_order = |ordered: &[&LocalDecl]| {
        if out.len() >= LIMIT {
            return;
        }
        let block: String = ordered.iter().map(|d| d.line.as_str()).collect();
        if !seen.insert(block.clone()) {
            return;
        }
        let mut full = String::with_capacity(prefix.len() + head.len() + block.len() + tail.len() + suffix.len());
        full.push_str(&prefix);
        full.push_str(&head);
        full.push_str(&block);
        full.push_str(&tail);
        full.push_str(&suffix);
        out.push((fam.clone(), cs(&full)));
    };

    // Only fill gaps with `other_decls` when every `other_decl` is a 4-byte slot and enough exist.
    let all_other_4byte = other_decls.iter().all(|d| d.slot_size == 4);
    if all_other_4byte && total_gap_slots <= other_decls.len() {
        let rem = other_decls.len() - total_gap_slots;
        // Prefer putting remaining `other_decls` above the highest `spXX` first (top = rem down to 0).
        for top in (0..=rem).rev() {
            let mut ordered: Vec<&LocalDecl> = Vec::with_capacity(sp_decls.len() + other_decls.len());
            let mut other_idx = 0usize;
            for _ in 0..top {
                ordered.push(&other_decls[other_idx]);
                other_idx += 1;
            }
            for (i, sp) in sp_decls.iter().enumerate() {
                ordered.push(sp);
                if i < gap_counts.len() {
                    for _ in 0..gap_counts[i] {
                        ordered.push(&other_decls[other_idx]);
                        other_idx += 1;
                    }
                }
            }
            while other_idx < other_decls.len() {
                ordered.push(&other_decls[other_idx]);
                other_idx += 1;
            }
            push_order(&ordered);
        }
    } else {
        // Fallback: descending `spXX` order with `other_decls` before or after.
        let mut before: Vec<&LocalDecl> = Vec::with_capacity(sp_decls.len() + other_decls.len());
        before.extend(other_decls.iter());
        before.extend(sp_decls.iter());
        push_order(&before);

        let mut after: Vec<&LocalDecl> = Vec::with_capacity(sp_decls.len() + other_decls.len());
        after.extend(sp_decls.iter());
        after.extend(other_decls.iter());
        push_order(&after);
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_sp_declaration_order.variants" => {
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
    fn reorders_sp_locals_descending_and_fills_inter_sp_gap() {
        let src = "\
s32 helper(s16 *, s16 *, u16 *, f32, f32, f32, f32);
u16 calc_bounds(f32 arg0, f32 arg1, void *arg2)
{
  s16 sp50;
  s16 sp4E;
  u16 sp52;
  f32 sp58[4];
  f32 hx;
  f32 hy;
  f32 t;

  sp52 = 0xFFFF;
  hx = *(f32 *)((s8 *)arg2 + 0x30);
  t = 0.5f * arg0;
  sp58[3] = hx - t;
  sp58[2] = hx + t;
  hy = *(f32 *)((s8 *)arg2 + 0x34);
  t = 0.5f * arg1;
  sp58[1] = hy + t;
  sp58[0] = hy - t;
  helper(&sp50, &sp4E, &sp52, sp58[3], sp58[2], sp58[1], sp58[0]);
  return sp52;
}
";
        let res = variants(&cs(src), &cs("calc_bounds"));
        assert!(!res.is_empty());
        assert!(res.iter().all(|(f, _)| f.iter().collect::<String>() == FAMILY));
        let first: String = res[0].1.iter().collect();
        let expected_block = "\
  f32 hx;
  f32 hy;
  f32 sp58[4];
  f32 t;
  u16 sp52;
  s16 sp50;
  s16 sp4E;
";
        assert!(
            first.contains(expected_block),
            "expected first child to place hx, hy above sp58[4] and t between sp58[4] and sp52:\n{first}"
        );
    }

    #[test]
    fn reads_a_list_of_declarators_as_one_declaration_each() {
        let src = "void f(void)\n{\n    f32 sp34, sp38;\n    s32 *a;\n\n    g(&sp34, &sp38, a);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert!(!res.is_empty());
        let first: String = res[0].1.iter().collect();
        assert!(first.contains("    f32 sp38;\n    f32 sp34;\n") && !first.contains(", sp38;"), "{first}");
    }

    #[test]
    fn makes_the_record_and_hoists_an_inner_local_before_sorting() {
        let src = "void f(s32 *p)\n{\n    s32 sp30;\n    s32 sp60;\n    u8 sp65;\n    s32 sp70;\n\n    if (p) {\n        s32 sp34;\n\n        sp34 = 1;\n        sp30 = sp34;\n    }\n    g(p, &sp60);\n    sp70 = sp65 + sp30;\n}\n";
        let all: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect();
        assert!(all.iter().any(|c| c.contains("Sp60Record sp60;") && c.contains("sp60.unk5") && c.find("sp34;").unwrap() < c.find("sp30;").unwrap()), "{all:#?}");
    }

    #[test]
    fn reads_a_declaration_with_a_trailing_comment() {
        let plain = "void f(void)\n{\n    s32 sp34;\n    u16 sp3A;\n    s32 sp40;\n\n    g(&sp34, &sp3A, &sp40);\n}\n";
        let want = "    s32 sp40;\n    u16 sp3A;                 /* compiler-managed */\n    s32 sp34; // kept\n";
        let src = plain.replace("    u16 sp3A;\n", "    u16 sp3A;                 /* compiler-managed */\n").replace("    s32 sp34;\n", "    s32 sp34; // kept\n");
        let res = variants(&cs(&src), &cs("f"));
        assert!(!res.is_empty(), "no child for a commented declaration");
        let first: String = res[0].1.iter().collect();
        assert!(first.contains(want), "{first}");
        assert_eq!(uncommented("    u16 a; /* x */ // y\n"), "    u16 a;  \n");
        assert_eq!(uncommented("    u16 a; /* open\n"), "    u16 a; /* open\n");
    }

    #[test]
    fn keeps_a_static_out_of_the_order() {
        let src = "void f(void)\n{\n    static s32 warned;\n    s32 sp34;\n    s32 sp38;\n\n    g(&sp34, &sp38);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert!(!res.is_empty());
        let first: String = res[0].1.iter().collect();
        assert!(first.contains("    static s32 warned;\n    s32 sp38;\n    s32 sp34;\n"), "{first}");
    }

    #[test]
    fn skips_functions_with_fewer_than_two_sp_locals() {
        let src = "\
void f(void)
{
  s32 sp54[17];
  s32 a;
  s32 b;
  g(sp54, a, b);
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
