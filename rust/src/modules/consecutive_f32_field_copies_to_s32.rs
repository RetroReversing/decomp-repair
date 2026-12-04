//! Convert runs of 4+ consecutive `M2C_FIELD(..., f32 *, ...) = (f32) M2C_FIELD(..., f32 *, ...);`
//! struct-copy lines back to `s32 *` word copies.
//!
//! When GCC compiles a struct assignment of floats (e.g. `arg0->prev = arg0->cur;`
//! for a 24-byte `PosRot` in `func_8001A2BC`), it emits integer `lw`/`sw`
//! transfers. m2c lifts them as `f32 *` field copies, which recompile as
//! `lwc1`/`swc1`. Converting runs of 4+ consecutive `f32 *` field copies to
//! `s32 *` restores integer `lw`/`sw` transfers.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "consecutive_f32_field_copies_to_s32",
    families: &["consecutive_f32_field_copies_to_s32"],
    needs: &["source", "name"],
    order: 175,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let rx = re(
        r"([ \t]*)M2C_FIELD\(([A-Za-z_][A-Za-z0-9_]*),\s*f32\s*\*\s*,\s*(0x[0-9A-Fa-f]+|\d+)\)\s*=\s*(?:\(f32\)\s*)?M2C_FIELD\(([A-Za-z_][A-Za-z0-9_]*),\s*f32\s*\*\s*,\s*(0x[0-9A-Fa-f]+|\d+)\)\s*;",
    );
    let matches = finditer(&rx, source, 0, source.len());
    if matches.len() < 4 {
        return vec![];
    }

    // Group into contiguous runs (separated only by whitespace/newlines).
    let mut runs: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = vec![0];
    for i in 1..matches.len() {
        let prev_e = matches[i - 1][1].unwrap();
        let this_s = matches[i][0].unwrap();
        let between_ws = source[prev_e..this_s].iter().all(|c| c.is_whitespace());
        if between_ws {
            cur.push(i);
        } else {
            if cur.len() >= 4 {
                runs.push(cur);
            }
            cur = vec![i];
        }
    }
    if cur.len() >= 4 {
        runs.push(cur);
    }
    if runs.is_empty() {
        return vec![];
    }

    let mut patched: Vec<char> = Vec::with_capacity(source.len());
    let mut cursor = 0;
    for run in &runs {
        for &idx in run {
            let m = &matches[idx];
            let s = m[0].unwrap();
            let e = m[1].unwrap();
            let indent: String = group(source, m, 1).iter().collect();
            let dst: String = group(source, m, 2).iter().collect();
            let doff: String = group(source, m, 3).iter().collect();
            let src: String = group(source, m, 4).iter().collect();
            let soff: String = group(source, m, 5).iter().collect();
            patched.extend_from_slice(&source[cursor..s]);
            let repl = format!(
                "{}M2C_FIELD({}, s32 *, {}) = M2C_FIELD({}, s32 *, {});",
                indent, dst, doff, src, soff
            );
            patched.extend_from_slice(&cs(&repl));
            cursor = e;
        }
    }
    patched.extend_from_slice(&source[cursor..]);
    if patched == source {
        return vec![];
    }
    vec![(cs("consecutive_f32_field_copies_to_s32"), patched)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "consecutive_f32_field_copies_to_s32.variants" => {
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
    fn converts_four_plus_consecutive_f32_field_copies_to_s32() {
        let src = cs(
            "void f(void *arg0) {\n    M2C_FIELD(arg0, f32 *, 0x80) = (f32) M2C_FIELD(arg0, f32 *, 0x68);\n    M2C_FIELD(arg0, f32 *, 0x84) = (f32) M2C_FIELD(arg0, f32 *, 0x6C);\n    M2C_FIELD(arg0, f32 *, 0x88) = (f32) M2C_FIELD(arg0, f32 *, 0x70);\n    M2C_FIELD(arg0, f32 *, 0x8C) = (f32) M2C_FIELD(arg0, f32 *, 0x74);\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("M2C_FIELD(arg0, s32 *, 0x80) = M2C_FIELD(arg0, s32 *, 0x68);"));
        assert!(txt.contains("M2C_FIELD(arg0, s32 *, 0x8C) = M2C_FIELD(arg0, s32 *, 0x74);"));
    }
}
