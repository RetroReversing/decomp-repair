//! field_struct_view_repairs.py: m2c's `M2C_FIELD` fields read as members of a one-member struct.
//! `variants(source, name)`, `printed_variants(source, name)`, `site_variants(source, name, limit=24)`
//! (a negative `limit` slices from the end in Python: answered `ni`).
use super::csource::find;
use super::integer_repair_support::view;
use super::pattern_repairs::{find_text, finditer, group, re, span};
use super::{cs, rx};
use crate::pyre::Regex;
use crate::scan::py_isalnum;

type Text = Vec<char>;
const FAMILY: &str = "field_struct_view";
const SITE_FAMILY: &str = "field_pointer_site";
const PRINTED_FAMILY: &str = "field_struct_view_printed";
const SITE_LIMIT: usize = 24;

const POINTER_FORM: &str = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
const POINTER_SITE: &str = "#define M2C_FIELD_PTR(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
const MEMBER_FORM: &str = "#define M2C_FIELD(expr, type_ptr, offset) (((struct { __typeof__(*(type_ptr)0) v; } *)((s8 *)(expr) + (offset)))->v)";

const KIND: &str = r"(s8|u8|s16|u16|s32|u32|f32|void ?\*|[A-Za-z_]\w*(?: ?\*)?)";
const OFFSET: &str = r"(?:0x[0-9A-Fa-f]+|\d+|[A-Za-z_]\w*)";

fn printed_rx() -> Regex {
    re(&format!(
        r"\*\(\({KIND} ?\*\) (\(\(\((?:char|u8|s8) \*\) \(?&?([A-Za-z_]\w*)\)?\) \+ {OFFSET}\)|\(\(&([A-Za-z_]\w*)\) \+ {OFFSET}\))\)"
    ))
}

fn compact_rx() -> Regex {
    re(&format!(r"\*\({KIND} ?\*\) ?(\(\((?:char|u8|s8) ?\*\) ?\(?&?([A-Za-z_]\w*)\)?() ?\+ ?{OFFSET}\))"))
}

fn replace_first(source: &[char], old: &str, new: &str) -> Text {
    let old = cs(old);
    match find_text(source, &old, 0) {
        Some(i) => [&source[..i], &cs(new)[..], &source[i + old.len()..]].concat(),
        None => source.to_vec(),
    }
}

fn has(source: &[char], needle: &str) -> bool {
    find_text(source, &cs(needle), 0).is_some()
}

/// `re.match(r'\s*(?:[-+*/|&^]|<<|>>)?=(?!=)', clean[at:at+6])`.
fn stores(clean: &[char], at: usize) -> bool {
    let end = (at + 6).min(clean.len());
    let at = at.min(end);
    re(r"\s*(?:[-+*/|&^]|<<|>>)?=(?!=)").match_at(&clean[at..end], 0).is_some()
}

type Site = Vec<Option<usize>>;

fn printed_sites(clean: &[char], opening: usize, end: usize) -> Vec<Site> {
    let mut sites = finditer(&printed_rx(), clean, opening, end);
    sites.extend(finditer(&compact_rx(), clean, opening, end));
    sites.sort_by_key(|s| (s[0].unwrap(), std::cmp::Reverse(s[1].unwrap())));
    let mut result: Vec<Site> = vec![];
    for site in sites {
        if result.last().map_or(true, |l| site[0].unwrap() >= l[1].unwrap()) {
            result.push(site);
        }
    }
    result
}

fn base_of(clean: &[char], s: &Site) -> Text {
    let g3 = group_or_none(clean, s, 3);
    match g3 {
        Some(t) if !t.is_empty() => t,
        _ => group_or_none(clean, s, 4).unwrap_or_default(),
    }
}

fn group_or_none(clean: &[char], s: &Site, k: usize) -> Option<Text> {
    match (s.get(2 * k).copied().flatten(), s.get(2 * k + 1).copied().flatten()) {
        (Some(a), Some(b)) => Some(clean[a..b].to_vec()),
        _ => None,
    }
}

