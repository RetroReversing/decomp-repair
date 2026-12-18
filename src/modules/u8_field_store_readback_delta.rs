//! Rewrite a constant byte-field store `p->b = K` as a read-back delta of an earlier byte-field
//! store `p->a = K ± 1` (`p->b = p->a - 1` or `p->a + 1`), flipping raw `s8 *` byte-field casts
//! on `p` to `u8 *` in the same step when all rewritten constants are in `0..=127`.
//!
//! Under IDO 7.1 `-O2`, storing `5` to a `u8` field and later writing `p->f32 = p->f19 - 1`
//! forwards the stored `u8` value from its register (`$t9`) and emits `addiu $t0, $t9, -1`
//! without a reload (hypothesis, unconfirmed in proprietary IDO source). Writing the literal `4`
//! constant-folds it to `addiu $t0, $zero, 4`, while keeping `s8` emits an extra `lb` reload
//! (`aero-fighters-assaul` `func_802CA05C`: 385 -> 0; `s8` read-back alone: 335).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "u8_field_store_readback_delta";
const LIMIT: usize = 12;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 164,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum StoreKind {
    RawCast,
    M2cField,
    StructArrow,
}

struct ByteStore {
    stmt_start: usize,
    stmt_end: usize,
    lhs_start: usize,
    lhs_end: usize,
    type_span: Option<(usize, usize)>,
    is_signed_byte: bool,
    rhs_start: usize,
    rhs_end: usize,
    kind: StoreKind,
    base: String,
    field: String,
    value: i64,
}

fn as_str(t: &[char]) -> String {
    t.iter().collect()
}

fn parse_int(s: &str) -> Option<i64> {
    let trimmed = s.trim().trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else {
        trimmed.parse::<i64>().ok()
    }
}

