//! stored_address_write.py: a global written right after its address was stored, written through the stored pointer.
use super::cs;
use super::escape;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};

const FAMILY: &str = "stored_address_write";
const LIMIT: usize = 6;
const SCALAR: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+char|s8|u8|s16|u16|s32|u32|f32|f64|char|short|int|float|double)";

/// `_type(source, header, symbol)`.
fn type_(source: &[char], header: &[char], symbol: &[char]) -> Option<Vec<char>> {
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let pattern = re(&format!(r"\bextern\s+(?:volatile\s+)?({SCALAR})\s+{}\s*;", escape(symbol).iter().collect::<String>()));
    let hit = pattern.search(&context, 0)?;
    Some(group(&context, &hit, 1).to_vec())
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let lvalue = format!(r"{IDENT}(?:\s*(?:\.|->)\s*{IDENT}|\s*\[[^\[\]{{}};=]*\])*");
    let pair = re(&format!(r"(?<![\w.>\]])({lvalue})\s*=\s*&\s*(?P<s>{IDENT})\s*;\s*((?P=s))\s*=(?!=)"));
    let mut edits = vec![];
    for hit in finditer(&pair, &part.clean, part.opening + 1, part.end) {
        let (lv, symbol) = (&source[hit[2].unwrap()..hit[3].unwrap()], group(&part.clean, &hit, 2));
        let Some(kind) = type_(source, header, symbol) else { continue };
        if re(&format!(r"\b{}\b", escape(symbol).iter().collect::<String>())).search(lv, 0).is_some() {
            continue;
        }
        let mut replacement = cs("*(");
        replacement.extend(kind);
        replacement.extend(cs(" *) "));
        replacement.extend_from_slice(lv);
        edits.push((hit[6].unwrap(), hit[7].unwrap(), replacement));
    }
    let mut children: Vec<(Vec<char>, Vec<char>)> = edits.iter().take(LIMIT).map(|e| (cs(FAMILY), edit(source, std::slice::from_ref(e)))).collect();
    if edits.len() > 1 {
        children.push((cs(FAMILY), edit(source, &edits)));
    }
    children
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_address_write.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