pub fn printed_variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if has(source, POINTER_FORM) || has(source, MEMBER_FORM) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let sites = printed_sites(clean, part.opening, part.end);
    if sites.is_empty() {
        return vec![];
    }
    let is_store = |s: &Site| stores(clean, s[1].unwrap());
    let build = |chosen: &[&Site]| -> Text {
        let mut types: Vec<(Text, Text)> = vec![];
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for site in chosen {
            let kind = group(clean, site, 1).to_vec();
            let mapped: Text = kind.iter().map(|&c| if py_isalnum(c) || c == '_' { c } else { '_' }).collect();
            let trimmed: Text = {
                let mut s = &mapped[..];
                while s.first() == Some(&'_') { s = &s[1..]; }
                while s.last() == Some(&'_') { s = &s[..s.len() - 1]; }
                s.to_vec()
            };
            let label = [cs("Field_"), trimmed].concat();
            match types.iter_mut().find(|(l, _)| *l == label) {
                Some(slot) => slot.1 = kind.clone(),
                None => types.push((label.clone(), kind.clone())),
            }
            let t = [cs("((("), label.clone(), cs(" *) "), group(clean, site, 2).to_vec(), cs(")->v)")].concat();
            let (a, b) = span(site, 0);
            edits.push((a, b, t));
        }
        types.sort();
        let mut header: Text = vec![];
        for (label, kind) in &types {
            header.extend(cs("typedef struct { "));
            header.extend_from_slice(kind);
            header.extend(cs(" v; } "));
            header.extend_from_slice(label);
            header.extend(cs(";\n"));
        }
        let definition = find(source, name).unwrap().0;
        let mut src = source.to_vec();
        edits.sort();
        for (a, b, t) in edits.iter().rev() {
            src = [&src[..*a], &t[..], &src[*b..]].concat();
        }
        [&src[..definition], &header[..], &src[definition..]].concat()
    };
    let mut groups: Vec<Vec<&Site>> = vec![sites.iter().collect(), sites.iter().filter(|s| is_store(s)).collect(), sites.iter().filter(|s| !is_store(s)).collect()];
    let mut bases: Vec<Text> = vec![];
    for s in &sites {
        let b = base_of(clean, s);
        if !bases.contains(&b) {
            bases.push(b);
        }
    }
    for b in bases.iter().take(6) {
        groups.push(sites.iter().filter(|s| base_of(clean, s) == *b).collect());
    }
    let mut seen: Vec<Vec<usize>> = vec![];
    let mut result = vec![];
    for g in groups {
        let key: Vec<usize> = g.iter().map(|s| s[0].unwrap()).collect();
        if !g.is_empty() && !seen.contains(&key) {
            seen.push(key);
            result.push((cs(PRINTED_FAMILY), build(&g)));
        }
    }
    result
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if !has(source, POINTER_FORM) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\bM2C_FIELD\s*\(").search(&part.clean[part.opening..part.end], 0).is_none() {
        return vec![];
    }
    let every = replace_first(source, POINTER_FORM, MEMBER_FORM);
    let mut out = vec![(cs(FAMILY), every.clone())];
    out.extend(with_member_global(&every, name).into_iter().map(|t| (cs(FAMILY), t)));
    out
}

