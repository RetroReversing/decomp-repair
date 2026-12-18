//! Rewrite a scalar `extern T D_XXXXXXXX;` global that is both value-accessed
//! and address-taken (`&D_XXXXXXXX`) as a non-zero-offset struct field of the
//! preceding address (`extern struct { u8 pad[0x4]; T value; } D_<addr-4>;`,
//! with uses rewritten to `D_<addr-4>.value` and `&D_<addr-4>.value`).
//!
//! Under IDO 7.1 `-O2`, a standalone scalar global that is both read and
//! address-taken has `&G` CSE'd into a register (`lui/addiu $a2; lhu $v0, ($a2)`)
//! across a loop, whereas a non-zero-offset struct member emits a direct
//! `lui/lhu %lo` load at entry and materialises the address separately at the
//! `&S.field` call site (observed on `func_80233CE8` in `aero-fighters-assaul`:
//! 315 -> 0).

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scalar_addr_offset_struct",
    families: &["scalar_addr_offset_struct"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn contains_ident(haystack: &[char], ident: &[char]) -> bool {
    let n = ident.len();
    if n == 0 || haystack.len() < n {
        return false;
    }
    let mut i = 0;
    while i + n <= haystack.len() {
        if &haystack[i..i + n] == ident {
            let prev_ok = i == 0 || !is_ident_char(haystack[i - 1]);
            let next_ok = i + n == haystack.len() || !is_ident_char(haystack[i + n]);
            if prev_ok && next_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn rewrite_uses(body: &[char], ident: &[char], replacement: &[char]) -> Option<Vec<char>> {
    let n = ident.len();
    if n == 0 || body.len() < n {
        return None;
    }
    let mut out = Vec::with_capacity(body.len() + 64);
    let mut i = 0;
    let mut plain_uses = 0usize;
    let mut addr_uses = 0usize;
    while i < body.len() {
        if i + n <= body.len() && &body[i..i + n] == ident {
            let prev_ok = i == 0 || !is_ident_char(body[i - 1]);
            let next_ok = i + n == body.len() || !is_ident_char(body[i + n]);
            if prev_ok && next_ok {
                let mut p = i;
                while p > 0 && (body[p - 1] == ' ' || body[p - 1] == '\t') {
                    p -= 1;
                }
                if p > 0 && body[p - 1] == '.' {
                    out.extend_from_slice(ident);
                    i += n;
                    continue;
                }
                if p >= 2 && body[p - 2] == '-' && body[p - 1] == '>' {
                    out.extend_from_slice(ident);
                    i += n;
                    continue;
                }
                let mut q = i + n;
                while q < body.len() && (body[q] == ' ' || body[q] == '\t') {
                    q += 1;
                }
                if q < body.len() && (body[q] == '.' || body[q] == '[') {
                    return None;
                }
                if p > 0 && body[p - 1] == '&' && (p == 1 || body[p - 2] != '&') {
                    addr_uses += 1;
                } else {
                    plain_uses += 1;
                }
                out.extend_from_slice(replacement);
                i += n;
                continue;
            }
        }
        out.push(body[i]);
        i += 1;
    }
    if plain_uses >= 1 && addr_uses >= 1 {
        Some(out)
    } else {
        None
    }
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let pat = re_m(
        r"^([ \t]*)extern\s+((?:s32|u32|s16|u16|s8|u8|f32|f64|int|unsigned\s+int|short|unsigned\s+short|char|unsigned\s+char|signed\s+char))\s+(D_([0-9A-Fa-f]{8}))\s*;",
    );

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for m in finditer(&pat, source, 0, source.len()) {
        let Some(start) = m[0] else { continue };
        let Some(end) = m[1] else { continue };
        let indent: String = group(source, &m, 1).iter().collect();
        let ty: String = group(source, &m, 2).iter().collect();
        let ident_chars = group(source, &m, 3);
        let hex_str: String = group(source, &m, 4).iter().collect();
        let Ok(addr) = u64::from_str_radix(&hex_str, 16) else {
            continue;
        };
        let offset: u64 = if ty.trim() == "f64" { 8 } else { 4 };
        if addr < offset {
            continue;
        }
        let base_name = format!("D_{:08X}", addr - offset);
        let base_chars: Vec<char> = base_name.chars().collect();
        if contains_ident(source, &base_chars) {
            continue;
        }
        let replacement: Vec<char> = format!("{base_name}.value").chars().collect();
        let Some(rewritten_tail) = rewrite_uses(&source[end..], ident_chars, &replacement) else {
            continue;
        };

        let decl: Vec<char> =
            format!("{indent}extern struct {{ u8 pad[0x{offset:X}]; {ty} value; }} {base_name};")
                .chars()
                .collect();
        let mut candidate = Vec::with_capacity(source.len() + 96);
        candidate.extend_from_slice(&source[..start]);
        candidate.extend_from_slice(&decl);
        candidate.extend_from_slice(&rewritten_tail);
        if candidate != source {
            out.push((cs("scalar_addr_offset_struct"), candidate));
            if out.len() >= 4 {
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scalar_addr_offset_struct.variants" => {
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
    fn rewrites_mixed_value_and_addr_uses() {
        let src: Vec<char> = "\
s32 func_80231C58(s32, char *, u16 *);
extern u16 D_80280BEC;
extern void *gSpritePool;
extern char sSprtNsprtsLabel[];

s32 func_80233CE8(void) {
    s32 i = 0;
    if ((s32) D_80280BEC > 0) {
        u8 *p = gSpritePool;
        do {
            if (p[1] == 0) {
                p[1] = 1;
                return i;
            }
            i++;
            p += 0x64;
        } while (i < (s32) D_80280BEC);
    }
    func_80231C58(i, sSprtNsprtsLabel, &D_80280BEC);
    return -1;
}
"
        .chars()
        .collect();
        let out = variants(&src, &cs("func_80233CE8"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, cs("scalar_addr_offset_struct"));
        let txt: String = out[0].1.iter().collect();
        assert!(txt.contains("extern struct { u8 pad[0x4]; u16 value; } D_80280BE8;"));
        assert!(txt.contains("if ((s32) D_80280BE8.value > 0)"));
        assert!(txt.contains("while (i < (s32) D_80280BE8.value)"));
        assert!(txt.contains("func_80231C58(i, sSprtNsprtsLabel, &D_80280BE8.value);"));
    }

    #[test]
    fn skips_plain_only_addr_only_and_collision() {
        let plain_only: Vec<char> = "\
extern u16 D_80280BEC;
s32 f(void) { return D_80280BEC; }
"
        .chars()
        .collect();
        assert!(variants(&plain_only, &cs("f")).is_empty());

        let addr_only: Vec<char> = "\
extern u16 D_80280BEC;
void g(u16 *);
void f(void) { g(&D_80280BEC); }
"
        .chars()
        .collect();
        assert!(variants(&addr_only, &cs("f")).is_empty());

        let collision: Vec<char> = "\
extern u16 D_80280BE8;
extern u16 D_80280BEC;
void g(u16 *);
s32 f(void) { g(&D_80280BEC); return D_80280BEC + D_80280BE8; }
"
        .chars()
        .collect();
        assert!(variants(&collision, &cs("f")).is_empty());
    }

    #[test]
    fn uses_eight_byte_pad_for_f64() {
        let src: Vec<char> = "\
extern f64 D_80280BF0;
void g(f64 *);
f64 f(void) { g(&D_80280BF0); return D_80280BF0; }
"
        .chars()
        .collect();
        let out = variants(&src, &cs("f"));
        assert_eq!(out.len(), 1);
        let txt: String = out[0].1.iter().collect();
        assert!(txt.contains("extern struct { u8 pad[0x8]; f64 value; } D_80280BE8;"));
        assert!(txt.contains("g(&D_80280BE8.value); return D_80280BE8.value;"));
    }
}
