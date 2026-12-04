//! Swap the two tail operands of a two-statement bitwise-OR chain:
//! `temp = (A) | B; dst = temp | C;` -> `temp = (A) | C; dst = temp | B;`.

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "or_chain_temp_swap",
    families: &["or_chain_temp_swap"],
    needs: &["source", "name"],
    order: 160,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains(" | ") {
        return vec![];
    }

    let rx = re_m(
        r"^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)[ \t]*=[ \t]*(\([^;\n]+\))[ \t]*\|[ \t]*([^;\n]+);[ \t]*\n([ \t]*)([^=\n;]+?)[ \t]*=[ \t]*([A-Za-z_][A-Za-z0-9_]*)[ \t]*\|[ \t]*([^;\n]+);",
    );
    let mut out = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let ind1: String = group(source, &m, 1).iter().collect();
        let tmp1: String = group(source, &m, 2).iter().collect();
        let lhs_expr: String = group(source, &m, 3).iter().collect();
        let b: String = group(source, &m, 4).iter().collect();
        let ind2: String = group(source, &m, 5).iter().collect();
        let dst: String = group(source, &m, 6).iter().collect();
        let tmp2: String = group(source, &m, 7).iter().collect();
        let c: String = group(source, &m, 8).iter().collect();

        if tmp1 != tmp2 || b.trim() == c.trim() {
            continue;
        }
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let prefix: String = source[..start].iter().collect();
        let suffix: String = source[end..].iter().collect();
        let next = format!(
            "{prefix}{ind1}{tmp1} = {lhs_expr} | {c};\n{ind2}{dst} = {tmp1} | {b};{suffix}"
        );
        if next != src {
            out.push((cs("or_chain_temp_swap"), cs(&next)));
            break;
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "or_chain_temp_swap.variants" => {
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
    fn swaps_or_chain_temp_operands() {
        let src = cs("void f(void) {\n    temp = ((v | 1) << 0x10) | v;\n    D_8005E92C = temp | 1;\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("temp = ((v | 1) << 0x10) | 1;"));
        assert!(txt.contains("D_8005E92C = temp | v;"));
    }
}
