//! neighbour_store_spelling.py: one store of a global spelled through its neighbour, so two branch ends stay apart.
use super::csource::sub;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span};
use super::wave5_l_util::*;
use super::{cs, rx};
use crate::pyre::DOTALL;

const LIMIT: usize = 48;
const REACH: i64 = 0x10;

fn size_of(t: &[char]) -> Option<i64> {
    let s: String = t.iter().collect();
    Some(match s.as_str() {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" => 2,
        "s32" | "u32" | "f32" | "int" | "float" => 4,
        _ => return None,
    })
}

fn hex(t: &[char]) -> i64 {
    i64::from_str_radix(&t.iter().collect::<String>(), 16).unwrap()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let extern_ = re_m(&format!(r"^[ \t]*extern[ \t]+({IDENT})[ \t]+(D_[0-9A-Fa-f]{{8}})[ \t]*;"));
    let comments = rx(&[&cs(r"/\*.*?\*/|//[^\n]*")], DOTALL);
    let stripped = sub(&comments, header, &[]);
    let mut declared: Vec<(Text, Text)> = vec![];
    for text in [stripped.as_slice(), &part.clean[..part.opening]] {
        for hit in extern_.find_all(text) {
            let (ty, nm) = (group(text, &hit, 1), group(text, &hit, 2));
            if size_of(ty).is_some() {
                match declared.iter_mut().find(|(n, _)| n == nm) {
                    Some(d) => d.1 = ty.to_vec(),
                    None => declared.push((nm.to_vec(), ty.to_vec())),
                }
            }
        }
    }
    let kind = |n: &[char]| declared.iter().find(|(k, _)| k == n).map(|(_, t)| t.clone());
    let store = re(r"(?<![\w\].>*&])(D_[0-9A-Fa-f]{8})[ \t]*=(?!=)[^;={}]+;");
    let mut stores: Vec<(Text, usize, usize)> = vec![];
    for hit in finditer(&store, &part.clean, part.opening, part.end) {
        let nm = group(&part.clean, &hit, 1);
        if kind(nm).is_some() && matches!(rstrip(slice(&part.clean, 0, hit[0].unwrap())).last(), Some(';' | '{' | '}' | ')' | ':')) {
            let (a, b) = span(&hit, 1);
            stores.push((nm.to_vec(), a, b));
        }
    }
    let mut stored: Vec<Text> = vec![];
    for (n, _, _) in &stores {
        if !stored.contains(n) {
            stored.push(n.clone());
        }
    }
    let mut result: Vec<(i64, usize, Text)> = vec![];
    for (symbol, start, end) in &stores {
        let ty = kind(symbol).unwrap();
        let size = size_of(&ty).unwrap();
        for other in &stored {
            let offset = hex(&symbol[2..]) - hex(&other[2..]);
            if other == symbol || kind(other).unwrap() != ty || offset % size != 0 || !(0 < offset.abs() && offset.abs() <= REACH) {
                continue;
            }
            let mut r = cs("(&");
            r.extend_from_slice(other);
            r.extend(cs(&format!(")[{}]", offset / size)));
            result.push((offset.abs(), result.len(), edit(source, &[(*start, *end, r)])));
        }
    }
    result.sort_by_key(|r| (r.0, r.1));
    result.into_iter().map(|(_, _, t)| ("neighbour_store_spelling".to_string(), t)).take(LIMIT).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "neighbour_store_spelling.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(answer(Some(variants(&text(a[0]), &text(a[1]), &header))))
        }
        _ => None,
    }
}
