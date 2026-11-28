//! float_square_load_inline.py: inline two adjacent float field snapshots used only to square and add them.
use super::csource::find;
use super::fmt::*;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "float_square_load_inline";
const LIMIT: usize = 8;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(String, Text)> {
    if re(r"\blwc1\b").search(asm, 0).is_none() || re(r"\bmul\.s\b").search(asm, 0).is_none() {
        return vec![];
    }
    let part = view(source, name);
    let span = find(source, name);
    let (Some(part), Some(span)) = (part, span) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&part.clean, span.0, part.end), 0).is_some() {
        return vec![];
    }
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let macro_re = re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)[ \t]*$");
    if re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b").find_all(&macros).len() != 1
        || macro_re.search(&macros, 0).is_none()
        || re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;").search(&macros, 0).is_some()
        || re_m(r"^\s*#\s*(?:define|undef)\s+f32\b").search(&macros, 0).is_some()
    {
        return vec![];
    }
    let pair = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*(M2C_FIELD\(\s*({IDENT})\s*,\s*f32\s*\*\s*,\s*{NUMBER}\s*\))\s*;\s*({IDENT})\s*=\s*(M2C_FIELD\(\s*\3\s*,\s*f32\s*\*\s*,\s*{NUMBER}\s*\))\s*;\s*({IDENT})\s*=\s*\(\s*\1\s*\*\s*\1\s*\)\s*\+\s*\(\s*\4\s*\*\s*\4\s*\)\s*;"
    ));
    let mut out: Vec<(String, Text)> = vec![];
    let mut edits: Vec<Edit> = vec![];
    let comment = re(r"/[*/]|#");
    for hit in finditer(&pair, &part.clean, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let (x, y) = (group(&part.clean, &hit, 1), group(&part.clean, &hit, 4));
        if x == y || comment.search(slice(source, hs, he), 0).is_some() {
            continue;
        }
        let mut decls: Vec<Edit> = vec![];
        for local in [x, y] {
            let e = esc(local);
            let region = slice(&part.clean, part.opening, part.end);
            let decl = re_m(&format!(r"^[ \t]*f32\s+{e}\s*;[ \t]*\n")).find_all(region);
            if decl.len() != 1
                || re(&format!(r"\b{e}\b")).find_all(part.body()).len() != 4
                || re_m(&format!(r"^\s*#\s*define[^\n]*\b{e}\b")).search(&macros, 0).is_some()
            {
                break;
            }
            decls.push((part.opening + decl[0][0].unwrap(), part.opening + decl[0][1].unwrap(), vec![]));
        }
        if decls.len() != 2 {
            continue;
        }
        let a = slice(source, hit[4].unwrap(), hit[5].unwrap());
        let b = slice(source, hit[10].unwrap(), hit[11].unwrap());
        let seg = slice(source, hs, he);
        let indent: Text = seg.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut rep = indent;
        for p in [group(&part.clean, &hit, 6), &cs(" = ("), a, &cs(" * "), a, &cs(") + ("), b, &cs(" * "), b, &cs(");")] {
            rep.extend_from_slice(p);
        }
        let mut grp = decls;
        grp.push((hs, he, rep));
        edits.extend(grp.clone());
        out.push((FAMILY.to_string(), edit(source, &grp)));
        if out.len() >= LIMIT {
            break;
        }
    }
    if out.len() > 1 {
        out.push((FAMILY.to_string(), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "float_square_load_inline.variants" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
