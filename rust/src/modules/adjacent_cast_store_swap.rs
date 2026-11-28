//! adjacent_cast_store_swap.py: two neighbouring stores through casts of one base, swapped.
//! `None` (`ni`): a literal Python's `int(x, 0)` rejects (decimal with leading zeros) or beyond 128 bits.
use super::csource::strip;
use super::default_alias_label_reset::int0;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, py_int, re, re_m, slice};
use super::wave3_m_util::{fullmatch, grp, span, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "adjacent_cast_store_swap";
const LIMIT: usize = 12;

fn size_of(t: &str) -> Option<i128> {
    Some(match t {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 1,
        "s16" | "u16" | "short" | "unsigned short" => 2,
        "s32" | "u32" | "int" | "unsigned int" | "unsigned" | "f32" | "float" | "void *" => 4,
        _ => return None,
    })
}

fn member_size(t: &str) -> Option<i128> {
    Some(match t { "s16" | "u16" => 2, "s32" | "u32" | "f32" | "int" | "unsigned" | "void_p" => 4, _ => return None })
}

/// `_address(text)`: (base, offset); `Err`: Python raises.
fn address(text: &[char]) -> Result<Option<(Text, i128)>, ()> {
    let t = strip(text);
    if let Some(m) = fullmatch(&[&cs(r"\b(inline_fn\d*)\s*\(\s*\(\s*char\s*\*\s*\)\s*([A-Za-z_]\w*)\s*,\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)")], 0, t) {
        return Ok(Some((grp(t, &m, 2).unwrap().to_vec(), int0(grp(t, &m, 3).unwrap()).ok_or(())?)));
    }
    if let Some(m) = fullmatch(&[&cs(r"\(*\s*\(*\s*\(\s*char\s*\*\s*\)\s*([A-Za-z_]\w*)\s*\)*\s*(\+|- *\(-)\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)*\)*")], 0, t) {
        return Ok(Some((grp(t, &m, 1).unwrap().to_vec(), int0(grp(t, &m, 3).unwrap()).ok_or(())?)));
    }
    Ok(None)
}

/// `(start, end, size, base, offset, value)`.
type Store = (usize, usize, i128, Text, i128, Text);

fn statements(part: &View) -> Option<Vec<Store>> {
    let clean = &part.clean;
    let mut found: Vec<Store> = vec![];
    let store = re_m(r"^([ \t]*)\*\s*\(\s*\(\s*([A-Za-z_][\w ]*?(?: \*)?)\s*\*\s*\)\s*");
    let left_re = re(r"[^;{}=]*?\)\s*=(?!=)");
    let tail = re(r"\)\s*=\s*$");
    for hit in finditer(&store, clean, part.opening, part.end) {
        let (hs, he) = span(&hit, 0);
        let ty: Text = { let mut o = vec![]; for w in grp(clean, &hit, 2).unwrap().split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) { if !o.is_empty() { o.push(' '); } o.extend_from_slice(w); } o };
        let size = size_of(&ty.iter().collect::<String>());
        let left = left_re.match_at(clean, he);
        let (Some(size), Some(left)) = (size, left) else { continue };
        let le = left[1].unwrap();
        let Some(semicolon) = clean[le.min(clean.len())..].iter().position(|&c| c == ';').map(|p| p + le) else { continue };
        let operand = sub(&tail, &[], slice(clean, he, le), 0);
        let Some((base, off)) = address(&operand).ok()?  else { continue };
        found.push((hs, semicolon + 1, size, base, off, slice(clean, le, semicolon).to_vec()));
    }
    let member = re_m(r"^([ \t]*)\(\(__repair_rec_(\d+)_(\w+?)\s*\*\)\s*([A-Za-z_]\w*)\)->f\s*=(?!=)");
    for hit in finditer(&member, clean, part.opening, part.end) {
        let (hs, he) = span(&hit, 0);
        let ty: String = grp(clean, &hit, 3).unwrap().iter().collect();
        let semicolon = clean[he.min(clean.len())..].iter().position(|&c| c == ';').map(|p| p + he);
        if let (Some(size), Some(semi)) = (member_size(&ty), semicolon) {
            found.push((hs, semi + 1, size, grp(clean, &hit, 4).unwrap().to_vec(), py_int(grp(clean, &hit, 2).unwrap(), 10)?, slice(clean, he, semi).to_vec()));
        }
    }
    found.sort();
    Some(found)
}

fn unsafe_(store: &Store, other: &Store) -> Option<bool> {
    let cast = re(r"\(\s*(?:s8|u8|s16|u16|s32|u32|f32|int|char|short|unsigned|signed|float|void)[\w *]*\)");
    let value = sub(&cast, &[], &store.5, 0);
    let inl = re(r"\binline_fn\d*\s*\(");
    if re(r"\w\s*\(").search(&sub(&inl, &['('], &value, 0), 0).is_some() { return Some(true); }
    let word = re(&format!(r"\b{}\b", escape(&other.3).iter().collect::<String>()));
    if word.search(&store.5, 0).is_none() { return Some(false); }
    let off = re(r"\b(0[xX][0-9a-fA-F]+|\d+)\b");
    for m in finditer(&off, &store.5, 0, store.5.len()) {
        let v = int0(grp(&store.5, &m, 1).unwrap())?;
        if other.4 <= v && v < other.4 + other.2 { return Some(true); }
    }
    Some(false)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let stores = statements(&part)?;
    let mut out: Vec<(Text, Text)> = vec![];
    for w in stores.windows(2) {
        let (first, second) = (&w[0], &w[1]);
        if !strip(slice(&part.clean, first.1, second.0)).is_empty() || first.3 != second.3 { continue; }
        if first.4 < second.4 + second.2 && second.4 < first.4 + first.2 { continue; }
        if unsafe_(first, second)? || unsafe_(second, first)? { continue; }
        let a = slice(source, first.0, first.1);
        let b = slice(source, second.0, second.1);
        let gap = slice(source, first.1, second.0);
        let mut text: Text = b.to_vec();
        text.extend_from_slice(gap);
        text.extend_from_slice(a);
        out.push((cs(FAMILY), edit(source, &[(first.0, second.1, text)])));
        if out.len() >= LIMIT { break; }
    }
    let mut dedup: Vec<(Text, Text)> = vec![];
    for x in out { if !dedup.contains(&x) { dedup.push(x); } }
    Some(dedup)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "adjacent_cast_store_swap.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
