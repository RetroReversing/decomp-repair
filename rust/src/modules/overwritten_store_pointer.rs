//! An array element stored twice in a row, the second store written through a pointer to the array.
//!
//! GCC 2.x's flow pass deletes a store to a stack slot that the very next store overwrites, when both address the
//! slot through the frame pointer. A target that keeps the first store (`swc1 $f0, 0x48($sp)` followed by another
//! store to 0x48) was compiled from code whose second store went through a pointer: the dead-store scan only tracks
//! frame-based addresses it sees as such before cse folds the pointer. An N64 drawing function (SN GCC 2.8.1) kept
//! `translation[2] = -(z * k);` before `translation[2] = -15000.0f;`, and only
//! `{ f32 *t = translation; t[2] = -15000.0f; }` kept it in our compile.
//!
//! ```text
//! a[2] = x;              a[2] = x;
//! a[2] = y;      ->      { __typeof__(&a[0]) _p = a; _p[2] = y; }
//! ```
//!
//! Only adjacent statements with the same `name[index]` left side are rewritten, one pair per child.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "overwritten_store_pointer",
    families: &["overwritten_store_pointer"],
    needs: &["source", "name"],
    order: 162,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains('[') {
        return vec![];
    }
    // `name[idx] = e1;` newline, indentation, `name[idx] = e2;` with the same name and index.
    let rx = re(
        r"([A-Za-z_][A-Za-z0-9_]*)\[([A-Za-z0-9_]+)\] = [^;\n]+;\n([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\[([A-Za-z0-9_]+)\] = ([^;\n]+);",
    );
    let mut out = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let a: String = group(source, &m, 1).iter().collect();
        let i: String = group(source, &m, 2).iter().collect();
        let b: String = group(source, &m, 4).iter().collect();
        let j: String = group(source, &m, 5).iter().collect();
        if a != b || i != j {
            continue;
        }
        let value: String = group(source, &m, 6).iter().collect();
        let second_start = m[8].unwrap(); // group 4: the second store's name
        let end = m[1].unwrap();
        let prefix: String = source[..second_start].iter().collect();
        let suffix: String = source[end..].iter().collect();
        let next = format!("{prefix}{{ __typeof__(&{a}[0]) _p = {a}; _p[{i}] = {value}; }}{suffix}");
        if next != src {
            out.push((cs("overwritten_store_pointer"), cs(&next)));
        }
        if out.len() >= 8 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "overwritten_store_pointer.variants" => {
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
    fn second_store_goes_through_pointer() {
        let src = cs("void f(s16 z) {\n    f32 t[3];\n    t[2] = -(z * 0.5f);\n    t[2] = -15000.0f;\n    g(t);\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let out: String = res[0].1.iter().collect();
        assert!(out.contains("t[2] = -(z * 0.5f);\n    { __typeof__(&t[0]) _p = t; _p[2] = -15000.0f; }\n"), "{out}");
    }

    #[test]
    fn different_elements_are_left_alone() {
        let src = cs("void f(void) {\n    f32 t[3];\n    t[1] = 1.0f;\n    t[2] = 2.0f;\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
