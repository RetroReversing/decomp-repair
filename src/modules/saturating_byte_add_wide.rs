//! Rust-only repair: a saturating byte add, `sum = old + addend` with a `u8` sum and an `s8` addend whose sign picks the
//! clamp, written the way the compiler wants it (KMC GCC 2.7.2, a four-byte colour/volume fade).
//!
//! Four spellings that only pay off together (alone each scored worse: 320 -> 495 -> 230 -> 140 -> 0 once the loop
//! counter was in its place), so the combined child comes first and each alone follows:
//! - the sum is a full `s32` (`addu` of the raw byte, truncated only where it is stored or compared) and the addend is a
//!   `u8` read (`lbu`) tested for sign as `(s8) addend < 0` (`sll 24; bgez`): an `s8` addend makes the load `lb` and the
//!   sign test free, and a `u8` sum folds the copy the target keeps in `$a0` away;
//! - the sum's operands written addend first (`addu $a1, $v1, $v0` has the old byte first only when the addend was
//!   declared before it; the operand order follows the quantity numbers, not the source order);
//! - the unsigned compare of the two zero-extended bytes written with its sides exchanged (`(u32) (old & 0xFF) > (u32)
//!   (new & 0xFF)`), which exchanges which extension is emitted first and so whether the old byte can keep `$v1`;
//! - the clamp mask `-(cmp)` in a local (`mask = -(cmp); r = sum & mask;`), which puts the sum first in the `and`.
//!
//! The evidence is one function (docs/learnings/function/saturating-byte-add-wide-sum.md); each step's effect was
//! measured with the exact judge, the compiler-internal reasons (quantity order in cse, the extension order of the
//! operands) are hypotheses.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "saturating_byte_add_wide",
    families: &[
        "saturating_byte_add_wide",
        "saturating_byte_add_wide_types",
        "saturating_byte_add_wide_compare_flip",
        "saturating_byte_add_wide_mask_local",
    ],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Edit = (usize, usize, Text);

const FAMILY: &str = "saturating_byte_add_wide";
const TYPES: &str = "saturating_byte_add_wide_types";
const FLIP: &str = "saturating_byte_add_wide_compare_flip";
const MASK: &str = "saturating_byte_add_wide_mask_local";
const UNSIGNED_BYTE: &str = r"(?:u8|unsigned\s+char)";
const SIGNED_BYTE: &str = r"(?:s8|signed\s+char)";

fn text(s: &[char]) -> String {
    s.iter().collect()
}

/// `sum = a + b;` with a `u8` sum, one `s8` operand (the addend) and one `u8` operand (the old byte), and a sign test
/// `addend < 0` somewhere in the function: the edits that widen the sum, make the addend unsigned and cast its test.
fn type_edits(part: &super::integer_repair_support::View) -> Vec<Edit> {
    let clean = &part.clean;
    let body = part.body();
    let sum_re = re(&format!(r"(?m)^[ \t]*({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*\+[ \t]*({IDENT})[ \t]*;"));
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(&sum_re, clean, part.opening, part.end) {
        let (sum, a, b) = (text(group(clean, &hit, 1)), text(group(clean, &hit, 2)), text(group(clean, &hit, 3)));
        let decl_of = |ty: &str, name: &str| re(&format!(r"(?m)^[ \t]*{ty}[ \t]+{name}[ \t]*;")).search(body, 0);
        let (addend, old, addend_first) = if decl_of(SIGNED_BYTE, &b).is_some() && decl_of(UNSIGNED_BYTE, &a).is_some() {
            (b.clone(), a.clone(), false)
        } else if decl_of(SIGNED_BYTE, &a).is_some() && decl_of(UNSIGNED_BYTE, &b).is_some() {
            (a.clone(), b.clone(), true)
        } else {
            continue;
        };
        if decl_of(UNSIGNED_BYTE, &sum).is_none() || sum == old || sum == addend {
            continue;
        }
        let test = re(&format!(r"(?<![\w.>)]){addend}[ \t]*<[ \t]*0\b"));
        let tests = finditer(&test, clean, part.opening, part.end);
        if tests.is_empty() {
            continue;
        }
        // The three declarations, each a type word replaced in place.
        let ty_span = |ty: &str, name: &str| -> Option<(usize, usize)> {
            let m = re(&format!(r"(?m)^[ \t]*({ty})[ \t]+{name}[ \t]*;")).search(clean, part.opening)?;
            Some((m[2]?, m[3]?))
        };
        let (Some(s_sum), Some(s_add)) = (ty_span(UNSIGNED_BYTE, &sum), ty_span(SIGNED_BYTE, &addend)) else { continue };
        edits.push((s_sum.0, s_sum.1, cs("s32")));
        edits.push((s_add.0, s_add.1, cs("u8")));
        for t in &tests {
            let (ts, te) = (t[0].unwrap(), t[1].unwrap());
            edits.push((ts, te, cs(&format!("(s8) {addend} < 0"))));
        }
        if !addend_first {
            let m = (hit[0].unwrap(), hit[1].unwrap());
            let line: Text = clean[m.0..m.1].to_vec();
            let indent: String = text(&line).chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            edits.push((m.0, m.1, cs(&format!("{indent}{sum} = {addend} + {old};"))));
        }
        break;
    }
    edits
}

