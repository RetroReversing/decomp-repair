//! Rust-only repair: a word read through a scaled byte offset, `*(T *)((char *)B + (IDX) * S + K)` with `S` the size
//! of `T`'s element and `K` a multiple of it, written as the subscript it was, `((T *)B)[IDX + K / S]`, together with
//! the orders of the index's two terms (`a * 10 + b`, `b + a * 10`, `(u32)b + a * 10`, `10 * a + b`).
//!
//! ```text
//! #define CELL(p) (*(void **)((char *)G + (p->y * 10 + p->x) * 4 + 4))
//!                                         ->
//! #define CELL(p) (((void **)G)[((u32)p->x + p->y * 10) + 1])
//! ```
//!
//! Why (N64 IDO 5.3 `-O1 -mips1 -G 0`, a 224-instruction puzzle-board neighbour check that reads a cell pointer from
//! a board global twice): IDO's ugen emits the operands of an address sum in the order the source's tree has them,
//! and IDO hands out temporaries in rotation, so the order of the index's terms and whether the base or the scaled
//! index comes first in the final `addu` rename every later temporary. m2c's byte-offset form puts the index first
//! (`addu $t6, $t4, $t5`), the subscript form puts the base first (`addu $t6, $t5, $t4`), and only the index with the
//! unscaled term first (or the constant first in the product) gave the target's `lb`/`sll`/`addu` registers. Measured
//! on that function: the byte form with the reordered index 164 -> 74, the subscript with m2c's index order 164 ->
//! 134, the subscript with the reordered index 164 -> 9 (and 0 with the frame-home fix of
//! `ido_frame_local_interleave`). The matched callee that reads the same board wrote `(unsigned long) x + y * 10`.
//! Each half alone is a much smaller step, so the combinations are offered as single children.
//!
//! Children per site: {byte form, subscript} x {index as written, swapped, unscaled term first as `(u32)`, constant
//! first in the product}, without the unchanged one; with several sites, each variant applied at every site too.
//! Hypothesis (IDO is proprietary): GCC folds the address the same way for each spelling; the judge decides.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "scaled_byte_offset_subscript";
const LIMIT: usize = 32;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 161,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// One matched read: the span of `*(T *)(...)` and its parts.
#[derive(Clone, Debug)]
struct Site {
    start: usize,
    end: usize,
    /// The cast's pointer type as written, `void **`.
    ptr_type: String,
    base: String,
    index: String,
    scale: i64,
    addend: i64,
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// Index of the `)` matching the `(` at `open`.
fn close_of(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in t.iter().enumerate().skip(open) {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// `text` split at every top-level `sep` (outside parentheses and brackets).
fn split_top(text: &str, sep: char) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if c == sep && depth == 0 {
            parts.push(String::new());
        } else {
            parts.last_mut().unwrap().push(c);
        }
    }
    parts.into_iter().map(|p| p.trim().to_string()).collect()
}

/// True when `text` has a top-level operator that binds looser than `+` or is `-`: then splitting at `+` is wrong.
fn has_loose_operator(text: &str) -> bool {
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '-' | '<' | '>' | '&' | '|' | '^' | '?' | '=' | ',' | ':' | '/' | '%' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

fn literal(text: &str) -> Option<i64> {
    let t = text.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) if !hex.is_empty() => i64::from_str_radix(hex, 16).ok(),
        _ if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) => t.parse().ok(),
        _ => None,
    }
}

/// `(e)` with its outer parentheses, when they enclose the whole text, removed.
fn unwrap(text: &str) -> &str {
    let t = text.trim();
    let chars: Vec<char> = t.chars().collect();
    if chars.first() == Some(&'(') && close_of(&chars, 0) == Some(chars.len() - 1) {
        return unwrap(&t[1..t.len() - 1]);
    }
    t
}

fn is_primary(text: &str) -> bool {
    let t = text.trim();
    let chars: Vec<char> = t.chars().collect();
    (chars.first() == Some(&'(') && close_of(&chars, 0) == Some(chars.len() - 1))
        || (!t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || c == '_'))
}

fn wrap(text: &str) -> String {
    if is_primary(text) { text.trim().to_string() } else { format!("({})", text.trim()) }
}

/// The element size of a pointer type written `T *`, when known.
fn element_size(ptr_type: &str) -> Option<i64> {
    let t = ptr_type.trim();
    let elem = t.strip_suffix('*')?.trim();
    if elem.ends_with('*') {
        return Some(4);
    }
    let words: Vec<&str> =
        elem.split_whitespace().filter(|w| !matches!(*w, "const" | "volatile" | "signed")).collect();
    match words.as_slice() {
        ["s32"] | ["u32"] | ["f32"] | ["int"] | ["float"] | ["long"] | ["unsigned"] | ["unsigned", "int"]
        | ["unsigned", "long"] => Some(4),
        ["s16"] | ["u16"] | ["short"] | ["unsigned", "short"] => Some(2),
        _ => None,
    }
}

