//! frame_view_locals.py: m2c's frame union (`m2c_initial_frame`) written as the plain locals and arrays it stands for.
//! Complete (Python raising on oversized integers answers `ni`).
use super::pattern_repairs::blank_tail;
use super::integer_repair_support::view;
use super::pattern_repairs::{close, finditer, re, slice, slice_from, splice};
use super::wave13_c_util::*;
use super::wave3_m_util::{rstrip, strip};
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "frame_view_locals";
const VIEW: &str = r"struct\s*\{\s*(?:unsigned\s+char\s+pad\[(\d+)\]\s*;\s*)?([A-Za-z_][\w\s*]*?)\s*value\s*;\s*\}\s*view_sp([0-9A-Fa-f]+)\s*;";
const FLAT: &str = r"(?<![\w])([A-Za-z_][\w\s*]*?)\s*view_sp([0-9A-Fa-f]+)_value\s*;";
const BYTES: &str = r"unsigned\s+char\s+bytes\[(\d+)\]\s*;";
const CAST: &str = r"\(\s*(?:(?:const|volatile|struct|unsigned|signed)\s+)*[A-Za-z_]\w*\s*\*+\s*\)$|\(\s*(?:s8|u8|s16|u16|s32|u32|s64|u64|f32|f64|int|char|short|long|float|double|unsigned(?:\s+int)?)\s*\)$";

/// `_size(kind)`.
fn size(kind: &[char]) -> Option<i128> {
    let k = squash(kind);
    if k.last() == Some(&'*') { return Some(4); }
    Some(match txt(&k).as_str() {
        "f32" | "s32" | "u32" | "int" | "unsigned" | "float" | "unsigned int" => 4,
        "f64" | "double" => 8,
        "s16" | "u16" | "short" => 2,
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 1,
        _ => return None,
    })
}

fn is_word(k: &[char]) -> bool { matches!(txt(k).as_str(), "s32" | "u32" | "int" | "unsigned" | "unsigned int") }

