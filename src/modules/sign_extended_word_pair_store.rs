//! Rust-only repair: a word pair storing a value's sign (`(s32)x >> 31`) at K and the value at K + 4 is one
//! `s64` store of the sign-extended value.
//!
//! m2c and a search write a 64-bit field set from a 32-bit value (`p->wide = (s32)x;`) as the two halves a
//! 32-bit target stores: `*(s32 *)(p + 0x98) = (s32)x >> 31; *(u32 *)(p + 0x9C) = x;`. The compiler then computes
//! the sign into the next free register and stores `x` from where it is. The original's DImode value is one
//! register pair (`move $t1, $v0; sra $t0, $v0, 31`, then `sw $t0, 0x98; sw $t1, 0x9C`), a copy that no
//! spelling of two word stores gives. A colour-word setter (SN GCC 2.8.1 -O2, `-mips3 -mfp64`) stalled at 305
//! with the pair and went to 110 with the `s64` store; `local_web_split` and `parameter_mask_hoist` closed the
//! rest (40, 0), each only after it, so the family also offers that chain as children of its own.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sign_extended_word_pair_store",
    families: &["sign_extended_word_pair_store"],
    needs: &["source", "name"],
    order: 40,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sign_extended_word_pair_store";
/// At most this many chained children (the pair store, then `local_web_split`, then `parameter_mask_hoist`).
const CHAINED: usize = 12;
type Text = Vec<char>;

const WORD: &str = r"(?:s32|u32|int|unsigned int|unsigned|M2C_UNK|M2C_UNK32)";
const NUM: &str = r"0[xX][0-9A-Fa-f]+|\d+";

