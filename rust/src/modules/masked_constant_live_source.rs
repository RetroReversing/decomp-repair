//! masked_constant_live_source.py: a masked constant (`0 & 0xFF`) that the target computes from the live variable it came from.
//! `variants` returns `None` where Python raises (`int()` of a decimal literal with a leading zero) or a literal passes 128 bits.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::wave3_m_util::int0;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "masked_constant_live_source";
const LIMIT: usize = 6;

fn value(text: &[char]) -> Option<u128> {
    let end = text.iter().rposition(|c| !"uUlL".contains(*c)).map_or(0, |p| p + 1);
    int0(&text[..end]).ok().flatten()
}

/// `_has_mask(asm, mask)`.
fn has_mask(asm: &[char], mask: &[char]) -> bool {
    if asm.is_empty() {
        return true;
    }
    let lower: Text = asm.iter().flat_map(|c| c.to_lowercase()).collect();
    let m: String = mask[2..].iter().flat_map(|c| c.to_lowercase()).collect();
    re(&format!(r"\bandi\s+\$\w+\s*,\s*\$\w+\s*,\s*(?:0x)?{m}\b")).search(&lower, 0).is_some()
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = &part.clean;
    let region = &body[part.opening..part.end];
    if re_m(r"\b(?:volatile|asm|__asm__)\b|^\s*#").search(region, 0).is_some() {
        return Some(vec![]);
    }
    let masked = re_m(&format!(r"^(?P<lead>[ \t]*)(?P<lhs>{IDENT})\s*=\s*(?P<k>{NUMBER})\s*&\s*(?P<m>0[xX](?:[fF]{{2}}|[fF]{{4}}))\s*;"));
    let assigned_re = re_m(&format!(r"(?<![\w.>])(?P<name>{IDENT})\s*=\s*(?P<k>{NUMBER})\s*;"));
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&masked, body, part.opening, part.end) {
        let (lhs, k_text, m_text) = (group(body, &hit, 2), group(body, &hit, 3), group(body, &hit, 4));
        if !has_mask(asm, m_text) {
            continue;
        }
        let k = value(k_text)?;
        let mut sources: Vec<Text> = vec![];
        for a in finditer(&assigned_re, body, part.opening, hit[0].unwrap()) {
            let n = group(body, &a, 1);
            if n != lhs && value(group(body, &a, 2))? == k && !sources.iter().any(|s| s == n) {
                sources.push(n.to_vec());
            }
        }
        let rest = &body[hit[1].unwrap()..part.end.min(body.len())];
        let m_s: String = m_text.iter().collect();
        let reads: Vec<bool> = sources
            .iter()
            .map(|n| re(&format!(r"\b{}\s*&\s*{}", escape(n).iter().collect::<String>(), m_s)).search(rest, 0).is_some())
            .collect();
        let mut order: Vec<usize> = (0..sources.len()).collect();
        order.sort_by_key(|&i| !reads[i]);
        for &i in order.iter().take(3) {
            let (at, _) = span(&hit, 3);
            let mut t = sources[i].clone();
            t.extend(cs(" & "));
            t.extend_from_slice(m_text);
            out.push((cs(FAMILY), edit(source, &[(at, span(&hit, 4).1, t)])));
        }
    }
    let mut dedup: Vec<(Text, Text)> = vec![];
    for o in out {
        if !dedup.contains(&o) {
            dedup.push(o);
        }
    }
    dedup.truncate(LIMIT);
    Some(dedup)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "masked_constant_live_source.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
