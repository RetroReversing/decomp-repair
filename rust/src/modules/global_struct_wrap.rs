//! Wrap a multi-use scalar `extern` global in a single-field struct:
//! `extern s32 D_8011F7DC;` -> `extern struct { s32 value; } D_8011F7DC;`
//! and rewrite its uses to `D_8011F7DC.value`.
//!
//! Under `gcc-2.7.2-kmc -O2 -g`, scalar globals are reloaded via `%hi/%lo`
//! at each use, whereas a struct global's base address is cached in a
//! callee-saved register across calls and branches (observed in
//! `func_80126FA8`, `func_80001C30`, and `func_8000FF90`).

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_struct_wrap",
    families: &["global_struct_wrap"],
    needs: &["source", "name"],
    order: 183,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn rewrite_uses(body: &[char], ident: &[char]) -> Option<(Vec<char>, usize)> {
    let n = ident.len();
    if n == 0 || body.len() < n {
        return None;
    }
    let mut out = Vec::with_capacity(body.len() + 32);
    let mut i = 0;
    let mut count = 0usize;
    while i < body.len() {
        if i + n <= body.len() && &body[i..i + n] == ident {
            let prev_ok = i == 0 || !is_ident_char(body[i - 1]);
            let next_ok = i + n == body.len() || !is_ident_char(body[i + n]);
            if prev_ok && next_ok {
                // Skip if preceded by `.` or `->` (already a field name)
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
                // Bail out if address-of `&ident` is taken (type would change)
                if p > 0 && body[p - 1] == '&' && (p == 1 || body[p - 2] != '&') {
                    return None;
                }
                // Skip if already followed by `.` (already struct-accessed)
                if i + n < body.len() && body[i + n] == '.' {
                    return None;
                }
                out.extend_from_slice(ident);
                out.extend_from_slice(&['.', 'v', 'a', 'l', 'u', 'e']);
                count += 1;
                i += n;
                continue;
            }
        }
        out.push(body[i]);
        i += 1;
    }
    if count >= 1 {
        Some((out, count))
    } else {
        None
    }
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let pat = re_m(
        r"^([ \t]*)extern\s+((?:s32|u32|s16|u16|s8|u8|f32|f64|int|unsigned\s+int|void)(?:\s*\*+)?)\s*([A-Za-z_][A-Za-z0-9_]*)\s*;",
    );

    let mut multi: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut single: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for m in finditer(&pat, source, 0, source.len()) {
        let Some(start) = m[0] else { continue };
        let Some(end) = m[1] else { continue };
        let indent: String = group(source, &m, 1).iter().collect();
        let ty: String = group(source, &m, 2).iter().collect();
        let ident_chars = group(source, &m, 3);
        let ident: String = ident_chars.iter().collect();
        if ty.trim() == "void" {
            continue;
        }

        let Some((rewritten_tail, count)) = rewrite_uses(&source[end..], ident_chars) else {
            continue;
        };

        let decl: Vec<char> = format!("{indent}extern struct {{ {ty} value; }} {ident};")
            .chars()
            .collect();
        let mut candidate = Vec::with_capacity(source.len() + 64);
        candidate.extend_from_slice(&source[..start]);
        candidate.extend_from_slice(&decl);
        candidate.extend_from_slice(&rewritten_tail);
        if candidate != source {
            if count >= 2 {
                multi.push((cs("global_struct_wrap"), candidate));
            } else {
                single.push((cs("global_struct_wrap"), candidate));
            }
        }
    }
    multi.extend(single);
    multi.truncate(4);
    multi
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_struct_wrap.variants" => {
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
    fn wraps_multi_use_scalar_extern() {
        let src: Vec<char> = "\
extern s32 D_8011F7DC;

void func_80126FA8(void) {
    D_8011F7DC |= 0x100;
    while (D_8011F7DC & 0x100) {
    }
}
"
        .chars()
        .collect();
        let out = variants(&src, &cs("func_80126FA8"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, cs("global_struct_wrap"));
        let txt: String = out[0].1.iter().collect();
        assert!(txt.contains("extern struct { s32 value; } D_8011F7DC;"));
        assert!(txt.contains("D_8011F7DC.value |= 0x100;"));
        assert!(txt.contains("while (D_8011F7DC.value & 0x100)"));
    }

    #[test]
    fn wraps_single_use_pointer_and_skips_address_taken() {
        let single_ptr: Vec<char> = "\
extern void *D_8009E928;
s32 f(void *arg0) { return g(arg0, D_8009E928); }
"
        .chars()
        .collect();
        let out = variants(&single_ptr, &cs("f"));
        assert_eq!(out.len(), 1);
        let txt: String = out[0].1.iter().collect();
        assert!(txt.contains("extern struct { void * value; } D_8009E928;"));
        assert!(txt.contains("g(arg0, D_8009E928.value)"));

        let addr: Vec<char> = "\
extern s32 D_8011F7DC;
void g(s32 *);
void f(void) { g(&D_8011F7DC); D_8011F7DC = 1; }
"
        .chars()
        .collect();
        assert!(variants(&addr, &cs("f")).is_empty());
    }
}
