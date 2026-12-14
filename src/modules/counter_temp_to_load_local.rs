//! Move a named counter temporary (`t = G - 1; G = t; lhs = load(t);`) onto the loaded value
//! (`G--; t = load(G); lhs = t;`).
//!
//! Under IDO 7.1 (`-O2`), a named `s32` local assigned `G - 1` (`t = depth - 1; depth = t;`) takes a
//! `uopt` global register (`$v0`), leaving the subsequent array/table load in a local temporary (`$t8`).
//! When the original C instead wrote `depth--;` (an unnamed update) and held the loaded word in that
//! `s32` local before storing it into a stack struct field (`t = table[depth]; loc.a = t;`), `depth - 1`
//! stays in `$t6`/`$t7`/`$t8` while the loaded word takes `$v0` and shifts the counter load and address
//! to `$v1`/`$a1`. On an N64 display-state pop routine (`func_8022337C`, 28 insns), this single rewrite
//! closed the remaining 8 register-allocation differences (40 -> 0).
//!
//! When the counter `G` is declared `u8`/`u16`, an explicit `(t & 0xFF)` / `(t & 0xFFFF)` mask from m2c
//! is redundant with reading `G` after `G--;` and is simplified to `G` (since `G = t` already narrowed
//! the value to `G`'s width). The rewrite only fires when `t` is dead after the third statement.
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;
use std::sync::OnceLock;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "counter_temp_to_load_local",
    families: &["counter_temp_to_load_local"],
    needs: &["source", "name"],
    order: 159,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "counter_temp_to_load_local";
const LIMIT: usize = 6;

fn re_triple() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // 1 indent, 2 t, 3 g, 4 op (+ or -), 5 gap1, 6 g2, 7 t2, 8 gap2, 9 lhs, 10 rhs
    R.get_or_init(|| {
        re(&format!(
            r"(?m)^([ \t]*)({IDENT})\s*=\s*({IDENT})\s*([+-])\s*1\s*;(\s*)({IDENT})\s*=\s*({IDENT})\s*;(\s*)([^;{{}}=\n]+?)\s*=(?!=)\s*([^;{{}}\n]+);"
        ))
    })
}

fn word_in(word: &str, text: &str) -> bool {
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let end = at + word.len();
        let before = at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_');
        let after = end >= b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_');
        if before && after {
            return true;
        }
        from = end;
    }
    false
}

fn replace_word(text: &str, word: &str, replacement: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let end = at + word.len();
        let before = at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_');
        let after = end >= b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_');
        if before && after {
            out.push_str(&text[from..at]);
            out.push_str(replacement);
        } else {
            out.push_str(&text[from..end]);
        }
        from = end;
    }
    out.push_str(&text[from..]);
    out
}

fn counter_narrow_mask(source: &[char], g: &str) -> Option<&'static str> {
    let u8_re = re(&format!(r"\b(?:u8|unsigned\s+char)\s+{}\b", g));
    if u8_re.search(source, 0).is_some() {
        return Some("0xFF");
    }
    let u16_re = re(&format!(r"\b(?:u16|unsigned\s+short)\s+{}\b", g));
    if u16_re.search(source, 0).is_some() {
        return Some("0xFFFF");
    }
    None
}

fn is_float_local(source: &[char], t: &str) -> bool {
    let f_re = re(&format!(r"\b(?:f32|f64|float|double)\s+{}\b", t));
    f_re.search(source, 0).is_some()
}

fn strip_narrow_mask(rhs: &str, t: &str, g: &str, mask: &str) -> String {
    let mask_pat = if mask == "0xFF" {
        r"(?:0[xX][fF][fF]|255)"
    } else {
        r"(?:0[xX][fF][fF][fF][fF]|65535)"
    };
    let paren_re = re(&format!(r"\(\s*\b{}\b\s*&\s*{}\s*\)", t, mask_pat));
    let mut chars: Vec<char> = rhs.chars().collect();
    loop {
        let Some(m) = paren_re.search(&chars, 0) else {
            break;
        };
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        chars.splice(s..e, g.chars());
    }
    let bare_re = re(&format!(r"\b{}\b\s*&\s*{}", t, mask_pat));
    loop {
        let Some(m) = bare_re.search(&chars, 0) else {
            break;
        };
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        chars.splice(s..e, g.chars());
    }
    chars.into_iter().collect()
}

