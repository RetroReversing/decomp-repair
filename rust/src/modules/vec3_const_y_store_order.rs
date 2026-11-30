//! Rust-only repair: reorder m2c's hoisted constant `f32` store at `off + 4`
//! back after the `off` store into natural `(x, y, z)` field order.
//!
//! Matches `func_8010C428` under `gcc-2.7.2-kmc -O2 -g`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "vec3_const_y_store_order",
    families: &["vec3_const_y_store_order"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "vec3_const_y_store_order";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn parse_off(s: &str) -> Option<i64> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<i64>().ok()
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `M2C_FIELD(dst, f32 *, OFF_Y) = val_y; M2C_FIELD(dst, f32 *, OFF_X) = expr_x;`
    // where OFF_Y == OFF_X + 4.
    let pat = re(&format!(
        r"(M2C_FIELD\(({IDENT}),\s*f32\s*\*\s*,\s*(0x[0-9A-Fa-f]+|\d+)\)\s*=\s*[^\n;]+;)\s*((?:do\s*\{{\s*)*M2C_FIELD\(({IDENT}),\s*f32\s*\*\s*,\s*(0x[0-9A-Fa-f]+|\d+)\)\s*=\s*[^\n;]+;(?:\s*\}}\s*while\s*\(0\)\s*;)*)"
    ));
    let mut all_edits: Vec<(usize, usize, Vec<char>)> = vec![];
    for m in finditer(&pat, clean, part.opening, part.end) {
        let s_y = to_string(group(clean, &m, 1));
        let dst1 = to_string(group(clean, &m, 2));
        let off_y = parse_off(&to_string(group(clean, &m, 3)));
        let s_x = to_string(group(clean, &m, 4));
        let dst2 = to_string(group(clean, &m, 5));
        let off_x = parse_off(&to_string(group(clean, &m, 6)));
        if dst1 != dst2 {
            continue;
        }
        if let (Some(oy), Some(ox)) = (off_y, off_x) {
            if oy == ox + 4 {
                let repl = cs(&format!("{s_x}\n    {s_y}"));
                all_edits.push((m[0].unwrap(), m[1].unwrap(), repl));
            }
        }
    }
    if !all_edits.is_empty() {
        push(edit(source, &all_edits));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "vec3_const_y_store_order.variants" => {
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
    fn swaps_hoisted_y_store_after_x_store() {
        let src = cs(
            "void func(void *arg1, f32 temp) {\n    M2C_FIELD(arg1, f32 *, 0xB4) = temp;\n    M2C_FIELD(arg1, f32 *, 0xB0) = 1.0f;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.find("0xB0").unwrap() < s.find("0xB4").unwrap()
        }));
    }
}
