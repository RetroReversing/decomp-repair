//! Rust-only repair: a store of a narrow parameter written after a run of constant stores, moved up into the run.
//!
//! IDO 7.1 reloads a `u8`/`s16` parameter from its home slot on the stack (`lbu $t6, 0x1f($sp)`) at the place the
//! source reads it, and a store placed after fourteen constant stores gets its `lbu` after them all. The target of an
//! N64 constructor that clears a record had the reload after the third store and the `sb` later, so the game's source
//! stored the parameter into its field between the first constants (60 -> 0). `late_load_store_hoist` does this for a
//! value read from memory; a parameter is not a memory read, and no other family moves a store of one.
//!
//! Same program when the run above holds only constant stores to other cells (no call, no read, no store to the
//! parameter's own cell). One child per place in the run, farthest first. Families:
//! * `narrow_param_store_hoist`.
use super::integer_repair_support::view;
use super::late_load_store_hoist::{assignments, constant_store, is_cell, split_lines, squash};
use super::parameter_copy_drop_repairs::parameters;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_param_store_hoist",
    families: &["narrow_param_store_hoist"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_param_store_hoist";
const PLACES: usize = 16;

fn is_narrow(ty: &[char]) -> bool {
    let t: String = ty.iter().collect();
    matches!(
        t.as_str(),
        "u8" | "s8" | "u16" | "s16" | "char" | "short" | "unsigned char" | "unsigned short" | "signed char" | "signed short"
    )
}

fn trim(x: &[char]) -> &[char] {
    let a = x.iter().position(|c| !c.is_whitespace()).unwrap_or(x.len());
    let b = x.iter().rposition(|c| !c.is_whitespace()).map_or(a, |p| p + 1);
    &x[a..b]
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let narrow: Vec<Text> = parameters(&part).into_iter().filter(|(_, ty)| is_narrow(ty)).map(|(n, _)| n).collect();
    if narrow.is_empty() {
        return vec![];
    }
    let body = split_lines(&part.clean[part.opening..part.end]);
    let original = split_lines(&source[part.opening..part.end]);
    if body.len() != original.len() {
        return vec![];
    }
    let mut out = vec![];
    for at in 1..body.len() {
        let Some(store) = assignments(&body[at]) else { continue };
        if store.len() != 1 || !is_cell(&store[0].0) || !narrow.iter().any(|n| n[..] == *trim(&store[0].1)) {
            continue;
        }
        let own = squash(&store[0].0);
        let mut places: Vec<usize> = vec![];
        let mut head = at;
        while head > 0 {
            let Some(cell) = constant_store(&body[head - 1]) else { break };
            if squash(&cell) == own {
                break;
            }
            places.push(head - 1);
            head -= 1;
        }
        if places.len() < 2 {
            continue;
        }
        for &place in places.iter().rev().take(PLACES) {
            let mut moved: Vec<&Text> = vec![];
            moved.extend(&original[..place]);
            moved.push(&original[at]);
            moved.extend(&original[place..at]);
            moved.extend(&original[at + 1..]);
            let mut child: Text = source[..part.opening].to_vec();
            for (i, l) in moved.iter().enumerate() {
                if i > 0 {
                    child.push('\n');
                }
                child.extend_from_slice(l);
            }
            child.extend_from_slice(&source[part.end..]);
            out.push((cs(FAMILY), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_param_store_hoist.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(u8 *p, u8 v) {\n    g(p + 0x2C);\n    (*(volatile f32 *)((s8 *)p + 0x20)) = 0.0f;\n    (*(volatile f32 *)((s8 *)p + 0x24)) = 0.0f;\n    (*(s32 *)((s8 *)p + 0xDC)) = 0;\n    (*(f32 *)((s8 *)p + 0xF0)) = -1000.0f;\n    (*(u8 *)((s8 *)p + 0x1C)) = v;\n}\n";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn the_store_climbs_into_the_run() {
        let out = run(SRC);
        assert_eq!(out.len(), 4);
        assert!(out.iter().any(|s| s.contains("0x24)) = 0.0f;\n    (*(u8 *)((s8 *)p + 0x1C)) = v;\n    (*(s32 *)")), "{out:?}");
        assert!(out.iter().any(|s| s.contains("g(p + 0x2C);\n    (*(u8 *)((s8 *)p + 0x1C)) = v;\n    (*(volatile f32")));
    }

    #[test]
    fn a_wide_parameter_or_a_call_in_the_run_is_left_alone() {
        assert!(run(&SRC.replace("u8 v", "s32 v")).is_empty());
        assert!(run(&SRC.replace("(*(s32 *)((s8 *)p + 0xDC)) = 0;", "h();")).is_empty());
    }
}
