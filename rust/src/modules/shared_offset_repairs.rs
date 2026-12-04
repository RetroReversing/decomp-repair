//! shared_offset_repairs.py: share a pure scaled local across nearby address expressions (`variants(source, name,
//! header='')`). A nested flow is not involved; `ni` only when `integer` of a scale does not fit an `i128`
//! (Python's int is unbounded, and raises past 4300 digits).
use super::call_lifetime_repairs::block_path;
use super::csource::sub_with;
use super::integer_repair_support::{decl_regex, edit, integer, split_args, Decl, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::pointer_pair_repairs::{context, pure};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, rfind_ch, strip};
use super::cs;

const FAMILY: &str = "shared_scaled_offset";

fn find_from(t: &[char], ch: char, lo: usize, hi: usize) -> Option<usize> {
    super::wave3_m_util::find_ch(t, ch, lo, hi)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let _ = split_args;
    let Some((part, _, macros)) = context(source, name, header, false) else { return Ok(vec![]) };
    let fresh = "__repair_scaled_offset";
    if word_re(&cs(fresh)).search(&joined(source, header), 0).is_some() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let mut out: Vec<(&'static str, Text)> = vec![];
    let mut declarations: Vec<Decl> = vec![];
    for m in finditer(&decl_regex(), clean, part.opening + 1, part.end - 1) {
        let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: (m[2].unwrap(), m[3].unwrap()), name_span: (m[4].unwrap(), m[5].unwrap()) };
        if matches!(rstrip_last(&clean[..d.start]), Some(';' | '{' | '}')) {
            declarations.push(d);
        }
    }
    let stores_re = re(r"\*\s*\(\s*(?:s32|u32|int|unsigned\s+int)\s*\*\s*\)\s*\([^;]+?\)\s*=\s*(?:0|1)\s*;");
    let keywords = re(r"\b(?:if|else|for|do|while|switch|goto|return|case|break|continue)\b|[{}?:]");
    let assign_text = cs(&format!(r"\s*{IDENT}\s*=(?!=)[^;]+"));
    for decl in &declarations {
        let var = decl.name(&part);
        let v = esc(var);
        if re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{v}\b")).search(part.body(), 0).is_some() {
            continue;
        }
        let scope = block_path(&part, decl.start);
        let pattern = re(&format!(r"\b{v}\s*\*\s*({NUMBER})\b"));
        let mut groups: Vec<((Text, Vec<usize>), Vec<Vec<Option<usize>>>)> = vec![];
        for hit in finditer(&pattern, clean, decl.end, part.end - 1) {
            let path = block_path(&part, hit[0].unwrap());
            let mut best: Option<(usize, &Decl)> = None;
            for d in &declarations {
                if d.name(&part) != var || d.end >= hit[0].unwrap() {
                    continue;
                }
                let bp = block_path(&part, d.start);
                if path.iter().take(bp.len()).copied().collect::<Vec<_>>() == bp && best.map_or(true, |(n, _)| bp.len() > n) {
                    best = Some((bp.len(), d));
                }
            }
            let Some((_, chosen)) = best else { continue };
            if chosen != decl || path.iter().take(scope.len()).copied().collect::<Vec<_>>() != scope {
                continue;
            }
            let key = (group(clean, &hit, 1).to_vec(), path);
            match groups.iter_mut().find(|g| g.0 == key) {
                Some(g) => g.1.push(hit),
                None => groups.push((key, vec![hit])),
            }
        }
        for ((scale, path), hits) in &groups {
            if hits.len() < 2 || hits.len() > 8 || scale.iter().any(|&c| c == 'l' || c == 'L') {
                continue;
            }
            let value = integer(scale).ok_or(Bail)?;
            if !(1..=256).contains(&value) {
                continue;
            }
            let (first, last) = (&hits[0], &hits[hits.len() - 1]);
            let (first_start, last_end) = (first[0].unwrap(), last[1].unwrap());
            let begin = [';', '{', '}'].iter().filter_map(|&c| rfind_ch(clean, c, *path.last().unwrap(), first_start)).max().map_or(0, |p| p + 1);
            let Some(stop) = find_from(clean, ';', last_end, part.end) else { continue };
            if !pure(&clean[begin..first_start], &macros, 0) {
                continue;
            }
            let region = &clean[begin..stop + 1];
            if keywords.search(region, 0).is_some() {
                continue;
            }
            let without = sub_with(&pattern, region, |_, _| cs("0"));
            if word_re(var).search(&without, 0).is_some() {
                continue;
            }
            let stores: Vec<Text> = stores_re.find_all(region).iter().map(|m| region[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
            if stores.len() != hits.len() || stores.iter().any(|s| pattern.search(s, 0).is_none()) {
                continue;
            }
            let mut remainder = region.to_vec();
            for store in &stores {
                if let Some(at) = (0..=remainder.len().saturating_sub(store.len())).find(|&i| remainder[i..].starts_with(store)) {
                    remainder.drain(at..at + store.len());
                }
            }
            let assignments: Vec<&[char]> = remainder.split(|&c| c == ';').filter(|s| !strip(s).is_empty()).collect();
            let ok = assignments.iter().all(|s| {
                fullmatch(&[&assign_text], 0, s).is_some() && {
                    let eq = s.iter().position(|&c| c == '=').unwrap();
                    pure(&s[eq + 1..], &macros, 0)
                }
            });
            if !ok {
                continue;
            }
            let ty = decl.type_(&part);
            let mut typ = if ["s32", "u32", "int", "unsigned int"].iter().any(|t| cs(t) == ty) { st(ty) } else { "int".to_string() };
            if scale.iter().any(|&c| c == 'u' || c == 'U') {
                typ = "unsigned int".to_string();
            }
            let mut changes: Vec<Edit> = hits.iter().map(|h| (h[0].unwrap(), h[1].unwrap(), cs(fresh))).collect();
            changes.push((part.opening + 1, part.opening + 1, cs(&format!("\n{typ} {fresh};\n"))));
            changes.push((begin, begin, cs(&format!("\n{fresh} = {} * {};\n", st(var), st(scale)))));
            out.push((FAMILY, edit(source, &changes)));
            if out.len() >= 4 {
                return Ok(out);
            }
        }
    }
    Ok(dedup(out))
}

fn rstrip_last(t: &[char]) -> Option<char> {
    super::pattern_repairs::rstrip(t).last().copied()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "shared_offset_repairs.variants" => {
            let h = text(a.get(2).copied().unwrap_or("-"));
            Some(variants(&text(a[0]), &text(a[1]), &h).map_or("ni".to_string(), |r| encode(&r)))
        }
        _ => None,
    }
}
