//! Mark a loop-incremented `extern s32`/`u32` global as `volatile` when GCC hoists its load.

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "volatile_global_loop_inc",
    families: &["volatile_global_loop_inc"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !(src.contains("while") || src.contains("for (") || src.contains("goto loop")) {
        return vec![];
    }

    let rx = re_m(r"^extern\s+(s32|u32|s16|u16|s8|u8)\s+(D_[0-9A-Fa-f]{8});");
    let mut out = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let ty: String = group(source, &m, 1).iter().collect();
        let sym: String = group(source, &m, 2).iter().collect();
        let is_inc = src.contains(&format!("{sym} += 1"))
            || src.contains(&format!("{sym}++"))
            || src.contains(&format!("{sym} = "));
        if !is_inc {
            continue;
        }
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let prefix: String = source[..start].iter().collect();
        let suffix: String = source[end..].iter().collect();
        let next = format!("{prefix}extern volatile {ty} {sym};{suffix}");
        if next != src {
            out.push((cs("volatile_global_loop_inc"), cs(&next)));
            if out.len() >= 3 {
                break;
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_global_loop_inc.variants" => {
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
    fn marks_loop_incremented_global_volatile() {
        let src = cs("extern s32 D_800606E4;\nvoid f(void) { while (1) { D_800606E4 += 1; } }\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("extern volatile s32 D_800606E4;"));
    }
}
