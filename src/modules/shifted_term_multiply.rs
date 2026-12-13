//! Rust-only repair: a left-shifted term of a sum, `(g) + ((r) << 8)`, written as the product `(g) + ((r) * 256)`.
//!
//! Observed on SN64 GCC 2.7.2 (`-G0 -mips3 -O2`), a 4731-instruction quad emitter of an N64 game whose colours are
//! `s16` locals packed two to a halfword store, `p[6] = g + (r << 8)`. With the shift, combine folds the operand's sign
//! extension away under the truncating halfword store and emits one `sll 8`; the target keeps `sll 16; sra 8` (the
//! signed halfword widened, then scaled). Written `r * 256` the multiply reaches combine as a product of the
//! sign-extended operand and the pair stays: every emit of the function matched at once (42302 -> 2005). Hypothesis,
//! not confirmed in combine.c: the shift is simplified through `force_to_mode` under the store's narrower mode, which
//! the `mult` form is not offered.
//!
//! Sites: a term `(X << K)` (X an identifier or a parenthesised group, K a constant 1..15) in parentheses of its own
//! that is an operand of a binary `+`, in the function or in a `#define` body the function expands
//! (the case's packing was a macro). One child per site (at most `LIMIT`), then one with every site: the emitter's
//! four macro sites only paid off together. Gated on the target having an `sra`.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shifted_term_multiply",
    families: &["shifted_term_multiply"],
    needs: &["source", "name", "asm"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "shifted_term_multiply";
const LIMIT: usize = 12;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `(start, end)` of every `#define` (with its `\` continuation lines) whose name the function's body names, also
/// through another such define.
fn define_spans(clean: &[char], body: &[char]) -> Vec<(usize, usize)> {
    let mut defs: Vec<(String, usize, usize)> = vec![];
    let head = re(r"(?m)^[ \t]*#[ \t]*define[ \t]+([A-Za-z_]\w*)");
    for hit in finditer(&head, clean, 0, clean.len()) {
        let (start, _) = span(&hit, 0);
        let mut end = start;
        while end < clean.len() {
            if clean[end] == '\n' {
                let mut back = end;
                while back > start && (clean[back - 1] == ' ' || clean[back - 1] == '\t' || clean[back - 1] == '\r') {
                    back -= 1;
                }
                if back > start && clean[back - 1] == '\\' {
                    end += 1;
                    continue;
                }
                break;
            }
            end += 1;
        }
        defs.push((st(group(clean, &hit, 1)), start, end));
    }
    let mut texts: Vec<Text> = vec![body.to_vec()];
    let mut chosen: Vec<usize> = vec![];
    for _ in 0..4 {
        let mut grew = false;
        for (k, (name, start, end)) in defs.iter().enumerate() {
            if chosen.contains(&k) {
                continue;
            }
            let word = re(&format!(r"(?<![\w]){name}\b"));
            if texts.iter().any(|t| word.search(t, 0).is_some()) {
                chosen.push(k);
                texts.push(clean[*start..*end].to_vec());
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    chosen.iter().map(|&k| (defs[k].1, defs[k].2)).collect()
}

fn skip_space_back(t: &[char], mut i: usize, lo: usize) -> usize {
    while i > lo && (t[i - 1].is_whitespace() || t[i - 1] == '\\') {
        i -= 1;
    }
    i
}

fn skip_space(t: &[char], mut i: usize, hi: usize) -> usize {
    while i < hi && (t[i].is_whitespace() || t[i] == '\\') {
        i += 1;
    }
    i
}

/// The sites in `clean[lo..hi]`: `(start, end, replacement)` of the term `X << K`.
fn sites_in(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize, Text)> {
    let term = re(r"(\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\)|(?<![\w.>\]])[A-Za-z_]\w*)[ \t]*<<[ \t]*(0[xX][0-9A-Fa-f]+|\d+)(?![\w(])");
    let mut out = vec![];
    for hit in finditer(&term, clean, lo, hi) {
        let (start, end) = span(&hit, 0);
        let operand = st(group(clean, &hit, 1));
        let k = st(group(clean, &hit, 2));
        let k = if let Some(h) = k.strip_prefix("0x").or_else(|| k.strip_prefix("0X")) { u32::from_str_radix(h, 16).ok() } else { k.parse().ok() };
        let Some(k) = k.filter(|k| (1..16).contains(k)) else { continue };
        let inner = operand.trim_start_matches('(').trim_end_matches(')').trim();
        if inner.is_empty() || inner.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        // The parentheses wrapped round exactly the term must be an operand of a binary `+` (a bare `x << k` beside a
        // `+` is not one: `+` binds tighter).
        let before = skip_space_back(clean, start, lo);
        let after = skip_space(clean, end, hi);
        if !(before > lo && clean[before - 1] == '(' && after < hi && clean[after] == ')') {
            continue;
        }
        let (a, b) = (before - 1, after + 1);
        let before = skip_space_back(clean, a, lo);
        let after = skip_space(clean, b, hi);
        let plus_before = before > lo && clean[before - 1] == '+' && !(before > lo + 1 && clean[before - 2] == '+');
        let plus_after = after < hi && clean[after] == '+' && !(after + 1 < hi && (clean[after + 1] == '+' || clean[after + 1] == '='));
        if !(plus_before || plus_after) || source[start..end] != clean[start..end] {
            continue;
        }
        out.push((start, end, cs(&format!("{} * {}", operand, 1u32 << k))));
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if re(r"\bsra\b").search(asm, 0).is_none() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let mut regions = define_spans(&clean, &clean[part.opening..part.end]);
    regions.push((part.opening, part.end));
    regions.sort();
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    for (lo, hi) in regions {
        sites.extend(sites_in(source, &clean, lo, hi));
    }
    sites.sort_by_key(|s| s.0);
    sites.dedup_by_key(|s| s.0);
    sites.truncate(LIMIT);
    let mut out: Vec<(Text, Text)> = sites.iter().map(|s| (cs(FAMILY), edit(source, std::slice::from_ref(s)))).collect();
    if sites.len() > 1 {
        out.push((cs(FAMILY), edit(source, &sites)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shifted_term_multiply.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, c)| st(&c)).collect()
    }

    const ASM: &str = "sll $v0, $t6, 16\nsra $v0, $v0, 8\n";

    #[test]
    fn multiplies_the_shifted_terms_of_a_macro_the_function_expands() {
        let src = "#define PUT(rr, gg, bb, aa) \\\n    p[6] = (gg) + ((rr) << 8); \\\n    p[7] = ((bb) << 8) + (aa);\n\
                   extern short *p;\nvoid f(short r, short g, short b, unsigned char a) {\n    PUT(r, g, b, a)\n}\n";
        let res = children(src, ASM);
        assert_eq!(res.len(), 3, "{res:?}");
        assert!(res[0].contains("p[6] = (gg) + ((rr) * 256);") && res[0].contains("((bb) << 8) + (aa)"), "{}", res[0]);
        assert!(res[1].contains("p[7] = ((bb) * 256) + (aa);"), "{}", res[1]);
        assert!(res[2].contains("((rr) * 256)") && res[2].contains("((bb) * 256)"), "{}", res[2]);
    }

    #[test]
    fn multiplies_a_term_in_the_body() {
        let src = "void f(short r, short g) {\n    p[6] = g + (r << 8);\n    q = r << 3 + 1;\n}\n";
        let res = children(src, ASM);
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(res[0].contains("p[6] = g + (r * 256);"), "{}", res[0]);
    }

    #[test]
    fn leaves_other_shapes() {
        let none = |src: &str, asm: &str| assert!(children(src, asm).is_empty(), "{src}");
        none("void f(short r) {\n    x = r << 8;\n}\n", ASM);
        none("void f(short r) {\n    x = g | (r << 8);\n}\n", ASM);
        none("void f(short r) {\n    x = g + (r << n);\n}\n", ASM);
        none("void f(short r) {\n    x = g + (r << 8);\n}\n", "sll $v0, $v0, 8\n");
        // A define the function never expands is left alone.
        none("#define OTHER(a) ((a) << 8) + 1\nvoid f(short r) {\n    x = r;\n}\n", ASM);
    }
}