/// The every-field child with one stored global scalar as a record member too: each alone can be flat or worse, since
/// the two decide together which global store the compiler sinks among the member stores.
fn with_member_global(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let declaration = re(r"\bextern\s+([su](?:8|16|32)|f32)\s+([A-Za-z_]\w*)\s*;");
    let mut out = vec![];
    for m in finditer(&declaration, &part.clean, 0, part.opening) {
        let (ty, symbol) = (group(&part.clean, &m, 1), group(&part.clean, &m, 2));
        let symbol_text: String = symbol.iter().collect();
        let word = re(&format!(r"(?<![\w.>])\b{symbol_text}\b"));
        let uses = finditer(&word, &part.clean, part.opening, part.end);
        let plain_store = re(&format!(r"(?<![\w.>])\b{symbol_text}\b\s*=(?!=)"));
        if uses.is_empty() || plain_store.search(&part.clean[part.opening..part.end], 0).is_none() {
            continue;
        }
        let mut child = source[..m[0].unwrap()].to_vec();
        child.extend(cs(&format!("extern struct {{ {} f; }} {symbol_text};", ty.iter().collect::<String>())));
        let mut at = m[1].unwrap();
        for u in &uses {
            child.extend_from_slice(&source[at..u[1].unwrap()]);
            child.extend(cs(".f"));
            at = u[1].unwrap();
        }
        child.extend_from_slice(&source[at..]);
        out.push(child);
        if out.len() >= 4 {
            break;
        }
    }
    out
}

pub fn site_variants(source: &[char], name: &[char], limit: usize) -> Vec<(Text, Text)> {
    if !has(source, MEMBER_FORM) {
        return vec![];
    }
    let mut source = source.to_vec();
    if !has(&source, POINTER_SITE) {
        source = replace_first(&source, MEMBER_FORM, &format!("{MEMBER_FORM}\n{POINTER_SITE}"));
    }
    let Some(part) = view(&source, name) else { return vec![] };
    let clean = &part.clean;
    let text = &clean[part.opening..part.end];
    let sites: Vec<usize> = re(r"\bM2C_FIELD\s*\(").find_all(text).iter().map(|m| part.opening + m[0].unwrap()).collect();
    let store = |position: usize| -> bool {
        let (mut depth, mut index) = (0i64, position + "M2C_FIELD".len());
        while index < clean.len() {
            depth += (clean[index] == '(') as i64;
            depth -= (clean[index] == ')') as i64;
            index += 1;
            if depth == 0 {
                break;
            }
        }
        stores(clean, index)
    };
    let flags: Vec<bool> = sites.iter().map(|&p| store(p)).collect();
    let mut ordered: Vec<usize> = vec![];
    ordered.extend(sites.iter().zip(&flags).filter(|(_, f)| **f).map(|(s, _)| *s));
    ordered.extend(sites.iter().zip(&flags).filter(|(_, f)| !**f).map(|(s, _)| *s));
    ordered
        .iter()
        .take(limit)
        .map(|&site| (cs(SITE_FAMILY), [&source[..site], &cs("M2C_FIELD_PTR")[..], &source[site + 9..]].concat()))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{int, list, s, text, tuple};
    let out = |v: Vec<(Text, Text)>| list(&v, |(f, t)| tuple(&[s(f), s(t)]));
    match name {
        "field_struct_view_repairs.variants" => Some(out(variants(&text(a[0]), &text(a[1])))),
        "field_struct_view_repairs.printed_variants" => Some(out(printed_variants(&text(a[0]), &text(a[1])))),
        "field_struct_view_repairs.site_variants" => {
            let limit = if a.len() > 2 { int(a[2]) } else { SITE_LIMIT as isize };
            if limit < 0 {
                return Some("ni".to_string());
            }
            Some(out(site_variants(&text(a[0]), &text(a[1]), limit as usize)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod member_global_tests {
    #[test]
    fn a_stored_global_joins_the_member_view() {
        let src = format!("{}\nextern s16 D_1;\nvoid f(void *p) {{\n    M2C_FIELD(p, s32 *, 4) = 0;\n    D_1 = 2;\n}}\n", super::POINTER_FORM);
        let out = super::variants(&super::cs(&src), &super::cs("f"));
        assert_eq!(out.len(), 2);
        let text: String = out[1].1.iter().collect();
        assert!(text.contains("extern struct { s16 f; } D_1;") && text.contains("D_1.f = 2;"), "{text}");
    }
}
