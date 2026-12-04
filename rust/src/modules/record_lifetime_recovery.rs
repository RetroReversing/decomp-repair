//! record_lifetime_recovery.py: a finite composition of guarded result reuse, record-store order and typed-store repairs (`variants`).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::wave21a_util::*;
use super::{narrow_store_repairs, pointer_result_repairs, record_store_bundles};

pub const FAMILIES: [&str; 1] = ["record_lifetime_sequence"];

type Out = Vec<(&'static str, Text)>;

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Out, Bail> {
    let mut result: Out = vec![];
    let shared = pointer_result_repairs::variants(source, name, header)?;
    for (_, shared) in shared.iter().take(2) {
        for (_, ordered) in record_store_bundles::variants(shared, name, header, arch)? {
            let choices = narrow_store_repairs::variants(&ordered, name, header, arch)?;
            if let Some((_, complete)) = choices.iter().find(|(f, _)| *f == narrow_store_repairs::FAMILIES[2]) {
                if !complete.is_empty() {
                    result.push((FAMILIES[0], complete.clone()));
                }
            }
            if result.len() >= 4 {
                return Ok(dedup(result));
            }
        }
    }
    Ok(dedup(result))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    let header = |k: usize| a.get(k).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
    Some(match name {
        "record_lifetime_recovery.variants" => {
            let arch = a.get(3).and_then(|x| arch_of(x));
            match variants(&text(a[0]), &text(a[1]), &header(2), arch.as_deref()) {
                Ok(r) => encode(&r),
                Err(_) => "ni".to_string(),
            }
        }
        _ => "ni".to_string(),
    })
}
