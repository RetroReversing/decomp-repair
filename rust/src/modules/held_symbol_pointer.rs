//! held_symbol_pointer.py: a global whose address the target holds in a saved register, read through a pointer local.
use super::csource::{blank, find, sub};
use super::{cs, rx};

const FAMILY: &str = "held_symbol_pointer";
const LIMIT: usize = 6;
const NOT_TYPES: &[&str] = &["return", "extern", "typedef", "else", "goto", "case", "volatile"];
type S = Vec<char>;

/// `_declaration(clean, symbol)`: `(type, is_array)` of `extern T symbol;` or `extern T symbol[..];`.
fn declaration(clean: &[char], symbol: &[char]) -> Option<(S, bool)> {
    let re = rx(&[&cs(r"\bextern\s+((?:struct\s+|unsigned\s+|signed\s+)?[A-Za-z_]\w*)\s+"), symbol, &cs(r"\s*(\[[^\]\[]*\])?\s*;")], 0);
    let m = re.search(clean, 0)?;
    let ty: S = clean[m[2].unwrap()..m[3].unwrap()].to_vec();
    if NOT_TYPES.iter().any(|t| ty.iter().copied().eq(t.chars())) {
        return None;
    }
    Some((ty, m[4].is_some()))
}

fn rewrite(body: &[char], symbol: &[char], local: &[char], is_array: bool) -> S {
    if is_array {
        let re = rx(&[&cs(r"(?<![\w.>])(?<!&)"), symbol, &cs(r"\b")], 0);
        return sub(&re, body, local);
    }
    let re = rx(&[&cs(r"(?<![\w.>])(?<!&)"), symbol, &cs(r"\s*\.")], 0);
    let mut arrow = local.to_vec();
    arrow.extend(cs("->"));
    let body = sub(&re, body, &arrow);
    let re = rx(&[&cs(r"(?<![&\w])&\s*"), symbol, &cs(r"\b(?!\s*[.\[])")], 0);
    sub(&re, &body, local)
}

fn uses(body: &[char], symbol: &[char], is_array: bool) -> Option<usize> {
    let re = if is_array {
        rx(&[&cs(r"(?<![\w.>])(?<!&)"), symbol, &cs(r"\b")], 0)
    } else {
        rx(&[&cs(r"(?<![\w.>])(?<!&)"), symbol, &cs(r"\s*\.|(?<![&\w])&\s*"), symbol, &cs(r"\b")], 0)
    };
    re.search(body, 0).map(|m| m[0].unwrap())
}

fn build(source: &[char], opening: usize, end: usize, picked: &[&(S, S, bool)]) -> S {
    let mut body = source[opening + 1..end].to_vec();
    let mut decls: S = vec![];
    for (symbol, kind, is_array) in picked {
        let mut local = cs("held_");
        local.extend_from_slice(symbol);
        body = rewrite(&body, symbol, &local, *is_array);
        decls.extend(cs("\n    "));
        decls.extend_from_slice(kind);
        decls.extend(cs(" *"));
        decls.extend_from_slice(&local);
        decls.extend(cs(" = "));
        if !is_array {
            decls.push('&');
        }
        decls.extend_from_slice(symbol);
        decls.push(';');
    }
    let mut out = source[..opening + 1].to_vec();
    out.extend(decls);
    out.extend(body);
    out.extend_from_slice(&source[end..]);
    out
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(S, S)> {
    let span = find(source, name);
    let Some((lo, hi)) = span else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let hi_c = hi.min(clean.len());
    let Some(opening) = (lo..hi_c).find(|&i| clean[i] == '{') else { return vec![] };
    let body: S = clean[opening + 1..hi.max(opening + 1).min(clean.len())].to_vec();
    let held = rx(&[&cs(r"lui\s+\$(s[0-8]),\s*%hi\(([A-Za-z_]\w*)\)[\s\S]{0,200}?addiu\s+\$\1,\s*\$\1,\s*%lo\(\2\)")], 0);
    let stop = rx(&[&cs(r"\bjal")], 0).search(asm, 0).map_or(asm.len(), |m| m[0].unwrap());
    let view = &asm[..stop];
    let mut found: Vec<(usize, S, S, bool)> = vec![];
    let (mut pos, mut adv) = (0, false);
    while let Some(h) = held.search_from(view, pos, adv) {
        adv = h[1] == h[0];
        pos = h[1].unwrap();
        let symbol: S = view[h[4].unwrap()..h[5].unwrap()].to_vec();
        let Some(decl) = declaration(&clean, &symbol) else { continue };
        let mut local = cs("held_");
        local.extend_from_slice(&symbol);
        let has = clean.windows(local.len()).any(|w| w == &local[..]);
        if has || found.iter().any(|i| i.1 == symbol) {
            continue;
        }
        if let Some(first) = uses(&body, &symbol, decl.1) {
            found.push((first, symbol, decl.0, decl.1));
        }
    }
    found.sort();
    let picked: Vec<(S, S, bool)> = found.into_iter().take(LIMIT).map(|i| (i.1, i.2, i.3)).collect();
    let mut out: Vec<(S, S)> = picked.iter().map(|i| (cs(FAMILY), build(source, opening, hi, &[i]))).collect();
    if picked.len() > 1 {
        out.push((cs(FAMILY), build(source, opening, hi, &picked.iter().collect::<Vec<_>>())));
    }
    out.into_iter().filter(|i| i.1 != source).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "held_symbol_pointer.variants" => {
            let asm = a.get(2).map_or(vec![], |x| text(x));
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
