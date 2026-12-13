//! volatile_global_plain_repairs.py: a scalar global the draft declared `volatile` and reached through casts, as the
//! plain global the game had. Texts are `&[char]`, every index a code-point offset.
use super::csource::sub;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::{cs, escape};

const FAMILY: &str = "volatile_global_plain";
const FLIP_FAMILY: &str = "volatile_global_plain_flip";
const LIMIT: usize = 6;
const SPELLING: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|[su](?:8|16|32)|char|short|int|f32|f64|float|double)";

type Text = Vec<char>;

fn flip(s: &str) -> Option<&'static str> {
    Some(match s {
        "u8" => "s8", "s8" => "u8", "u16" => "s16", "s16" => "u16", "u32" => "s32", "s32" => "u32",
        "unsigned char" => "signed char", "signed char" => "unsigned char", "unsigned short" => "short", "short" => "unsigned short",
        "signed short" => "unsigned short", "unsigned int" => "int", "int" => "unsigned int", "signed int" => "unsigned int",
        "char" => "unsigned char",
        _ => return None,
    })
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut result = vec![];
    let decl_re = re_m(&format!(r"^[ \t]*extern\s+(?:volatile\s+({SPELLING})|({SPELLING})\s+volatile)\s+({IDENT})\s*;"));
    let prefix = slice(clean, 0, part.opening);
    for decl in finditer(&decl_re, prefix, 0, prefix.len()) {
        let glob = group(prefix, &decl, 3);
        let g: String = escape(glob).iter().collect();
        let raw: &[char] = if decl[2].is_some() { group(prefix, &decl, 1) } else { group(prefix, &decl, 2) };
        let spelling: String = sub(&re(r"\s+"), raw, &cs(" ")).iter().collect();
        let body = slice(clean, part.opening, part.end);
        if re(&format!(r"\b{g}\b")).search(body, 0).is_none() { continue; }
        let access = re(&format!(r"\*\s*\(\s*\(\s*(?:volatile\s+)?{SPELLING}\s*\*\s*\)\s*\(?\s*&\s*{g}\s*\)?\s*\)"));
        let edits: Vec<(usize, usize, Text)> = access.find_all(body).iter()
            .map(|m| (part.opening + m[0].unwrap(), part.opening + m[1].unwrap(), glob.to_vec())).collect();
        // a remaining `&glob` means the address escapes: leave volatile on
        let rest = sub(&access, body, glob);
        if re(&format!(r"(?&)\s*{g}\b")).search(&rest, 0).is_some() { continue; }
        let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
        let gs: String = glob.iter().collect();
        let mut plain = edits.clone();
        plain.push((ds, de, cs(&format!("extern {spelling} {gs};"))));
        result.push((FAMILY.to_string(), edit(source, &plain)));
        if let Some(f) = flip(&spelling) {
            let mut flipped = edits.clone();
            flipped.push((ds, de, cs(&format!("extern {f} {gs};"))));
            result.push((FLIP_FAMILY.to_string(), edit(source, &flipped)));
        }
        if result.len() >= LIMIT { break; }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_global_plain_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