/// `_address_of(before)`.
fn address_of(before: &[char]) -> bool {
    if before.last() != Some(&'&') || (before.len() >= 2 && before[before.len() - 2] == '&') { return false; }
    let left = rstrip(&before[..before.len() - 1]);
    if left.is_empty() || left.last() == Some(&']') { return left.is_empty(); }
    if left.last() == Some(&')') { return re(CAST).search(left, 0).is_some(); }
    match re(r"[A-Za-z_0-9]+$").search(left, 0) {
        None => true,
        Some(w) => { let word = txt(&left[w[0].unwrap()..w[1].unwrap()]); word == "return" || word == "case" }
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let frame = "m2c_initial_frame";
    let mut found: Option<(usize, usize, usize)> = None;
    for hit in finditer(&re(r"union\s*\{"), clean, part.opening + 1, part.end) {
        let Some(end) = close(clean, hit[1].unwrap() - 1, '{', '}') else { return Ok(vec![]) };
        if end == 0 { return Ok(vec![]); }
        if let Some(after) = re(&format!(r"\s*({frame})\s*;")).match_at(slice_from(clean, end), 0) {
            found = Some((hit[0].unwrap(), end, end + after[1].unwrap()));
            break;
        }
    }
    let Some((start, union_end, decl_end)) = found else { return Ok(vec![]) };
    let text = slice(clean, start, union_end);
    let inner = &text[text.iter().position(|&c| c == '{').unwrap() + 1..text.iter().rposition(|&c| c == '}').unwrap()];
    let view_re = re(VIEW);
    let base = match view_re.search(inner, 0) {
        Some(h) => hex_int(g(inner, &h, 3))? - match go(inner, &h, 1) { Some(p) => dec_int(p)?, None => 0 },
        None => 0,
    };
    let mut views: BTreeMap<i128, Text> = BTreeMap::new();
    for h in view_re.find_all(inner) {
        let offset = hex_int(g(inner, &h, 3))?;
        let pad = match go(inner, &h, 1) { Some(p) => dec_int(p)?, None => 0 };
        if offset - pad != base { return Ok(vec![]); }
        views.insert(offset, squash(g(inner, &h, 2)));
    }
    let bytes_re = re(BYTES);
    let rest = super::csource::sub(&bytes_re, &super::csource::sub(&view_re, inner, &[]), &[]);
    let flat = re(FLAT);
    for h in flat.find_all(&rest) {
        views.insert(hex_int(g(&rest, &h, 2))?, squash(g(&rest, &h, 1)));
    }
    if !strip(&super::csource::sub(&flat, &rest, &[])).is_empty() || views.is_empty() || views.values().any(|k| size(k).is_none()) {
        return Ok(vec![]);
    }
    let total = match bytes_re.search(inner, 0) { Some(h) => Some(base + dec_int(g(inner, &h, 1))?), None => None };
    let order: Vec<i128> = views.keys().copied().collect();
    let sz = |o: i128| size(&views[&o]).unwrap();
    for w in order.windows(2) { if w[0] + sz(w[0]) > w[1] { return Ok(vec![]); } }
    let body_start = decl_end;
    let body = slice(clean, body_start, part.end);
    let access = re(&format!(r"\b{frame}\s*\.\s*view_sp([0-9A-Fa-f]+)(?:\s*\.\s*value|_value)"));
    let indexed = re(&format!(r"\(\s*char\s*\*\s*\)\s*\(\s*&\s*\(\s*&\s*{frame}\s*\.\s*view_sp([0-9A-Fa-f]+)\s*\.\s*value\s*\)\s*\[([^\[\]]+)\]\s*\)\s*\)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)"));
    if re(&format!(r"\b{frame}\s*\.\s*bytes\b")).search(body, 0).is_some() { return Ok(vec![]); }
    let mut starts: BTreeSet<i128> = BTreeSet::new();
    let mut indexed_hits: Vec<(Caps, i128)> = vec![];
    for h in indexed.find_all(body) {
        let x = hex_int(g(body, &h, 1))?;
        let y = x + num(g(body, &h, 3))?;
        if !views.contains_key(&x) || !views.contains_key(&y) || sz(x) != sz(y) { return Ok(vec![]); }
        starts.insert(y);
        indexed_hits.push((h, y));
    }
    let mut masked = body.to_vec();
    for (h, _) in &indexed_hits { for c in &mut masked[h[0].unwrap()..h[1].unwrap()] { *c = ' '; } }
    for h in access.find_all(&masked) {
        let o = hex_int(g(&masked, &h, 1))?;
        if !views.contains_key(&o) { return Ok(vec![]); }
        if address_of(rstrip(&masked[..h[0].unwrap()])) { starts.insert(o); }
    }
    let leftover = super::csource::sub(&access, &masked, &[]);
    if re(&format!(r"\b{frame}\b")).search(&leftover, 0).is_some() { return Ok(vec![]); }
    let used: BTreeSet<Text> = re(r"[A-Za-z_]\w*").find_all(clean).iter().map(|m| clean[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let after_assign = re(r"\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)");
    let mut out: Vec<(Text, Text)> = vec![];
    for mode in ["fill", "tight", "runs"] {
        let (fill, runs) = (mode == "fill", mode == "runs");
        let mut arrays: BTreeMap<i128, i128> = BTreeMap::new();
        let mut member: BTreeMap<i128, (i128, Option<i128>)> = BTreeMap::new();
        let mut head: Option<i128> = None;
        for &offset in &order {
            if runs {
                if let Some(hd) = head {
                    let s = sz(hd);
                    if offset == hd + arrays[&hd] * s && sz(offset) == s
                        && (views[&offset] == views[&hd] || (is_word(&views[&offset]) && is_word(&views[&hd]))) {
                        member.insert(offset, (hd, Some(arrays[&hd])));
                        *arrays.get_mut(&hd).unwrap() += 1;
                        continue;
                    }
                }
                head = Some(offset);
                arrays.insert(offset, 1);
                member.insert(offset, (offset, Some(0)));
                continue;
            }
            if starts.contains(&offset) {
                arrays.insert(offset, 1);
                member.insert(offset, (offset, Some(0)));
                continue;
            }
            if let Some(&owner) = arrays.keys().filter(|&&o| o < offset).max() {
                let s = sz(owner);
                let last = owner + (arrays[&owner] - 1) * s;
                if offset == last + s && sz(offset) == s && views[&offset] == views[&owner] {
                    *arrays.get_mut(&owner).unwrap() += 1;
                    member.insert(offset, (owner, Some(arrays[&owner] - 1)));
                    continue;
                }
            }
            member.insert(offset, (offset, None));
        }
        if runs {
            if indexed_hits.iter().any(|(_, y)| member[y].0 != *y) { continue; }
            for &offset in &order {
                let owner = member[&offset].0;
                if owner == offset && arrays.get(&offset) == Some(&1) && !starts.contains(&offset) {
                    arrays.remove(&offset);
                    member.insert(offset, (offset, None));
                }
            }
        }
        if fill {
            let owners: Vec<i128> = arrays.keys().copied().collect();
            for owner in owners {
                let s = sz(owner);
                let later: Vec<i128> = order.iter().copied().filter(|&o| o > owner && member[&o].0 != owner).collect();
                let limit = later.first().copied().or(total);
                if let Some(l) = limit {
                    let v = (l - owner).div_euclid(s);
                    let cur = arrays[&owner];
                    arrays.insert(owner, cur.max(v));
                }
            }
        }
        let names: BTreeMap<i128, Text> = order.iter().map(|&o| (o, cs(&format!("sp{:X}", o)))).collect();
        if order.iter().any(|o| member[o].0 == *o && used.contains(&names[o])) { return Ok(vec![]); }

        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for (h, y) in &indexed_hits {
            let mut t = cs("(char *) &");
            t.extend_from_slice(&names[y]);
            t.push('[');
            t.extend_from_slice(strip(g(body, h, 2)));
            t.extend(cs("])"));
            edits.push((body_start + h[0].unwrap(), body_start + h[1].unwrap(), t));
        }
        for h in access.find_all(&masked) {
            let offset = hex_int(g(&masked, &h, 1))?;
            let (owner, element) = member[&offset];
            let before = rstrip(&masked[..h[0].unwrap()]);
            if element == Some(0) && address_of(before) {
                let amp = before.len() - 1;
                edits.push((body_start + amp, body_start + h[1].unwrap(), names[&owner].clone()));
                continue;
            }
            let mut t = match element { None => names[&owner].clone(), Some(e) => { let mut t = names[&owner].clone(); t.extend(cs(&format!("[{e}]"))); t } };
            if element.map_or(false, |e| e != 0) && views[&offset] != views[&owner] && !address_of(before)
                && after_assign.match_at(slice_from(&masked, h[1].unwrap()), 0).is_none() {
                let mut w = cs("((");
                w.extend_from_slice(&views[&offset]);
                w.extend(cs(") "));
                w.extend(t);
                w.push(')');
                t = w;
            }
            edits.push((body_start + h[0].unwrap(), body_start + h[1].unwrap(), t));
        }
        let ind = blank_tail(slice(clean, 0, start));
        let indent: Text = slice(clean, 0, start)[ind[0].unwrap()..ind[1].unwrap()].to_vec();
        let mut lines: Vec<Text> = vec![];
        for &offset in &order {
            if member[&offset].0 != offset { continue; }
            let mut kind = views[&offset].clone();
            let mut star = String::new();
            while kind.last() == Some(&'*') { star.push('*'); kind.pop(); kind = rstrip(&kind).to_vec(); }
            let mut l = kind.clone();
            l.push(' ');
            l.extend(cs(&star));
            l.extend_from_slice(&names[&offset]);
            if let Some(n) = arrays.get(&offset) { l.extend(cs(&format!("[{n}]"))); }
            l.push(';');
            lines.push(l);
        }
        let mut replacement: Text = vec![];
        for (i, l) in lines.iter().enumerate() {
            if i > 0 { replacement.push('\n'); replacement.extend_from_slice(&indent); }
            replacement.extend_from_slice(l);
        }
        edits.push((start, decl_end, replacement));
        edits.sort();
        let rev: Vec<_> = edits.into_iter().rev().collect();
        let text_out = splice(source.to_vec(), &rev);
        let pair = (cs(FAMILY), text_out);
        if !out.contains(&pair) { out.push(pair); }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_view_locals.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            Err(()) => "ni".into(),
        }),
        _ => None,
    }
}
