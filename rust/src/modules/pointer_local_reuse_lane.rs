//! pointer_local_reuse_lane.py: `variants(source, name, header='')` is `pointer_pair_repairs.reuse` for the local lane.
//! A flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::pointer_pair_repairs::reuse;
use super::wave21a_util::*;

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    reuse(source, name, header)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "pointer_local_reuse_lane.variants" => {
            let h = text(a.get(2).copied().unwrap_or("-"));
            Some(variants(&text(a[0]), &text(a[1]), &h).map_or("ni".to_string(), |r| encode(&r)))
        }
        _ => None,
    }
}
