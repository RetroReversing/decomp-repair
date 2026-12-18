//! Promote a run of raw byte-offset word stores into a global symbol (`*((s32 *)(((char *)(&G)) + off)) = ...`
//! or `M2C_FIELD(&G, s32 *, off) = ...`) containing high-bit hex constants (`>= 0x80000000`) to a typed
//! `u32 G[N]` array in ascending offset order, inlining a preceding temp and moving any IDO-scheduled
//! out-of-order constant store back to its natural index. When the function also stores a shared temp
//! into two scalar globals (`t = expr; G1 = t; G2 = t;`), also offer the combined child with `G1`
//! read back (`G1 = expr; G2 = G1;`, dropping `volatile` on `G1` if present).
//!
//! Hypothesis (IDO source is unavailable): under IDO 7.1 `-O2`, storing high-bit hex constants
//! (`>= 0x80000000`, which are `unsigned int` in ANSI C) into an `s32` array/cast breaks constant CSE
//! with an unsigned addition (`call() + 0x80000400`), placing `0x80000400` in `$a1` instead of `$at`
//! and emitting the later constant store last instead of scheduling `sw $at, 0x2c($v1)` before
//! `sw $t1, 0x1c($v1)`. Retyping the table to `u32[]` restores `$at` reuse and store order; reading
//! back `G1` (`G2 = G1`) makes IDO materialize `&G1` in `$v1` (`lui/addiu $v1; sw $t7, ($v1)`).
//! Observed on `func_8022AF68` in `aero-fighters-assaul` (265 -> 0).

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "unsigned_word_table_init";
const FAMILY_READBACK: &str = "unsigned_word_table_init_readback";
const LIMIT: usize = 6;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, FAMILY_READBACK],
    needs: &["source", "name"],
    order: 442,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone)]
struct RawStore {
    lo: usize,
    hi: usize,
    indent: String,
    sym: String,
    offset: usize,
    is_ptr_cast: bool,
    rhs: String,
}

fn parse_offset(raw: &str) -> Option<usize> {
    let t = raw.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<usize>().ok()
    }
}

