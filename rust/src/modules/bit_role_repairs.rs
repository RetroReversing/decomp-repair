//! bit_role_repairs.py: compose masked-bit staging with the CFG-proven storage reuse.
//! Public Python-named function: `variants(source, name, header='', arch=None, *, language=None, int_bits=None)`.
//! `scalar_storage_reuse` raising (local_flow depth bail) is answered `ni`.
use super::bit_predicate_repairs::stages;
use super::scalar_storage_reuse;
use super::scope_topology_repairs;

type Text = Vec<char>;

const FAMILY: &str = "masked_role_sequence";
const LIMIT: usize = 8;

fn dedupe(result: Vec<Text>) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    for r in result {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out.truncate(LIMIT);
    out
}

/// `variants(...)`: `None` when `scalar_storage_reuse` hands back (Python would raise).
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, language: Option<&[char]>, int_bits: Option<i128>) -> Option<Vec<(String, Text)>> {
    let mut roots = stages(source, name, header, arch, language, int_bits);
    roots.truncate(2);
    let mut result: Vec<Text> = vec![];
    for (_, root) in roots {
        let mut reuse = scalar_storage_reuse::variants(&root, name, header, arch, None).ok()?;
        reuse.truncate(2);
        for (_, reused) in reuse {
            result.push(reused.clone());
            let scopes = scope_topology_repairs::variants(&reused, name, header, arch, language, int_bits);
            if let Some((_, s)) = scopes.into_iter().next() {
                result.push(s);
            }
            if result.len() >= LIMIT {
                return Some(dedupe(result).into_iter().map(|t| (FAMILY.to_string(), t)).collect());
            }
        }
    }
    Some(dedupe(result).into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "bit_role_repairs.variants" => {
            if a.len() != 6 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            let language = if a[4] == "none" { None } else { Some(text(a[4])) };
            let Ok(bits) = (if a[5] == "none" { Ok(None) } else { a[5].parse::<i128>().map(Some) }) else { return Some("ni".into()) };
            let Some(v) = variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref(), language.as_deref(), bits) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
