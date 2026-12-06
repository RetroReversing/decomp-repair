//! Rust-only repair: the `argN_in` parameter copy scaffolding dropped.
//!
//! A repair that must clear a parameter after its last use declares the parameter as `argN_in`, a local `T argN;`,
//! and starts the body with `argN = argN_in; argN_in = 0;`. The extra local and the dead store reshape the frame and
//! the register choice; the game's function used the parameter directly. Case: two N64 vtable-forwarding thunks
//! (IDO 7.1 -O2), whose frames went from 0x20 to the target's 0x18 once this and the home pointer were dropped.
//!
//! Only the exact three-part scaffold is rewritten, and only when `argN_in` is mentioned nowhere else.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::aero_text::text;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "param_in_scaffold_drop",
    families: &["param_in_scaffold_drop"],
    needs: &["source", "name"],
    order: 93,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "param_in_scaffold_drop";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    let head_from = clean[..part.opening].iter().rposition(|&c| c == '\n').map_or(0, |p| p);
    for m in finditer(&re(r"\b(arg\d+)_in\b"), clean, head_from, part.opening) {
        let base = text(clean, m[2].unwrap(), m[3].unwrap());
        let copy = re(&format!(r"[ \t]*arg{n}\s*=\s*{b}_in\s*;[ \t]*\n[ \t]*{b}_in\s*=\s*0\s*;[ \t]*\n?", n = &base[3..], b = base));
        let Some(c) = finditer(&copy, clean, part.opening, part.end).first().cloned() else { continue };
        let local = re(&format!(r"[ \t]*[A-Za-z_][\w \t]*\*?[ \t]*{b}\s*;[ \t]*\n?", b = base));
        let Some(l) = finditer(&local, clean, part.opening, c[0].unwrap()).first().cloned() else { continue };
        // no other mention of `argN_in`
        let others = finditer(&re(&format!(r"\b{base}_in\b")), clean, part.opening, part.end);
        if others.len() != 2 {
            continue;
        }
        let edits = vec![
            (m[0].unwrap(), m[1].unwrap(), cs(&base)),
            (l[0].unwrap(), l[1].unwrap(), vec![]),
            (c[0].unwrap(), c[1].unwrap(), vec![]),
        ];
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_in_scaffold_drop.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaffold_is_dropped() {
        let src = cs("void f(u8 *arg0_in, s32 arg1) {\n  u8 * arg0;\n    void *t;\n  arg0 = arg0_in;\n  arg0_in = 0;\n\n    g(arg0, arg1);\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let t: String = res[0].1.iter().collect();
        assert_eq!(t, "void f(u8 *arg0, s32 arg1) {\n    void *t;\n\n    g(arg0, arg1);\n}\n");
    }
}