fn has_high_bit_hex(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i + 9 < bytes.len() {
        if bytes[i] == b'0' && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
            let start = i + 2;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
                end += 1;
            }
            if end - start == 8 {
                if let Ok(v) = u32::from_str_radix(&s[start..end], 16) {
                    if v >= 0x8000_0000 {
                        return true;
                    }
                }
            }
            i = end;
            continue;
        }
        i += 1;
    }
    false
}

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
                    if depth == 0 && i + ch.len_utf8() < t.len() {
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

fn strip_narrow_cast(rhs: &str) -> String {
    let t = rhs.trim();
    for prefix in [
        "(unsigned char)",
        "(signed char)",
        "(u8)",
        "(s8)",
        "(u16)",
        "(s16)",
    ] {
        if let Some(rest) = t.strip_prefix(prefix) {
            return strip_outer_parens(rest).to_string();
        }
    }
    t.to_string()
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_simple_constant_rhs(s: &str) -> bool {
    let t = strip_outer_parens(s);
    if t.starts_with("0x") || t.starts_with("0X") {
        let core = t.trim_end_matches(['u', 'U', 'l', 'L']);
        return core.len() > 2 && core[2..].chars().all(|c| c.is_ascii_hexdigit());
    }
    let core = t.trim_end_matches(['u', 'U', 'l', 'L']);
    !core.is_empty() && core.chars().all(|c| c.is_ascii_digit())
}

fn parse_raw_stores(clean: &[char], body_lo: usize, body_hi: usize) -> Vec<RawStore> {
    let cast_rx = re_m(
        r"^([ \t]*)\*\(\s*\(?\s*(s32|u32|s32\s*\*|u32\s*\*|void\s*\*|M2C_UNK\s*\*)\s*\*\)?\s*\(\s*\(\s*\(?\s*(?:char|s8|u8)\s*\*\)?\s*\(\s*&([A-Za-z_][A-Za-z0-9_]*)\s*\)\s*\)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*\)\s*=(?!=)\s*([^;\n]+?)\s*;",
    );
    let m2c_rx = re_m(
        r"^([ \t]*)M2C_FIELD\(\s*&([A-Za-z_][A-Za-z0-9_]*)\s*,\s*(s32\s*\*|u32\s*\*|s32\s*\*\*|u32\s*\*\*|M2C_UNK\s*\*\*)\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*=(?!=)\s*([^;\n]+?)\s*;",
    );

    let mut out = Vec::new();
    for m in finditer(&cast_rx, clean, body_lo, body_hi) {
        let (lo, hi) = span(&m, 0);
        let indent: String = group(clean, &m, 1).iter().collect();
        let ty: String = group(clean, &m, 2).iter().collect();
        let sym: String = group(clean, &m, 3).iter().collect();
        let off_s: String = group(clean, &m, 4).iter().collect();
        let rhs: String = group(clean, &m, 5).iter().collect();
        let Some(offset) = parse_offset(&off_s) else {
            continue;
        };
        if offset % 4 != 0 {
            continue;
        }
        out.push(RawStore {
            lo,
            hi,
            indent,
            sym,
            offset,
            is_ptr_cast: ty.contains('*'),
            rhs: rhs.trim().to_string(),
        });
    }
    for m in finditer(&m2c_rx, clean, body_lo, body_hi) {
        let (lo, hi) = span(&m, 0);
        let indent: String = group(clean, &m, 1).iter().collect();
        let sym: String = group(clean, &m, 2).iter().collect();
        let ty: String = group(clean, &m, 3).iter().collect();
        let off_s: String = group(clean, &m, 4).iter().collect();
        let rhs: String = group(clean, &m, 5).iter().collect();
        let Some(offset) = parse_offset(&off_s) else {
            continue;
        };
        if offset % 4 != 0 {
            continue;
        }
        out.push(RawStore {
            lo,
            hi,
            indent,
            sym,
            offset,
            is_ptr_cast: ty.contains("**"),
            rhs: rhs.trim().to_string(),
        });
    }
    out.sort_by_key(|s| s.lo);
    out
}

fn format_rhs(store: &RawStore) -> String {
    let rhs = store.rhs.trim();
    if store.is_ptr_cast || rhs.starts_with('&') {
        format!("(u32){rhs}")
    } else {
        rhs.to_string()
    }
}

fn find_extern_decl(source: &[char], sym: &str, limit: usize) -> Option<(usize, usize, String)> {
    let pat = format!(
        r"(?m)^([ \t]*)extern\s+(?:volatile\s+)?(?:s32|u32|int|unsigned\s+int|long|unsigned\s+long)\s+{}\s*(?:\[\s*\d*\s*\])?\s*;",
        sym
    );
    let rx = re(&pat);
    let hits = finditer(&rx, source, 0, limit);
    let m = hits.first()?;
    let (lo, hi) = span(m, 0);
    let indent: String = group(source, m, 1).iter().collect();
    Some((lo, hi, indent))
}

fn apply_global_readback(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let triple_rx = re_m(
        r"^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\s*=(?!=)\s*([^;\n]+?)\s*;\n([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\s*=(?!=)\s*([A-Za-z_][A-Za-z0-9_]*)\s*;\n([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\s*=(?!=)\s*([A-Za-z_][A-Za-z0-9_]*)\s*;",
    );
    for m in finditer(&triple_rx, clean, part.opening + 1, part.end) {
        let (lo, hi) = span(&m, 0);
        let indent1: String = group(clean, &m, 1).iter().collect();
        let tmp: String = group(clean, &m, 2).iter().collect();
        let expr: String = group(clean, &m, 3).iter().collect();
        let indent2: String = group(clean, &m, 4).iter().collect();
        let g1: String = group(clean, &m, 5).iter().collect();
        let rhs1: String = group(clean, &m, 6).iter().collect();
        let indent3: String = group(clean, &m, 7).iter().collect();
        let g2: String = group(clean, &m, 8).iter().collect();
        let rhs2: String = group(clean, &m, 9).iter().collect();
        if rhs1 != tmp || rhs2 != tmp || g1 == g2 || g1 == tmp || g2 == tmp {
            continue;
        }
        // Only apply when tmp is not used after this triple.
        let tail: String = clean[hi..part.end].iter().collect();
        let tmp_rx = re(&format!(r"\b{}\b", tmp));
        if !finditer(&tmp_rx, &cs(&tail), 0, tail.len()).is_empty() {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = Vec::new();
        // If G1 is declared `extern volatile ... G1;`, drop `volatile` and normalize to `s32`.
        let vol_rx = re(&format!(
            r"(?m)^([ \t]*)extern\s+volatile\s+(?:long|s32|int|u32)\s+{}\s*;",
            g1
        ));
        if let Some(vm) = finditer(&vol_rx, source, 0, part.opening).first() {
            let (vlo, vhi) = span(vm, 0);
            let vind: String = group(source, vm, 1).iter().collect();
            edits.push((vlo, vhi, cs(&format!("{vind}extern s32 {g1};"))));
        }
        let repl = format!("{indent1}{g1} = {};\n{indent2}{g2} = {g1};", expr.trim());
        let _ = indent3;
        edits.push((lo, hi, cs(&repl)));
        let child = edit(source, &edits);
        if child != source {
            return Some(child);
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let stores = parse_raw_stores(clean, part.opening + 1, part.end);
    if stores.len() < 4 {
        return vec![];
    }

    // Group stores by symbol name (preserving first-seen order).
    let mut syms: Vec<String> = Vec::new();
    for st in &stores {
        if !syms.contains(&st.sym) {
            syms.push(st.sym.clone());
        }
    }

    let assign_rx = re_m(r"^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\s*=(?!=)\s*([^;\n]+?)\s*;\n$");
    let mut children: Vec<(Text, Text)> = Vec::new();

    for sym in syms {
        let group_stores: Vec<RawStore> = stores
            .iter()
            .filter(|s| s.sym == sym)
            .cloned()
            .collect();
        if group_stores.len() < 4 {
            continue;
        }
        if !group_stores.iter().any(|s| has_high_bit_hex(&s.rhs)) {
            continue;
        }
        let Some((decl_lo, decl_hi, decl_indent)) = find_extern_decl(source, &sym, part.opening) else {
            continue;
        };

        let max_off = group_stores.iter().map(|s| s.offset).max().unwrap_or(0);
        let count = max_off / 4 + 1;
        if count > 64 {
            continue;
        }

        // Check that between consecutive stores of this symbol there is at most whitespace
        // or a single temp assignment (`tmp = expr;`).
        let mut temp_inlines: Vec<(usize, usize, String, String)> = Vec::new();
        let mut contiguous = true;
        for w in group_stores.windows(2) {
            let gap_lo = w[0].hi;
            let gap_hi = w[1].lo;
            if gap_hi < gap_lo {
                contiguous = false;
                break;
            }
            let gap_str: String = clean[gap_lo..gap_hi].iter().collect();
            if gap_str.trim().is_empty() {
                continue;
            }
            let trimmed_gap = gap_str.trim_start_matches('\n');
            let gap_chars = cs(trimmed_gap);
            let hits = finditer(&assign_rx, &gap_chars, 0, gap_chars.len());
            if hits.len() == 1 {
                let m = &hits[0];
                let tname: String = group(&gap_chars, m, 2).iter().collect();
                let trhs: String = group(&gap_chars, m, 3).iter().collect();
                let leading_nl = gap_str.len() - trimmed_gap.len();
                temp_inlines.push((gap_lo + leading_nl, gap_hi, tname, trhs.trim().to_string()));
            } else {
                contiguous = false;
                break;
            }
        }
        if !contiguous {
            continue;
        }

        // Build rewritten stores, inlining single-use temps captured in the gaps.
        let mut rewritten: Vec<(usize, String, String)> = Vec::new();
        for st in &group_stores {
            let mut rhs = format_rhs(st);
            if is_ident(&st.rhs) {
                if let Some((_, _, _, trhs)) = temp_inlines.iter().find(|(_, _, tn, _)| tn == &st.rhs) {
                    rhs = strip_narrow_cast(trhs);
                }
            }
            rewritten.push((st.offset, st.indent.clone(), rhs));
        }

        // Check if any constant store is out of offset order and sort it to its natural offset slot.
        let is_sorted = rewritten.windows(2).all(|w| w[0].0 < w[1].0);
        if !is_sorted {
            // Only reorder when the out-of-order entries are simple constants so we don't move calls.
            let mut sorted = rewritten.clone();
            sorted.sort_by_key(|(off, _, _)| *off);
            let moved_non_const = rewritten.iter().enumerate().any(|(idx, (off, _, rhs))| {
                let new_idx = sorted.iter().position(|(o, _, _)| o == off).unwrap_or(idx);
                new_idx != idx && !is_simple_constant_rhs(rhs) && {
                    // Allow moving past a single moved constant (i.e. only constants jump forward).
                    let moved_past = rewritten[..idx]
                        .iter()
                        .all(|(o, _, r)| *o < *off || is_simple_constant_rhs(r));
                    !moved_past
                }
            });
            if !moved_non_const {
                rewritten = sorted;
            }
        }

        let block_lo = group_stores.first().unwrap().lo;
        let block_hi = group_stores.last().unwrap().hi;
        let body_lines: Vec<String> = rewritten
            .iter()
            .map(|(off, indent, rhs)| format!("{indent}{sym}[{}] = {rhs};", off / 4))
            .collect();
        let replacement = body_lines.join("\n");
        let new_decl = format!("{decl_indent}extern u32 {sym}[{count}];");

        let child = edit(
            source,
            &[
                (decl_lo, decl_hi, cs(&new_decl)),
                (block_lo, block_hi, cs(&replacement)),
            ],
        );
        if child != source && !children.iter().any(|(_, c)| c == &child) {
            children.push((cs(FAMILY), child.clone()));
            if let Some(combined) = apply_global_readback(&child, name) {
                if combined != child && !children.iter().any(|(_, c)| c == &combined) {
                    children.push((cs(FAMILY_READBACK), combined));
                }
            }
            if children.len() >= LIMIT {
                break;
            }
        }
    }

    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name_arg] = args else {
        return None;
    };
    (name == "unsigned_word_table_init.variants").then(|| {
        list(&variants(&text(source), &text(name_arg)), |(family, child)| {
            tuple(&[s(family), s(child)])
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promotes_unsigned_word_table_and_global_readback() {
        let source = concat!(
            "s32 func_80204530();\n",
            "s32 func_8022B1F4(s32 *);\n",
            "extern s32 D_80275E80;\n",
            "extern s32 D_80275F7C;\n",
            "extern volatile long D_80275F84;\n",
            "extern s32 D_80349530;\n",
            "void func_8022AF68(void)\n",
            "{\n",
            "  int __repair_operand;\n",
            "  long long temp_t7;\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 0)) = 0x800DA800;\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 4)) = 0x80100000;\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 8)) = 0x80100000;\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 0xC)) = 0x80125800;\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 0x10)) = 0x803DA800;\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 0x14)) = 0x80400000;\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 0x18)) = 0x80000400;\n",
            "  __repair_operand = (unsigned char)(func_80204530() + 0x80000400);\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 0x2C)) = 0x80000400;\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 0x1C)) = __repair_operand;\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 0x20)) = 0x80200000;\n",
            "  *((s32 **) (((char *) (&D_80275E80)) + 0x24)) = &D_80349530;\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 0x28)) = 0x80000000;\n",
            "  temp_t7 = func_80204530() + 0x80000440;\n",
            "  D_80275F84 = temp_t7;\n",
            "  D_80275F7C = temp_t7;\n",
            "}\n",
        );
        let out = variants(&cs(source), &cs("func_8022AF68"));
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0.iter().collect::<String>(), FAMILY);
        assert_eq!(out[1].0.iter().collect::<String>(), FAMILY_READBACK);

        let combined: String = out[1].1.iter().collect();
        assert!(combined.contains("extern u32 D_80275E80[12];"));
        assert!(combined.contains("D_80275E80[7] = func_80204530() + 0x80000400;"));
        assert!(combined.contains("D_80275E80[9] = (u32)&D_80349530;"));
        assert!(combined.contains("D_80275E80[11] = 0x80000400;"));
        assert!(combined.find("D_80275E80[10]").unwrap() < combined.find("D_80275E80[11]").unwrap());
        assert!(combined.contains("extern s32 D_80275F84;"));
        assert!(combined.contains("D_80275F84 = func_80204530() + 0x80000440;\n  D_80275F7C = D_80275F84;"));
    }

    #[test]
    fn skips_table_without_high_bit_constants() {
        let source = concat!(
            "extern s32 D_80275E80;\n",
            "void f(void)\n",
            "{\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 0)) = 1;\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 4)) = 2;\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 8)) = 3;\n",
            "  *((s32 *) (((char *) (&D_80275E80)) + 12)) = 4;\n",
            "}\n",
        );
        let out = variants(&cs(source), &cs("f"));
        assert!(out.is_empty());
    }
}