fn num(t: &[char]) -> Option<i64> {
    let s: String = t.iter().collect();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

/// One word store: (start, end, cast text, base, offset, value).
struct Store {
    a: usize,
    b: usize,
    cast: Text,
    base: Text,
    off: i64,
    value: Text,
}

fn stores(text: &[char]) -> Vec<Store> {
    let pat = re(&format!(
        r"\*\s*\(\s*{WORD}\s*\*\s*\)\s*\(\s*(\(\s*(?:char|s8|u8|unsigned char|signed char)\s*\*\s*\))\s*([A-Za-z_]\w*)\s*\+\s*({NUM})\s*\)\s*=\s*([^;{{}}]+?)\s*;"
    ));
    let mut out = vec![];
    for m in finditer(&pat, text, 0, text.len()) {
        let (a, b) = span(&m, 0);
        let Some(off) = num(group(text, &m, 3)) else { continue };
        out.push(Store { a, b, cast: group(text, &m, 1).to_vec(), base: group(text, &m, 2).to_vec(), off, value: group(text, &m, 4).to_vec() });
    }
    out
}

/// The value whose sign `v` is: `(s32)x >> 31` or `x >> 31` gives `x` (with its cast kept).
fn sign_of(v: &[char]) -> Option<Text> {
    let s: String = v.iter().collect();
    let m = re(r"^\s*(\(\s*s32\s*\)\s*)?\(?\s*([A-Za-z_]\w*)\s*\)?\s*>>\s*31\s*$").search(&cs(&s), 0)?;
    let t = cs(&s);
    Some(group(&t, &m, 2).to_vec())
}

fn strip_casts(v: &[char]) -> Text {
    let s: String = v.iter().collect();
    let t = cs(&s);
    match re(r"^\s*(?:\(\s*(?:s32|u32|int|unsigned)\s*\)\s*)?([A-Za-z_]\w*)\s*$").search(&t, 0) {
        Some(m) => group(&t, &m, 1).to_vec(),
        None => t.iter().filter(|c| !c.is_whitespace()).copied().collect(),
    }
}

/// The source with every adjacent sign/value word pair as one `s64` store.
fn pair_store(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let body = part.body();
    let shift = part.opening + 1;
    let found = stores(body);
    let mut edits = vec![];
    let mut used = vec![false; found.len()];
    for i in 0..found.len() {
        for j in 0..found.len() {
            if i == j || used[i] || used[j] {
                continue;
            }
            let (hi, lo) = (&found[i], &found[j]);
            if hi.base != lo.base || lo.off != hi.off + 4 || hi.off % 8 != 0 {
                continue;
            }
            let Some(x) = sign_of(&hi.value) else { continue };
            if strip_casts(&lo.value) != x {
                continue;
            }
            // Adjacent statements only: nothing but blanks between the first store's end and the second's start.
            let (first, second) = if hi.a < lo.a { (hi, lo) } else { (lo, hi) };
            if !body[first.b..second.a].iter().all(|c| c.is_whitespace()) {
                continue;
            }
            let base: String = hi.base.iter().collect();
            let cast: String = hi.cast.iter().collect();
            let xs: String = x.iter().collect();
            let text = format!("*(s64 *)({cast}{base} + 0x{:X}) = (s32){xs};", hi.off);
            edits.push((shift + first.a, shift + first.b, cs(&text)));
            edits.push((shift + first.b, shift + second.b, vec![]));
            used[i] = true;
            used[j] = true;
        }
    }
    if edits.is_empty() {
        return None;
    }
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(text) = pair_store(source, name) else { return vec![] };
    if text == source {
        return vec![];
    }
    let mut out = vec![(FAMILY.to_string(), text.clone())];
    // The pair alone moves the register pair; the operand chain around it then wants its own steps.
    'outer: for (_, split) in super::local_web_split::variants(&text, name) {
        for (_, child) in super::parameter_shape_repairs::mask_hoist(&split, name) {
            if out.len() > CHAINED {
                break 'outer;
            }
            if !out.iter().any(|(_, t)| *t == child) {
                out.push((FAMILY.to_string(), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sign_extended_word_pair_store.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "void f(void *p, u32 a, s32 b)\n{\n    u32 t;\n    u32 both;\n\n    t = (a >> 2) & 0x3E;\n    t = (b & 1) | t;\n    t = t & 0xFFFF;\n    both = (t << 16) | t;\n    *(s32 *)((char *)p + 0x98) = (s32)both >> 31;\n    *(u32 *)((char *)p + 0x9C) = both;\n}\n";

    #[test]
    fn writes_the_pair_as_one_sign_extended_store() {
        let out = run(SRC);
        assert!(!out.is_empty());
        assert!(out[0].contains("    *(s64 *)((char *)p + 0x98) = (s32)both;\n}\n"), "{}", out[0]);
        assert!(!out[0].contains("0x9C"));
    }

    #[test]
    fn offers_the_chain_after_it() {
        let out = run(SRC);
        assert!(out.len() > 1, "{out:?}");
        assert!(out.iter().all(|t| t.contains("*(s64 *)((char *)p + 0x98)")));
    }

    #[test]
    fn value_first_order_works_too() {
        let src = "void f(s8 *p, s32 x)\n{\n    *(u32 *)((u8 *)p + 0x14) = x;\n    *(s32 *)((u8 *)p + 0x10) = x >> 31;\n}\n";
        let out = run(src);
        assert_eq!(out[0], "void f(s8 *p, s32 x)\n{\n    *(s64 *)((u8 *)p + 0x10) = (s32)x;\n}\n");
    }

    #[test]
    fn leaves_other_pairs() {
        // Another value in the low word, a misaligned offset, a shift that is not the sign.
        assert!(run(&SRC.replace("= both;", "= t;")).is_empty());
        assert!(run(&SRC.replace("0x98) = (s32)both >> 31", "0x94) = (s32)both >> 31").replace("0x9C", "0x98")).is_empty());
        assert!(run(&SRC.replace(">> 31", ">> 30")).is_empty());
        // Not adjacent.
        assert!(run(&SRC.replace(">> 31;\n", ">> 31;\n    g = 1;\n")).is_empty());
    }
}
