//! unsigned_counter_conversion: m2c's spelled-out unsigned-to-float conversion of a signed counter
//! (`f = (f64) i; if (i < 0) { f += 4294967296.0; }`, the constant often a raw pool read), with the counter retyped
//! `u32`, as the game declared it: the conversion kept with explicit `(s32)` casts, and (second child) written as the
//! plain conversion the compiler expands itself (`f = (f64) i;`).
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64`, a 620-instruction N64 particle spawner): the `cvt.d.w; bgezl; add.d 2^32` sequence is
//! GCC's own expansion of `(double) unsigned`, so the counter was unsigned, and the function's other loop counter, a
//! `u32` compared with `sltu` in the other arm of an `if`, was the same variable (both in `$s1`). As `s32` the two can't
//! be one variable (`disjoint_local_merge` only joins one type, and `branch_counter_share` needs it); retyped, the
//! merge gives the shared counter its summed references and the target's allocation (105 -> 55 with the merge and
//! `goto_backward_loop`). The cast child keeps the raw pool read for overlays whose literal pool can't be linked yet.
//!
//! Offered when the counter is declared `s32`/`int` and is otherwise only set, stepped and compared for equality (no
//! other signed comparison, division, remainder or shift reads it).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unsigned_counter_conversion",
    families: &["unsigned_counter_conversion"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "unsigned_counter_conversion";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let conv = re(&format!(
        r"(?<![\w.>])({IDENT})\s*=\s*\(\s*(?:f64|double)\s*\)\s*({IDENT})\s*;(\s*)if\s*\(\s*({IDENT})\s*<\s*0\s*\)\s*\{{\s*({IDENT})\s*\+=\s*([^;]*);\s*\}}"
    ));
    let mut out: Vec<(String, Text)> = vec![];
    for m in conv.find_all(&clean[..hi]) {
        if m[0].unwrap() < lo {
            continue;
        }
        let g = |k: usize| st(&clean[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]);
        let (f, i, i2, f2) = (g(1), g(2), g(4), g(5));
        if i != i2 || f != f2 {
            continue;
        }
        let decl = re(&format!(r"\b(s32|int|signed int)([ \t]+{i}[ \t]*;)"));
        let Some(d) = decl.search(&clean[..hi], lo) else { continue };
        // every other read of the counter must not care about its sign
        let signed_use = re(&format!(r"(?<![\w.>]){i}\s*(?:<|>|/|%|>>)(?!=)|(?:<|>|/|%|>>)\s*\(?\s*{i}\b"));
        let (cs0, ce) = (m[0].unwrap(), m[1].unwrap());
        let others = signed_use.find_all(&clean[..hi]).iter().any(|h| {
            let p = h[0].unwrap();
            p >= lo && !(cs0 <= p && p < ce)
        });
        if others {
            continue;
        }
        let retype = (d[2].unwrap(), d[3].unwrap(), cs("u32"));
        let ws = st(&source[m[6].unwrap()..m[7].unwrap()]);
        let added = st(&source[m[12].unwrap()..m[13].unwrap()]);
        let cast = format!("{f} = (f64) (s32) {i};{ws}if (((s32) {i}) < 0){ws}{{{ws}  {f} += {added};{ws}}}");
        let plain = format!("{f} = (f64) {i};");
        for text in [cast, plain] {
            let child = edit(source, &[retype.clone(), (cs0, ce, cs(&text))]);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((FAMILY.to_string(), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_counter_conversion.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn the_counter_becomes_unsigned() {
        let src = "void func(f32 n) {\n  s32 i;\n  f64 f;\n  i = 0;\nloop:\n  f = (f64) i;\n  if (i < 0)\n  {\n    f += *((f64 *) 0x217D20);\n  }\n  if (((f32) f) < n)\n  {\n    i += 1;\n    g();\n    goto loop;\n  }\n}\n";
        let got = kids(src);
        assert_eq!(got.len(), 2);
        assert!(got[0].contains("  u32 i;\n") && got[0].contains("  f = (f64) (s32) i;\n  if (((s32) i) < 0)\n  {\n    f += *((f64 *) 0x217D20);\n  }"), "{}", got[0]);
        assert!(got[1].contains("  u32 i;\n") && got[1].contains("  f = (f64) i;\n  if (((f32) f) < n)"), "{}", got[1]);
    }

    #[test]
    fn left_alone() {
        // a signed comparison elsewhere
        assert!(kids("void func(s32 m) {\n  s32 i;\n  f64 f;\n  f = (f64) i;\n  if (i < 0) {\n    f += 4294967296.0;\n  }\n  if (i < m) {\n    g(f);\n  }\n}\n").is_empty());
        // a different variable tested
        assert!(kids("void func(s32 j) {\n  s32 i;\n  f64 f;\n  f = (f64) i;\n  if (j < 0) {\n    f += 4294967296.0;\n  }\n  g(f);\n}\n").is_empty());
    }
}
