//! Rust-only repair: a leaf function's addressed locals declared where the target's frame puts them.
//!
//! IDO -O2 gives every declared word a place in declaration order, counted down from the top of the locals, and ends
//! the frame at the deepest local that has a home (one whose address is taken). Locals held in registers but declared
//! above it make the frame larger, with only the `addiu $sp` rows to show it. The target says how many words belong
//! above: with frame N and the highest home H, (N - H - 4) / 4. An N64 fixed-point matrix conversion (ido-5.3 -O2:
//! frame 0x10, homes 4 and 0, six words above its pair: 2 -> 0 with two). `ido_addressed_pair_home_order` does the one
//! shape of a pair in a 0x10 frame; this counts for any frame and number of locals.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, slice};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_leaf_addressed_home_place";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn number(s: &[char]) -> Option<usize> {
    let s: String = s.iter().collect();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => usize::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

/// How many words the target leaves above the addressed locals, `None` for a non-leaf or a frameless function.
fn words_above(asm: &[char]) -> Option<usize> {
    if !re(r"\b(?:jal|jalr)\b").find_all(asm).is_empty() {
        return None;
    }
    let frame = re(r"\baddiu\s+\$sp\s*,\s*\$sp\s*,\s*-(0[xX][0-9a-fA-F]+|\d+)");
    let m = frame.search(asm, 0)?;
    let frame = number(&asm[m[2]?..m[3]?])?;
    let store = re(r"\b(?:sw|swc1)\s+\$(?!s\d|ra|fp|f2\d|f3\d)\w+\s*,\s*(0[xX][0-9a-fA-F]+|\d+)\(\$sp\)");
    let top = store.find_all(asm).iter().filter_map(|m| number(&asm[m[2]?..m[3]?])).filter(|&h| h + 4 <= frame).max()?;
    Some((frame - top - 4) / 4)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some(above) = words_above(asm) else { return vec![] };
    // the leading declarations, one word each: (start, end, name, has an initialiser)
    let line = re(r"[ \t]*(?:register\s+)?(?:(?:s32|u32|f32|int|float|unsigned(?:\s+int)?|long)\s+|[A-Za-z_]\w*\s*\*+\s*)([A-Za-z_]\w*)(\s*=[^;{}]*)?;[ \t]*\n");
    let open = re(r"[ \t]*\n(?:[ \t]*\n)*");
    let Some(m) = open.match_at(&part.clean, part.opening + 1) else { return vec![] };
    let mut at = m[1].unwrap();
    let mut found = vec![];
    while let Some(d) = line.match_at(&part.clean, at) {
        found.push((at, d[1].unwrap(), part.clean[d[2].unwrap()..d[3].unwrap()].to_vec(), d[4].is_some()));
        at = d[1].unwrap();
    }
    let body = slice(&part.clean, at, part.end);
    let addressed: Vec<bool> = found
        .iter()
        .map(|(_, _, n, set)| {
            let n: String = n.iter().collect();
            !set && !re(&format!(r"(?<![&\w])&\s*{n}\b(?!\s*(?:\[|\.|->))")).find_all(body).is_empty()
        })
        .collect();
    let others: Vec<usize> = (0..found.len()).filter(|&i| !addressed[i]).collect();
    let moved: Vec<usize> = (0..found.len()).filter(|&i| addressed[i]).collect();
    if moved.is_empty() || above > others.len() {
        return vec![];
    }
    let mut order = others[..above].to_vec();
    order.extend(&moved);
    order.extend(&others[above..]);
    if order.iter().enumerate().all(|(i, &k)| i == k) {
        return vec![];
    }
    let written: Text = order.iter().flat_map(|&i| source[found[i].0..found[i].1].to_vec()).collect();
    vec![(cs(FAMILY), edit(source, &[(found[0].0, at, written)]))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_leaf_addressed_home_place.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]), &super::fmt::text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(s32 *a) {\n    s32 *lo = a;\n    s32 *hi = a + 8;\n    f32 *p = 0;\n    u32 x;\n    u32 y;\n\n    x = *lo;\n    y = *hi;\n    *p = *(s32 *)&x + *(s32 *)&y;\n}\n";
    const ASM: &str = "glabel f\n/* 0 0 */ addiu $sp, $sp, -0x10\n/* 4 4 */ sw $t0, 0x4($sp)\n/* 8 8 */ sw $t1, 0x0($sp)\n/* c c */ jr $ra\n";

    fn children(asm: &str) -> Vec<String> {
        variants(&cs(SOURCE), &cs("f"), &cs(asm)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn moves_the_pair_below_the_words_the_target_leaves_above_it() {
        let out = children(ASM);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("s32 *hi = a + 8;\n    u32 x;\n    u32 y;\n    f32 *p = 0;\n"), "{}", out[0]);
        assert!(children(&ASM.replace("jr $ra", "jal g")).is_empty());
    }
}