fn is_char_pointer(cast: &str) -> bool {
    let words: Vec<String> = cast.replace('*', " * ").split_whitespace().map(|w| w.to_string()).collect();
    let words: Vec<&str> = words.iter().map(|w| w.as_str()).collect();
    matches!(words.as_slice(), ["char", "*"] | ["u8", "*"] | ["s8", "*"] | ["unsigned", "char", "*"] | ["signed", "char", "*"])
}

/// A scaled term `E * N` or `N * E`: (E, N, N as written).
fn scaled_term(term: &str) -> Option<(String, i64, String)> {
    let parts = split_top(term, '*');
    if parts.len() != 2 || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    if let Some(n) = literal(&parts[1]) {
        if literal(&parts[0]).is_none() {
            return Some((parts[0].clone(), n, parts[1].clone()));
        }
    }
    if let Some(n) = literal(&parts[0]) {
        return Some((parts[1].clone(), n, parts[0].clone()));
    }
    None
}

fn sites(t: &[char]) -> Vec<Site> {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i] != '*' {
            i += 1;
            continue;
        }
        let found = (|| {
            let cast_open = skip_ws(t, i + 1);
            if t.get(cast_open) != Some(&'(') {
                return None;
            }
            let cast_close = close_of(t, cast_open)?;
            let ptr_type: String = t[cast_open + 1..cast_close].iter().collect();
            if !ptr_type.trim().ends_with('*') || ptr_type.contains('(') {
                return None;
            }
            let scale_wanted = element_size(&ptr_type)?;
            let outer = skip_ws(t, cast_close + 1);
            if t.get(outer) != Some(&'(') {
                return None;
            }
            let outer_close = close_of(t, outer)?;
            let inner = skip_ws(t, outer + 1);
            if t.get(inner) != Some(&'(') {
                return None;
            }
            let inner_close = close_of(t, inner)?;
            let byte_cast: String = t[inner + 1..inner_close].iter().collect();
            if !is_char_pointer(&byte_cast) {
                return None;
            }
            let rest: String = t[inner_close + 1..outer_close].iter().collect();
            if has_loose_operator(&rest) {
                return None;
            }
            let terms = split_top(&rest, '+');
            if terms.len() < 2 || terms.len() > 3 || terms.iter().any(|x| x.is_empty()) {
                return None;
            }
            let base = terms[0].clone();
            if !is_primary(&base) {
                return None;
            }
            let mut scaled = None;
            let mut addend = 0i64;
            for term in &terms[1..] {
                if let Some(k) = literal(term) {
                    addend += k;
                } else if scaled.is_none() {
                    scaled = Some(scaled_term(term)?);
                } else {
                    return None;
                }
            }
            let (index, scale, _) = scaled?;
            if scale != scale_wanted || addend % scale != 0 {
                return None;
            }
            Some(Site { start: i, end: outer_close + 1, ptr_type: ptr_type.trim().to_string(), base, index, scale, addend })
        })();
        match found {
            Some(site) => {
                i = site.end;
                out.push(site);
            }
            None => i += 1,
        }
    }
    out
}

/// The index spellings: as written first, then the reorders of a two-term sum with one scaled term.
fn index_forms(index: &str) -> Vec<String> {
    let inner = unwrap(index).to_string();
    let mut forms = vec![inner.clone()];
    if has_loose_operator(&inner) {
        return forms;
    }
    let terms = split_top(&inner, '+');
    if terms.len() != 2 || terms.iter().any(|t| t.is_empty()) {
        return forms;
    }
    let (a, b) = (unwrap(&terms[0]).to_string(), unwrap(&terms[1]).to_string());
    let (scaled, plain, scaled_text, scaled_first) = match (scaled_term(&a), scaled_term(&b)) {
        (Some(s), None) => (s, b.clone(), a.clone(), true),
        (None, Some(s)) => (s, a.clone(), b.clone(), false),
        _ => return forms,
    };
    // The product with its factors exchanged (`y * 10` <-> `10 * y`).
    let flipped = if literal(&split_top(&scaled_text, '*')[0]).is_some() {
        format!("{} * {}", wrap(&scaled.0), scaled.2)
    } else {
        format!("{} * {}", scaled.2, wrap(&scaled.0))
    };
    forms.push(format!("{} + {}", terms[1], terms[0]));
    let plain_cast = if plain.starts_with("(u32)") { plain.clone() } else { format!("(u32){}", wrap(&plain)) };
    forms.push(format!("{} + {}", plain_cast, scaled_text));
    if scaled_first {
        forms.push(format!("{} + {}", flipped, plain));
    } else {
        forms.push(format!("{} + {}", plain, flipped));
    }
    forms.dedup();
    forms
}

