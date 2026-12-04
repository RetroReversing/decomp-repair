//! shared_float_store_branch.py: a shared byte-zero store for positive and negative float threshold branches.
//! Complete for every argument.
use super::csource::find;
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "shared_float_store_branch";

fn pattern() -> crate::pyre::Regex {
    let field = r"M2C_FIELD\(\s*[A-Za-z_]\w*\s*,\s*f32\s*\*\s*,\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\)";
    let store = r"M2C_FIELD\(\s*[A-Za-z_]\w*\s*,\s*u8\s*\*\s*,\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*=\s*0[Uu]?\s*;";
    // groups: 1 field, 2 inner, 3 threshold, 4 store
    re(&format!(
        r"if\s*\(\s*({field})\s*>\s*0\.0[fF]\s*\)\s*\{{\s*(if\s*\(\s*!\s*\(\s*\1\s*<\s*(\d+\.\d*[fF])\s*\)\s*\)\s*\{{\s*\}}\s*else\s*\{{\s*({store})\s*\}})\s*\}}\s*else\s+if\s*\(\s*-\s*\1\s*<\s*\3\s*\)\s*\{{\s*\4\s*\}}"
    ))
}

fn macro_re() -> crate::pyre::Regex {
    re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)[ \t]*$")
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if re(r"\bbc1tl\b[^\n]*\n[^\n]*\bsb\s+\$zero\s*,").search(asm, 0).is_none() { return vec![]; }
    let (Some(part), Some(sp)) = (view(source, name), find(source, name)) else { return vec![] };
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let clean = &part.clean;
    if macro_re().search(&macros, 0).is_none()
        || re(r"\b(?:volatile|asm|__asm__)\b").search(slice(clean, sp.0, part.end), 0).is_some() { return vec![]; }
    let mut out = vec![];
    for hit in finditer(&pattern(), clean, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if re(r"/[*/]|#").search(slice(source, hs, he), 0).is_some() { continue; }
        let mut label = cs("decomp_float_store");
        loop {
            let l: String = label.iter().collect();
            if re(&format!(r"\b{l}\b")).search(slice(clean, sp.0, part.end), 0).is_none() { break; }
            label.push('_');
        }
        let g = |k: usize| &clean[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()];
        let label_s: String = label.iter().collect();
        let inner = cs(&format!("if ({} < {}) goto {label_s};", g(1).iter().collect::<String>(), g(3).iter().collect::<String>()));
        let store_at = hit[9].unwrap();
        let store = g(4);
        // clean.find(store, store_at, hit.end())
        let hay = slice(clean, store_at, he);
        let Some(rel) = (0..hay.len().saturating_sub(store.len()) + 1).find(|&i| hay.len() >= store.len() && &hay[i..i + store.len()] == store) else { continue };
        let second = store_at + rel;
        let mut text = source[..hit[4].unwrap()].to_vec();
        text.extend_from_slice(&inner);
        text.extend_from_slice(&source[hit[5].unwrap()..second]);
        text.extend_from_slice(&cs(&format!("{label_s}: ")));
        text.extend_from_slice(&source[second..]);
        out.push((cs(FAMILY), text));
    }
    out.truncate(8);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_float_store_branch.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