fn parse_stores(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<ByteStore> {
    let int_lit = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";
    let raw_rx = re(&format!(
        r"(\*\s*\(+\s*(s8|u8)\s*\*\s*\)+\s*\(+\s*\(+\s*(?:(?:signed|unsigned)\s+)?(?:char|s8|u8)\s*\*\s*\)+\s*({IDENT})\s*\)?\s*\+\s*({int_lit})\s*\)+\s*)=\s*({int_lit})\s*;"
    ));
    let m2c_rx = re(&format!(
        r"(M2C_FIELD\s*\(\s*({IDENT})\s*,\s*(s8|u8)\s*\*\s*,\s*({int_lit})\s*\))\s*=\s*({int_lit})\s*;"
    ));
    let arrow_rx = re(&format!(
        r"(?<![.\w>])(({IDENT})\s*->\s*({IDENT}))\s*=\s*({int_lit})\s*;"
    ));

    let mut out = Vec::new();

    for hit in finditer(&raw_rx, clean, opening + 1, end) {
        let Some(val) = parse_int(&as_str(group(source, &hit, 5))) else { continue };
        if !(0..=255).contains(&val) {
            continue;
        }
        let ty = as_str(group(source, &hit, 2));
        let (ts, te) = span(&hit, 2);
        let (ls, le) = span(&hit, 1);
        let (rs, re_pos) = span(&hit, 5);
        out.push(ByteStore {
            stmt_start: span(&hit, 0).0,
            stmt_end: span(&hit, 0).1,
            lhs_start: ls,
            lhs_end: le,
            type_span: Some((ts, te)),
            is_signed_byte: ty == "s8",
            rhs_start: rs,
            rhs_end: re_pos,
            kind: StoreKind::RawCast,
            base: as_str(group(source, &hit, 3)),
            field: as_str(group(source, &hit, 4)),
            value: val,
        });
    }

    for hit in finditer(&m2c_rx, clean, opening + 1, end) {
        let Some(val) = parse_int(&as_str(group(source, &hit, 5))) else { continue };
        if !(0..=255).contains(&val) {
            continue;
        }
        let ty = as_str(group(source, &hit, 3));
        let (ts, te) = span(&hit, 3);
        let (ls, le) = span(&hit, 1);
        let (rs, re_pos) = span(&hit, 5);
        out.push(ByteStore {
            stmt_start: span(&hit, 0).0,
            stmt_end: span(&hit, 0).1,
            lhs_start: ls,
            lhs_end: le,
            type_span: Some((ts, te)),
            is_signed_byte: ty == "s8",
            rhs_start: rs,
            rhs_end: re_pos,
            kind: StoreKind::M2cField,
            base: as_str(group(source, &hit, 2)),
            field: as_str(group(source, &hit, 4)),
            value: val,
        });
    }

    for hit in finditer(&arrow_rx, clean, opening + 1, end) {
        let Some(val) = parse_int(&as_str(group(source, &hit, 4))) else { continue };
        if !(0..=255).contains(&val) {
            continue;
        }
        let (ls, le) = span(&hit, 1);
        let (rs, re_pos) = span(&hit, 4);
        out.push(ByteStore {
            stmt_start: span(&hit, 0).0,
            stmt_end: span(&hit, 0).1,
            lhs_start: ls,
            lhs_end: le,
            type_span: None,
            is_signed_byte: false,
            rhs_start: rs,
            rhs_end: re_pos,
            kind: StoreKind::StructArrow,
            base: as_str(group(source, &hit, 2)),
            field: as_str(group(source, &hit, 3)),
            value: val,
        });
    }

    out.sort_by_key(|s| s.stmt_start);
    out
}

fn straight_line_between(clean: &[char], from: usize, to: usize, base: &str) -> bool {
    if from > to {
        return false;
    }
    let slice = &clean[from..to];
    if slice.iter().any(|&c| matches!(c, '{' | '}' | '?')) {
        return false;
    }
    let ctrl = re(r"\b(?:if|else|for|while|do|switch|case|default|goto|return|break|continue)\b");
    if ctrl.search(slice, 0).is_some() {
        return false;
    }
    let base_assign = re(&format!(r"\b{base}\s*(?:[-+*/%&|^]?=|\+\+|--)"));
    if base_assign.search(slice, 0).is_some() {
        return false;
    }
    let call_rx = re(&format!(r"\b({IDENT})\s*\("));
    for hit in finditer(&call_rx, slice, 0, slice.len()) {
        let callee = as_str(group(slice, &hit, 1));
        if callee != "M2C_FIELD" && callee != "sizeof" {
            return false;
        }
    }
    true
}

fn lhs_as_u8(source: &[char], st: &ByteStore) -> String {
    let raw = as_str(&source[st.lhs_start..st.lhs_end]);
    let trimmed = raw.trim().to_string();
    if st.is_signed_byte {
        if let Some((ts, te)) = st.type_span {
            let rel_s = ts - st.lhs_start;
            let rel_e = te - st.lhs_start;
            let mut chars: Vec<char> = source[st.lhs_start..st.lhs_end].to_vec();
            chars.splice(rel_s..rel_e, ['u', '8']);
            return chars.into_iter().collect::<String>().trim().to_string();
        }
    }
    trimmed
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = &part.clean[part.opening..part.end];
    if re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }

    let all = parse_stores(source, &part.clean, part.opening, part.end);
    if all.len() < 2 {
        return vec![];
    }

    let mut candidates: Vec<((u8, u8, usize, usize), usize, usize, i64)> = Vec::new();
    for b in 1..all.len() {
        let sb = &all[b];
        let mut seen_vals: Vec<i64> = Vec::new();
        for a in 0..b {
            let sa = &all[a];
            if sa.base != sb.base || sa.kind != sb.kind || sa.field == sb.field {
                continue;
            }
            if sa.value <= 0 {
                continue;
            }
            let delta = sb.value - sa.value;
            if delta != -1 && delta != 1 {
                continue;
            }
            if sa.is_signed_byte && sa.value > 127 {
                continue;
            }
            if seen_vals.contains(&sa.value) {
                continue;
            }
            if (a + 1..b).any(|m| all[m].base == sa.base && all[m].field == sa.field) {
                continue;
            }
            if !straight_line_between(&part.clean, sa.stmt_end, sb.stmt_start, &sa.base) {
                continue;
            }
            seen_vals.push(sa.value);

            let repeated = all
                .iter()
                .filter(|s| s.base == sa.base && s.kind == sa.kind && s.value == sa.value)
                .count()
                >= 2;
            let delta_rank = if delta == -1 { 0 } else { 1 };
            let rep_rank = if repeated { 0 } else { 1 };
            candidates.push(((delta_rank, rep_rank, b, a), a, b, delta));
        }
    }

    candidates.sort_by_key(|c| c.0);

    let mut out: Vec<(Text, Text)> = Vec::new();
    for (_, a, b, delta) in candidates {
        let sa = &all[a];
        let sb = &all[b];
        let mut edits: Vec<(usize, usize, Text)> = Vec::new();

        if sa.kind == StoreKind::RawCast || sa.kind == StoreKind::M2cField {
            let all_nonneg_signed = all
                .iter()
                .filter(|s| s.base == sa.base && s.kind == sa.kind && s.is_signed_byte)
                .all(|s| (0..=127).contains(&s.value));
            if all_nonneg_signed {
                for s in &all {
                    if s.base == sa.base && s.kind == sa.kind && s.is_signed_byte {
                        if let Some((ts, te)) = s.type_span {
                            edits.push((ts, te, cs("u8")));
                        }
                    }
                }
            } else {
                for s in [sa, sb] {
                    if s.is_signed_byte {
                        if let Some((ts, te)) = s.type_span {
                            edits.push((ts, te, cs("u8")));
                        }
                    }
                }
            }
        }

        let op = if delta == -1 { "- 1" } else { "+ 1" };
        let readback = format!("{} {}", lhs_as_u8(source, sa), op);
        edits.push((sb.rhs_start, sb.rhs_end, cs(&readback)));
        edits.sort_by_key(|e| e.0);

        let child = edit(source, &edits);
        if child != source && !out.iter().any(|(_, t)| t == &child) {
            out.push((cs(FAMILY), child));
            if out.len() >= LIMIT {
                break;
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "u8_field_store_readback_delta.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn rewrites_raw_s8_stores_to_u8_with_readback_minus_one_first() {
        let src = concat!(
            "extern volatile short D_80327000;\n",
            "extern s32 D_80327048;\n",
            "extern s32 D_80327090;\n",
            "void func_802CA05C(void *arg0)\n",
            "{\n",
            "  *((s8 *) (((char *) arg0) + 0x18)) = 4;\n",
            "  *((s8 *) (((char *) arg0) + 0x1B)) = 0;\n",
            "  *((s8 *) (((char *) arg0) + 0x1C)) = 2;\n",
            "  *((s8 *) (((char *) arg0) + 0x19)) = 5;\n",
            "  *((s8 *) (((char *) arg0) + 0x1A)) = 5;\n",
            "  *((s32 **) (((char *) arg0) + 0x20)) = &D_80327000;\n",
            "  *((s32 **) (((char *) arg0) + 0x24)) = &D_80327000;\n",
            "  *((s32 **) (((char *) arg0) + 0x28)) = &D_80327048; *((s32 **) (((char *) arg0) + 0x2C)) = &D_80327090;\n",
            "  *((s8 *) (((char *) arg0) + 0x30)) = 0;\n",
            "  *((s8 *) (((char *) arg0) + 0x32)) = 4;\n",
            "  *((s8 *) (((char *) arg0) + 0x31)) = 2;\n",
            "  *((s8 *) (((char *) arg0) + 0x33)) = 3;\n",
            "  *((s8 *) (((char *) arg0) + 0x34)) = 1;\n",
            "  *((s8 *) (((char *) arg0) + 0x35)) = 1;\n",
            "}\n",
        );
        let out = run(src, "func_802CA05C");
        assert!(!out.is_empty());
        assert!(out[0].contains("*((u8 *) (((char *) arg0) + 0x19)) = 5;"));
        assert!(out[0].contains(
            "*((u8 *) (((char *) arg0) + 0x32)) = *((u8 *) (((char *) arg0) + 0x19)) - 1;"
        ));
        assert!(!out[0].contains("*((s8 *)"));
    }

    #[test]
    fn rewrites_m2c_field_and_struct_arrow_stores() {
        let m2c = concat!(
            "void f(void *arg0) {\n",
            "    M2C_FIELD(arg0, s8 *, 0x19) = 1U;\n",
            "    M2C_FIELD(arg0, s8 *, 0x32) = 0;\n",
            "}\n",
        );
        let out = run(m2c, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("M2C_FIELD(arg0, u8 *, 0x19) = 1U;"));
        assert!(out[0].contains("M2C_FIELD(arg0, u8 *, 0x32) = M2C_FIELD(arg0, u8 *, 0x19) - 1;"));

        let st = concat!(
            "void f(S *p) {\n",
            "    p->count = 5;\n",
            "    p->last = 4;\n",
            "}\n",
        );
        let out_st = run(st, "f");
        assert_eq!(out_st.len(), 1);
        assert!(out_st[0].contains("p->last = p->count - 1;"));
    }

    #[test]
    fn declines_control_flow_calls_and_overwritten_source() {
        let with_call = concat!(
            "void f(S *p) {\n",
            "    p->a = 5;\n",
            "    helper(p);\n",
            "    p->b = 4;\n",
            "}\n",
        );
        assert!(run(with_call, "f").is_empty());

        let with_if = concat!(
            "void f(S *p) {\n",
            "    p->a = 5;\n",
            "    if (p->x) { p->c = 1; }\n",
            "    p->b = 4;\n",
            "}\n",
        );
        assert!(run(with_if, "f").is_empty());

        let overwritten = concat!(
            "void f(S *p) {\n",
            "    p->a = 5;\n",
            "    p->a = 9;\n",
            "    p->b = 4;\n",
            "}\n",
        );
        assert!(run(overwritten, "f").is_empty());
    }
}