/// `(u32) (x & 0xFF) < (u32) (y & 0xFF)` (or `<=`, `>`, `>=`) with the two sides exchanged.
fn flip_edits(part: &super::integer_repair_support::View) -> Vec<Edit> {
    let clean = &part.clean;
    let cmp = re(&format!(
        r"\(u32\)[ \t]*\([ \t]*({IDENT})[ \t]*&[ \t]*0xFF[ \t]*\)[ \t]*(<=|>=|<|>)[ \t]*\(u32\)[ \t]*\([ \t]*({IDENT})[ \t]*&[ \t]*0xFF[ \t]*\)"
    ));
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(&cmp, clean, part.opening, part.end) {
        let (x, op, y) = (text(group(clean, &hit, 1)), text(group(clean, &hit, 2)), text(group(clean, &hit, 3)));
        let flipped = match op.as_str() {
            "<" => ">",
            ">" => "<",
            "<=" => ">=",
            _ => "<=",
        };
        edits.push((hit[0].unwrap(), hit[1].unwrap(), cs(&format!("(u32) ({y} & 0xFF) {flipped} (u32) ({x} & 0xFF)"))));
    }
    edits
}

/// `r = v & -(cmp);` as `mask = -(cmp); r = v & mask;` with an `s32 mask;` declared at the top of the function.
fn mask_edits(part: &super::integer_repair_support::View) -> Vec<Edit> {
    let clean = &part.clean;
    let site = re(&format!(r"(?m)^([ \t]*)({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*&[ \t]*-[ \t]*\("));
    let mut name = "mask".to_string();
    let mut n = 1;
    while re(&format!(r"\b{name}\b")).search(clean, 0).is_some() {
        n += 1;
        name = format!("mask{n}");
    }
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(&site, clean, part.opening, part.end) {
        let open = hit[1].unwrap() - 1;
        let Some(past) = close_paren(clean, open) else { continue };
        let Some(semi) = re(r"[ \t]*;").match_at(&clean[past..part.end.min(clean.len())], 0) else { continue };
        let end = past + semi[1].unwrap();
        let (indent, dst, v) = (text(group(clean, &hit, 1)), text(group(clean, &hit, 2)), text(group(clean, &hit, 3)));
        let cmp = text(&part.source[open..past]);
        edits.push((hit[0].unwrap(), end, cs(&format!("{indent}{name} = -{cmp}; {dst} = {v} & {name};"))));
    }
    if !edits.is_empty() {
        edits.push((part.opening + 1, part.opening + 1, cs(&format!("\n    s32 {name};"))));
    }
    edits
}

/// `variants(source, name)`: the combined child first, then each step alone when it applies.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let (types, flip, mask) = (type_edits(&part), flip_edits(&part), mask_edits(&part));
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |family: &str, edits: Vec<Edit>| {
        if edits.is_empty() {
            return;
        }
        let candidate = edit(source, &edits);
        if candidate != source && !out.iter().any(|(_, t)| *t == candidate) {
            out.push((cs(family), candidate));
        }
    };
    // Steps that pay off only together come first: the types need the compare and the mask to be at their best.
    if !types.is_empty() {
        let mut all = types.clone();
        all.extend(flip.clone());
        all.extend(mask.clone());
        push(FAMILY, all);
    }
    push(TYPES, types);
    push(FLIP, flip);
    push(MASK, mask);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "saturating_byte_add_wide.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(arg: &str) -> Text {
    super::fmt::text(arg)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void fade(u8 *p, s8 *q) {\n    u8 old;\n    u8 sum;\n    s8 add;\n    u8 res;\n    add = *q;\n    old = *p;\n    sum = old + add;\n    res = sum;\n    if (add < 0) {\n        res = sum & -((u32) (old & 0xFF) >= (u32) (res & 0xFF));\n    } else if ((u32) (res & 0xFF) < (u32) (old & 0xFF)) {\n        res = 0xFF;\n    }\n    *p = res;\n}\n";

    fn run(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("fade")).into_iter().map(|(f, t)| (text(&f), text(&t))).collect()
    }

    #[test]
    fn combined_child_has_every_step() {
        let out = run(SRC);
        let (family, all) = &out[0];
        assert_eq!(family, FAMILY);
        assert!(all.contains("s32 sum;") && all.contains("u8 add;"), "{all}");
        assert!(all.contains("(s8) add < 0"), "{all}");
        assert!(all.contains("sum = add + old;"), "{all}");
        assert!(all.contains("(u32) (old & 0xFF) > (u32) (res & 0xFF)"), "{all}");
        assert!(all.contains("mask = -((u32) (old & 0xFF) >= (u32) (res & 0xFF)); res = sum & mask;"), "{all}");
        assert!(all.contains("s32 mask;"), "{all}");
    }

    #[test]
    fn each_step_is_offered_alone() {
        let out = run(SRC);
        let families: Vec<&str> = out.iter().map(|(f, _)| f.as_str()).collect();
        assert_eq!(families, vec![FAMILY, TYPES, FLIP, MASK]);
        let flip = &out[2].1;
        assert!(flip.contains("u8 sum;") && flip.contains("(u32) (old & 0xFF) > (u32) (res & 0xFF)"));
    }

    #[test]
    fn a_function_without_a_signed_addend_gets_no_type_step() {
        let src = SRC.replace("s8 add;", "u8 add;");
        let out = run(&src);
        assert!(out.iter().all(|(f, _)| f != FAMILY && f != TYPES));
    }
}
