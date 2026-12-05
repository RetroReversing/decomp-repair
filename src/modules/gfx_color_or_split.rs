//! Split 3-channel packed RGB color assignments of the form
//! `col = (r << 0x18) | (g << 0x10) | (b << 8);`
//! into sequential `|=` statements:
//! `col = r << 0x18; col |= g << 0x10; col |= b << 8;`.
//!
//! Under `gcc-2.7.2-kmc -O2`, a single-expression 3-way OR computes into a
//! caller-saved temporary (`$a0`) before moving/merging, which shifts `$s1/$s2`
//! register allocation and instruction scheduling in N64 Gfx display-list
//! builders (observed in `func_8002DB7C` and `func_8002D924`). Splitting into
//! sequential `|=` statements accumulates directly into the callee-saved target
//! register (`$s1`).

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "gfx_color_or_split",
    families: &["gfx_color_or_split"],
    needs: &["source", "name"],
    order: 181,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let pat = re_m(
        r"^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\s*=\s*\(([^\n;]+?<<\s*(?:0x18|24))\)\s*\|\s*\(([^\n;]+?<<\s*(?:0x10|16))\)\s*\|\s*\(([^\n;]+?<<\s*(?:0x8|8))\)\s*;",
    );

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for m in finditer(&pat, source, 0, source.len()) {
        let Some(start) = m[0] else { continue };
        let Some(end) = m[1] else { continue };
        let indent: String = group(source, &m, 1).iter().collect();
        let var: String = group(source, &m, 2).iter().collect();
        let e1: String = group(source, &m, 3).iter().collect();
        let e2: String = group(source, &m, 4).iter().collect();
        let e3: String = group(source, &m, 5).iter().collect();
        let replacement: Vec<char> = format!(
            "{indent}{var} = {};\n{indent}{var} |= {};\n{indent}{var} |= {};",
            e1.trim(),
            e2.trim(),
            e3.trim()
        )
        .chars()
        .collect();
        let mut candidate = Vec::with_capacity(source.len() + 32);
        candidate.extend_from_slice(&source[..start]);
        candidate.extend_from_slice(&replacement);
        candidate.extend_from_slice(&source[end..]);
        if candidate != source {
            out.push((cs("gfx_color_or_split"), candidate));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gfx_color_or_split.variants" => {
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
    fn splits_packed_rgb_color_or() {
        let src: Vec<char> = "\
void func_8002DB7C(void *arg1) {
    temp_s1 = ((((Rec *) arg1)->mC) << 0x18) | ((((Rec *) arg1)->mD) << 0x10) | ((((Rec *) arg1)->mE) << 8);
}
"
        .chars()
        .collect();
        let out = variants(&src, &cs("func_8002DB7C"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, cs("gfx_color_or_split"));
        let res: String = out[0].1.iter().collect();
        assert!(res.contains("    temp_s1 = (((Rec *) arg1)->mC) << 0x18;\n"));
        assert!(res.contains("    temp_s1 |= (((Rec *) arg1)->mD) << 0x10;\n"));
        assert!(res.contains("    temp_s1 |= (((Rec *) arg1)->mE) << 8;"));
    }
}
