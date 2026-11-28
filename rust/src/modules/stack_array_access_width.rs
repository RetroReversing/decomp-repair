//! stack_array_access_width.py: a word or halfword of a local byte array that m2c read as one byte.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, span};
use super::escape;

type Text = Vec<char>;

const FAMILY: &str = "stack_array_access_width";
const LIMIT: usize = 8;

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let used_re = re(r"(?<![\w$.])(lw|lhu|lh|sw|sh)(?![\w.])");
    let used: Vec<Text> = used_re.find_all(asm).iter().map(|m| group(asm, m, 1).to_vec()).collect();
    let has = |m: &str| used.iter().any(|u| u.iter().collect::<String>() == m);
    let array_re = re_m(&format!(r"^[ \t]*(?:u8|s8|char)\s+({IDENT})\s*\[[^\]]*\]\s*;"));
    let before_re = re(r"[\w\])]\s*$");
    let ret_re = re(r"\breturn\s*$");
    let store_re = re(r"\s*=(?!=)");
    let mut out: Vec<(String, Text)> = vec![];
    for array in finditer(&array_re, clean, part.opening, part.end) {
        let array_name: String = escape(group(clean, &array, 1)).iter().collect();
        let pattern = re(&format!(r"(?<![\w\])])(?<!\) )\*\s*\(\s*{array_name}\s*\+"));
        for access in finditer(&pattern, clean, array[1].unwrap(), part.end) {
            let start = span(&access, 0).0;
            let head = &clean[..start];
            if before_re.search(head, 0).is_some() && ret_re.search(head, 0).is_none() {
                continue;
            }
            let opening = start + clean[start..].iter().position(|&c| c == '(').unwrap();
            let Some(end) = close_paren(clean, opening) else { continue };
            let store = store_re.match_at(slice(clean, end, clean.len()), 0).is_some();
            let table: &[(&str, &str)] = if store { &[("sw", "s32"), ("sh", "s16")] } else { &[("lw", "s32"), ("lhu", "u16"), ("lh", "s16")] };
            for (mnemonic, kind) in table {
                if has(mnemonic) {
                    let item = (FAMILY.to_string(), edit(source, &[(start, opening, format!("*({kind} *)").chars().collect())]));
                    out.push(item);
                }
            }
        }
    }
    let mut unique: Vec<(String, Text)> = vec![];
    for item in out {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique.truncate(LIMIT);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_array_access_width.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
