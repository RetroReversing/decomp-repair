//! Rewrite spurious `(f32)*(s32 *)` field dereferences to `*(f32 *)` / `*(volatile f32 *)`.

use super::integer_repair_support::edit;
use super::pattern_repairs::{close, finditer, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_cast_int_deref_to_float_deref",
    families: &["float_cast_int_deref_to_float_deref"],
    needs: &["source", "name"],
    order: 157,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("(f32)") {
        return vec![];
    }

    // the address ends at its own balanced parenthesis: it nests, and a cast or a call argument may follow it
    let rx = re(r"\(f32\)\s*\*\s*\(\s*(?:s32|u32)\s*\*\s*\)\s*\(");
    let mut sites: Vec<(usize, usize, String)> = vec![];
    for m in finditer(&rx, source, 0, source.len()) {
        let (start, open) = (m[0].unwrap(), m[1].unwrap() - 1);
        let Some(end) = close(source, open, '(', ')') else { continue };
        sites.push((start, end, source[open..end].iter().collect()));
    }
    let mut picks: Vec<Vec<usize>> = (0..sites.len().min(4)).map(|k| vec![k]).collect();
    if sites.len() > 1 {
        picks.insert(0, (0..sites.len()).collect());
    }
    let mut out = Vec::new();
    for pick in picks {
        for ptr_ty in ["f32 *", "volatile f32 *"] {
            let edits: Vec<Edit> = pick.iter().map(|&k| (sites[k].0, sites[k].1, cs(&format!("*({ptr_ty}){}", sites[k].2)))).collect();
            let next = edit(source, &edits);
            if next != source {
                out.push((cs("float_cast_int_deref_to_float_deref"), next));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_cast_int_deref_to_float_deref.variants" => {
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
    fn reads_a_call_argument_with_a_nested_address_and_every_site() {
        let src = cs("void f(u8 *b) { g((f64) (f32)*(s32 *)(*(char **)(b + 0x30) + 4)); h((f32)*(u32 *)(b)); }\n");
        let res = variants(&src, &cs("f"));
        let first: String = res[0].1.iter().collect();
        assert!(first.contains("g((f64) *(f32 *)(*(char **)(b + 0x30) + 4)); h(*(f32 *)(b));"), "{first}");
        assert_eq!(res.len(), 6);
    }

    #[test]
    fn rewrites_float_cast_of_s32_deref() {
        let src = cs("void f(void *arg0) { if (((f32)*(s32 *)((s8 *)arg0 + 0xF8)) < 1.0f) {} }\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        let t0: String = res[0].1.iter().collect();
        let t1: String = res[1].1.iter().collect();
        assert!(t0.contains("(*(f32 *)((s8 *)arg0 + 0xF8))"), "{t0}");
        assert!(t1.contains("(*(volatile f32 *)((s8 *)arg0 + 0xF8))"));
    }
}