fn rewrite_at(source: &[char], m: &[Option<usize>]) -> Option<(usize, usize, String)> {
    let indent: String = group(source, m, 1).iter().collect();
    let t: String = group(source, m, 2).iter().collect();
    let g: String = group(source, m, 3).iter().collect();
    let op: String = group(source, m, 4).iter().collect();
    let g2: String = group(source, m, 6).iter().collect();
    let t2: String = group(source, m, 7).iter().collect();
    let lhs: String = group(source, m, 9).iter().collect::<String>().trim().to_string();
    let rhs: String = group(source, m, 10).iter().collect::<String>().trim().to_string();

    if t != t2 || g != g2 || t == g {
        return None;
    }
    if lhs == t || word_in(&t, &lhs) || word_in(&g, &lhs) {
        return None;
    }
    if !word_in(&t, &rhs) || rhs.contains("++") || rhs.contains("--") || rhs.contains(',') {
        return None;
    }
    if is_float_local(source, &t) || rhs.contains("(f32)") || rhs.contains("(f64)") {
        return None;
    }

    let (start, _) = span(m, 1);
    let end = m[1].unwrap();
    let tail: String = source[end..].iter().collect();
    // Only repurpose `t` if it is not referenced anywhere later in the function body.
    let fn_end = tail.find("\n}").unwrap_or(tail.len());
    if word_in(&t, &tail[..fn_end]) {
        return None;
    }

    let step = if op == "-" { "--" } else { "++" };
    let rhs_g = if let Some(mask) = counter_narrow_mask(source, &g) {
        let unmasked = strip_narrow_mask(&rhs, &t, &g, mask);
        replace_word(&unmasked, &t, &g)
    } else {
        replace_word(&rhs, &t, &g)
    };
    if rhs_g == rhs {
        return None;
    }
    let replacement = format!("{indent}{g}{step};\n{indent}{t} = {rhs_g};\n{indent}{lhs} = {t};");
    Some((start, end, replacement))
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if !source.contains(&'=') {
        return vec![];
    }
    let mut edits: Vec<(usize, usize, String)> = vec![];
    for m in finditer(re_triple(), source, 0, source.len()) {
        if let Some(edit) = rewrite_at(source, &m) {
            edits.push(edit);
        }
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (s, e, r) in edits.into_iter().take(LIMIT) {
        let mut text = source.to_vec();
        text.splice(s..e, r.chars());
        if !out.iter().any(|(_, existing)| *existing == text) {
            out.push((cs(FAMILY), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counter_temp_to_load_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn shifts_decrement_temp_to_loaded_value_and_strips_u8_mask() {
        let src = "\
extern s32 gStack;
extern u8 gDepth;

void f(void) {
    s32 t;
    struct { s32 a; u16 b; } loc;

    if (gDepth == 0) {
        return;
    }
    t = gDepth - 1;
    gDepth = t;
    loc.a = *(s32 *)((s8 *)&gStack + ((t & 0xFF) * 4));
    loc.b = 0xFFFF;
}
";
        let out = run(src);
        assert_eq!(out.len(), 1, "{:?}", out);
        assert!(out[0].contains("    gDepth--;\n"), "{}", out[0]);
        assert!(
            out[0].contains("    t = *(s32 *)((s8 *)&gStack + (gDepth * 4));\n"),
            "{}",
            out[0]
        );
        assert!(out[0].contains("    loc.a = t;\n"), "{}", out[0]);
        assert!(!out[0].contains("gDepth = t;"), "{}", out[0]);
    }

    #[test]
    fn handles_increment_and_plain_array_index() {
        let src = "\
extern s32 gArr[];
extern s32 gIdx;

void f(void) {
    s32 t;
    s32 dst[2];

    t = gIdx + 1;
    gIdx = t;
    dst[0] = gArr[t];
}
";
        let out = run(src);
        assert_eq!(out.len(), 1, "{:?}", out);
        assert!(out[0].contains("    gIdx++;\n    t = gArr[gIdx];\n    dst[0] = t;"), "{}", out[0]);
    }

    #[test]
    fn skips_when_temp_is_live_after_store() {
        let src = "\
extern s32 gArr[];
extern u8 gDepth;

s32 f(void) {
    s32 t;
    s32 dst[2];

    t = gDepth - 1;
    gDepth = t;
    dst[0] = gArr[t & 0xFF];
    return t;
}
";
        assert!(run(src).is_empty());
    }
}
