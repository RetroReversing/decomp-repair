//! literal_local_store_chain: a local declared with a literal initializer (`f32 zero = 0.0f;`, often a search's
//! `__repair_` constant) whose only reads are one run of stores (`v[2] = zero; v[1] = zero; v[0] = zero;`), written as
//! one chained assignment of the literal (`v[0] = v[1] = v[2] = 0.0f;`) with the declaration dropped.
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64`, a 620-instruction N64 particle spawner, 1035 -> 790): the initialized local is set
//! at the function's entry, so it is one pseudo live across the whole function and global.c gives it a saved float
//! register (`mtc1 $zero, $f23` in the prologue's block, `swc1 $f23` at the stores). Plain `= 0.0f;` stores become
//! `sw $zero` (combine folds the constant into an integer store, 1500); the chain keeps the value in a float register
//! set beside the stores (`mtc1 $zero, $f0; swc1 $f0` x3), which is the target. `float_literal_chain` does the same for
//! a local *assigned* right before its stores; this one takes the declaration's initializer, wherever the stores are.
//!
//! Both chain orders are offered (the stores' own order reversed first: the first store is the innermost assignment's
//! neighbour, as `float_literal_chain` writes it).
use super::arm_block_support::line_start;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "literal_local_store_chain",
    families: &["literal_local_store_chain"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "literal_local_store_chain";
const TYPES: &str = r"(?:f32|float|f64|double|s32|u32|int|unsigned int|s16|u16|s8|u8)";
const LITERAL: &str = r"[-+]?(?:\d+\.\d*(?:[eE][-+]?\d+)?[fF]?|\.\d+[fF]?|\d+[fF]|0[xX][0-9A-Fa-f]+[uU]?|\d+[uU]?)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let decl = re_m(&format!(r"^[ \t]*{TYPES}[ \t]+({IDENT})[ \t]*=[ \t]*({LITERAL})[ \t]*;[ \t]*\n"));
    let mut out: Vec<(String, Text)> = vec![];
    let mut at = lo;
    while let Some(m) = decl.search(&clean[..hi], at) {
        let (d0, d1) = (m[0].unwrap(), m[1].unwrap());
        at = d1;
        let local = st(&clean[m[2].unwrap()..m[3].unwrap()]);
        let literal: Text = source[m[4].unwrap()..m[5].unwrap()].to_vec();
        // every other mention of the local must be one of a run of adjacent `lvalue = local;` stores
        let word = re(&format!(r"(?<![\w.>]){local}\b"));
        let hits: Vec<usize> = word.find_all(&clean[..hi]).iter().map(|h| h[0].unwrap()).filter(|&s| s >= lo && !(d0 <= s && s < d1)).collect();
        if hits.len() < 2 || re(&format!(r"(?&)\s*{local}\b")).search(&clean[lo..hi], 0).is_some() {
            continue;
        }
        let store = re(&format!(r"([ \t]*)([^;{{}}=\n!<>][^;{{}}\n]*?[^;{{}}=\s!<>])[ \t]*=[ \t]*{local}[ \t]*;[ \t]*\n?"));
        let first_line = match line_start(clean, hits[0] as isize) { Some(p) => p, None => continue };
        let mut pos = first_line;
        let mut stores: Vec<Text> = vec![];
        let mut indent: Text = vec![];
        while let Some(s) = store.match_at(clean, pos) {
            if stores.is_empty() {
                indent = source[s[2].unwrap()..s[3].unwrap()].to_vec();
            }
            let lv = st(&source[s[4].unwrap()..s[5].unwrap()]);
            if re(r"\b(?:if|while|for|return|switch|case)\b").search(&cs(&lv), 0).is_some() {
                break;
            }
            stores.push(cs(lv.trim()));
            pos = s[1].unwrap();
        }
        if stores.len() < 2 || hits.len() != stores.len() || hits.iter().any(|&h| h < first_line || h >= pos) {
            continue;
        }
        let lit = st(&literal);
        let reversed: Vec<String> = stores.iter().rev().map(|t| st(t)).collect();
        let forward: Vec<String> = stores.iter().map(|t| st(t)).collect();
        for order in [reversed, forward] {
            let mut line = st(&indent);
            line.push_str(&order.join(" = "));
            line.push_str(&format!(" = {lit};\n"));
            let child = edit(source, &[(d0, d1, vec![]), (first_line, pos, cs(&line))]);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((FAMILY.to_string(), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "literal_local_store_chain.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn the_initialized_local_becomes_a_chain() {
        let src = "void func(f32 *v, s32 n) {\n  f32 zero = 0.0f;\n  s32 i;\n  for (i = 0; i < n; i++) {\n    g(v);\n  }\n  if (n) {\n    v[2] = zero;\n    v[1] = zero;\n    v[0] = zero;\n    h(v);\n  }\n}\n";
        let got = kids(src);
        assert_eq!(got.len(), 2);
        assert!(got[0].contains("    v[0] = v[1] = v[2] = 0.0f;\n    h(v);"), "{}", got[0]);
        assert!(got[1].contains("    v[2] = v[1] = v[0] = 0.0f;\n"));
        assert!(got.iter().all(|t| !t.contains("zero")));
    }

    #[test]
    fn left_alone() {
        // read somewhere other than the run of stores
        assert!(kids("void func(f32 *v) {\n  f32 zero = 0.0f;\n  v[1] = zero;\n  v[0] = zero;\n  g(zero);\n}\n").is_empty());
        // only one store
        assert!(kids("void func(f32 *v) {\n  f32 zero = 0.0f;\n  v[1] = zero;\n  g(v);\n}\n").is_empty());
        // its address is taken
        assert!(kids("void func(f32 *v) {\n  f32 zero = 0.0f;\n  v[1] = zero;\n  v[0] = zero;\n  g(&zero);\n}\n").is_empty());
    }
}
