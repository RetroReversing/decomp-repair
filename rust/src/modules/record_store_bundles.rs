//! record_store_bundles.py: coordinate a field-pair order across repeated ordinary stores of the same declared record (`variants`).
//! Complete for every argument; `fields` overflow in a reader is handed back (`ni`).
use super::integer_repair_support::{edit, view};
use super::narrow_store_repairs::{self as support, IDENT};
use super::pattern_repairs::{group, re, re_m, slice, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::strip;
use super::cs;
use std::collections::BTreeSet;

pub const FAMILIES: [&str; 1] = ["coordinated_field_store_order"];
pub const LIMIT: usize = 4;

type Out = Vec<(&'static str, Text)>;

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Out, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let pattern = re(&format!(
        r"({IDENT})(->|\.)({IDENT})\s*=(?!=)\s*({IDENT}|0|[1-9][0-9]*)\s*;"
    ));
    struct Store {
        start: usize,
        end: usize,
        obj: Text,
        access: Text,
        field: Text,
        ty: (Text, Text),
    }
    let mut stores: Vec<Store> = vec![];
    let all = joined(header, source);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&all).iter().map(|m| group(&all, m, 1).to_vec()).collect();
    let clean = &part.clean;
    for m in super::pattern_repairs::finditer(&pattern, clean, part.opening + 1, part.end) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        if !boundary(clean, start) {
            continue;
        }
        let whole = &clean[start..end];
        if re(IDENT).find_all(whole).iter().any(|w| macros.contains(&whole[w[0].unwrap()..w[1].unwrap()])) {
            continue;
        }
        let (objn, access, field, rhs) = (group(clean, &m, 1), group(clean, &m, 2), group(clean, &m, 3), group(clean, &m, 4));
        let Some(obj) = support::declared(&part, objn, start, header) else { continue };
        let mut fieldexpr = objn.to_vec();
        fieldexpr.extend_from_slice(access);
        fieldexpr.extend_from_slice(field);
        if support::field_type(&part, &fieldexpr, start, header, arch, false)?.is_none() {
            continue;
        }
        let digits = !(rhs[0].is_alphabetic() || rhs[0] == '_');
        if !digits {
            let address = re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{}\b", esc(rhs))).search(part.body(), 0).is_some();
            if support::scalar_type(&part, rhs, start, header, arch).is_none() || support::opaque_use(&part, rhs, header) || address {
                continue;
            }
        }
        if support::opaque_use(&part, objn, header) {
            continue;
        }
        stores.push(Store { start, end, obj: objn.to_vec(), access: access.to_vec(), field: field.to_vec(), ty: obj });
    }
    // groups: key (type, sorted field pair) -> sites, in insertion order
    let mut groups: Vec<((Text, Vec<Text>), Vec<(usize, usize)>)> = vec![];
    for k in 0..stores.len().saturating_sub(1) {
        let (a, b) = (&stores[k], &stores[k + 1]);
        if !strip(slice(clean, a.end, b.start)).is_empty() || a.ty != b.ty || a.obj != b.obj || a.access != b.access || a.field == b.field {
            continue;
        }
        let mut pair = vec![a.field.clone(), b.field.clone()];
        pair.sort();
        let key = (a.ty.0.clone(), pair);
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push((k, k + 1)),
            None => groups.push((key, vec![(k, k + 1)])),
        }
    }
    // sorted(groups.items(), key=-len(sites)): a stable sort by descending count
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(groups[i].1.len()));
    let mut result: Out = vec![];
    for gi in order {
        let ((_, pair), sites) = &groups[gi];
        if sites.len() < 2 {
            continue;
        }
        for first in pair {
            let mut changes: Vec<(usize, usize, Text)> = vec![];
            for &(ai, bi) in sites {
                let (a, b) = (&stores[ai], &stores[bi]);
                if a.field == *first {
                    continue;
                }
                let mut text: Text = slice(source, b.start, b.end).to_vec();
                text.extend_from_slice(slice(source, a.end, b.start));
                text.extend_from_slice(slice(source, a.start, a.end));
                changes.push((a.start, b.end, text));
            }
            if changes.is_empty() || changes.windows(2).any(|w| w[0].1 > w[1].0) {
                continue;
            }
            let e: Vec<Edit> = changes;
            result.push((FAMILIES[0], edit(source, &e)));
            if result.len() >= LIMIT {
                return Ok(result);
            }
        }
    }
    Ok(dedup(result))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    let header = |k: usize| a.get(k).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
    let _ = cs;
    Some(match name {
        "record_store_bundles.variants" => {
            let arch = a.get(3).and_then(|x| arch_of(x));
            match variants(&text(a[0]), &text(a[1]), &header(2), arch.as_deref()) {
                Ok(r) => encode(&r),
                Err(_) => "ni".to_string(),
            }
        }
        _ => "ni".to_string(),
    })
}
