//! collapsed_guard_lifetime_merge.py: an identical-arm guard collapsed and two integer locals merged, as one child.
//! Public Python-named function: `variants(source, name, header='')`; `Err(TooDeep)` where Python's flow analysis
//! would exceed `local_flow::MAX_DEPTH` (answered `ni`).
use super::identical_arm_collapse_repairs;
use super::integer_lifetime_repairs;
use super::local_flow::TooDeep;
use super::cs;

type Text = Vec<char>;

pub const FAMILY: &str = "collapsed_guard_lifetime_merge";
pub const COLLAPSES: usize = 4;
pub const MERGES: usize = 3;

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, TooDeep> {
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (_, collapsed) in identical_arm_collapse_repairs::variants(source, name, true).into_iter().take(COLLAPSES) {
        let merges: Vec<Text> = integer_lifetime_repairs::variants(&collapsed, name, header)?
            .into_iter()
            .filter(|(f, t)| *f == "merge_integer_lifetimes" && *t != collapsed)
            .map(|(_, t)| t)
            .collect();
        for text in merges.into_iter().take(MERGES) {
            if text != source {
                out.push((FAMILY, text));
            }
        }
    }
    let mut unique: Vec<(&'static str, Text)> = vec![];
    for item in out {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    Ok(unique)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if a.iter().any(|x| *x == "none") || !(a.len() == 2 || a.len() == 3) {
        return Some("ni".into());
    }
    let header = if a.len() == 3 { text(a[2]) } else { vec![] };
    match name {
        "collapsed_guard_lifetime_merge.variants" => Some(match variants(&text(a[0]), &text(a[1]), &header) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(_) => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