fn render(site: &Site, index: &str, subscript: bool) -> String {
    if subscript {
        let k = site.addend / site.scale;
        let idx = if k == 0 { index.to_string() } else { format!("({}) + {}", index, k) };
        format!("(({}){})[{}]", site.ptr_type, site.base, idx)
    } else {
        let tail = if site.addend == 0 { String::new() } else { format!(" + {}", site.addend) };
        format!("*({})((char *){} + ({}) * {}{})", site.ptr_type, site.base, index, site.scale, tail)
    }
}

fn apply(source: &[char], edits: &[(usize, usize, String)]) -> Vec<char> {
    let mut out = source.to_vec();
    for (s, e, text) in edits.iter().rev() {
        out.splice(*s..*e, text.chars());
    }
    out
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let found = sites(source);
    if found.is_empty() {
        return vec![];
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |child: Vec<char>, out: &mut Vec<(Vec<char>, Vec<char>)>| {
        if child != source && out.len() < LIMIT && !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY), child));
        }
    };
    let forms: Vec<Vec<String>> = found.iter().map(|s| index_forms(&s.index)).collect();
    let widest = forms.iter().map(|f| f.len()).max().unwrap_or(0);
    // Subscript children first (the larger step), each index form; then the byte form with the reordered indices.
    for subscript in [true, false] {
        for k in 0..widest {
            if !subscript && k == 0 {
                continue;
            }
            if found.len() > 1 {
                let edits: Vec<(usize, usize, String)> = found
                    .iter()
                    .zip(&forms)
                    .map(|(s, f)| (s.start, s.end, render(s, f.get(k).unwrap_or(&f[0]), subscript)))
                    .collect();
                push(apply(source, &edits), &mut out);
            }
            for (s, f) in found.iter().zip(&forms) {
                if let Some(form) = f.get(k) {
                    push(apply(source, &[(s.start, s.end, render(s, form, subscript))]), &mut out);
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function] = args else { return None };
    if name != "scaled_byte_offset_subscript.variants" {
        return None;
    }
    Some(list(&variants(&text(source), &text(function)), |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: &str = "extern s32 G;\n#define CELL(p) (*(void **)((char *)G + (((*(s8 *)((char *)(p) + 0x16)) * 10) + *(s8 *)((char *)(p) + 0x15)) * 4 + 4))\ns32 f(void *a) {\n    return *(u8 *)CELL(a);\n}\n";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn offers_the_subscript_with_the_unscaled_term_first() {
        let out = children(CELL);
        let want = "#define CELL(p) (((void **)G)[((u32)(*(s8 *)((char *)(p) + 0x15)) + (*(s8 *)((char *)(p) + 0x16)) * 10) + 1])";
        assert!(out.iter().any(|c| c.contains(want)), "{out:#?}");
    }

    #[test]
    fn offers_each_half_alone_too() {
        let out = children(CELL);
        // The subscript with the index as written, and the byte form with the index reordered.
        assert!(out.iter().any(|c| c.contains("(((void **)G)[(((*(s8 *)((char *)(p) + 0x16)) * 10) + *(s8 *)((char *)(p) + 0x15)) + 1])")), "{out:#?}");
        assert!(out.iter().any(|c| c.contains("*(void **)((char *)G + ((u32)")), "{out:#?}");
        // The constant first in the product.
        assert!(out.iter().any(|c| c.contains("10 * (*(s8 *)((char *)(p) + 0x16))")), "{out:#?}");
        assert!(out.len() <= LIMIT);
    }

    #[test]
    fn plain_scaled_read_without_an_addend() {
        let out = children("s32 f(s32 i) {\n    return *(s32 *)((u8 *)T + i * 4);\n}\n");
        assert_eq!(out, vec!["s32 f(s32 i) {\n    return ((s32 *)T)[i];\n}\n".to_string()]);
    }

    #[test]
    fn leaves_mismatched_scales_and_loose_operators_alone() {
        assert!(children("s32 f(s32 i) {\n    return *(s32 *)((u8 *)T + i * 2);\n}\n").is_empty());
        assert!(children("s32 f(s32 i) {\n    return *(s32 *)((u8 *)T + i * 4 + 2);\n}\n").is_empty());
        assert!(children("s32 f(s32 i) {\n    return *(s32 *)((u8 *)T + i * 4 - 4);\n}\n").is_empty());
        assert!(children("s32 f(s32 i) {\n    return *(u8 *)((u8 *)T + i);\n}\n").is_empty());
    }

    #[test]
    fn dispatch_decodes_its_arguments() {
        // fmt.rs reads a bare dotted-hex string as text and writes the children hex-encoded.
        let hex = |t: &str| super::super::fmt::s(&cs(t))[2..].to_string();
        let answer = dispatch("scaled_byte_offset_subscript.variants", &[&hex(CELL), &hex("f")]).unwrap();
        assert!(answer.starts_with("[(") && answer.contains(&hex("scaled_byte_offset_subscript")), "{answer}");
        assert!(dispatch("scaled_byte_offset_subscript.variants", &["u:x"]).is_none());
    }
}
